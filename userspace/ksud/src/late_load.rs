use anyhow::{Context, Result};
use log::{info, warn};
use rustix::cstr;
use std::{
    fs::{self, OpenOptions},
    io::Write,
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    process::Command,
    time::Instant,
};

use crate::module::{ScriptWait, handle_updated_modules, prune_modules};
use crate::{assets, defs, init_event, metamodule, restorecon, utils};

fn dump_process_info(label: &str) {
    use rustix::process::{getgid, getgroups, getpid, getuid};

    let pid = getpid().as_raw_nonzero();
    let uid = getuid().as_raw();
    let gid = getgid().as_raw();
    let groups: Vec<String> = getgroups()
        .unwrap_or_default()
        .iter()
        .map(|g| g.as_raw().to_string())
        .collect();
    let selinux = std::fs::read_to_string("/proc/self/attr/current")
        .unwrap_or_else(|_| "unknown".to_string());
    let seccomp = std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("Seccomp:"))
                .map(|l| l.trim().to_string())
        })
        .unwrap_or_else(|| "unknown".to_string());
    log_stage(&format!(
        "[{label}] pid={pid}, uid={uid}, gid={gid}, groups=[{}], selinux={}, {seccomp}",
        groups.join(","),
        selinux.trim(),
    ));
}

fn late_load_log_path() -> String {
    format!("{}late-load.log", defs::LOG_DIR)
}

fn init_late_load_log() {
    let result = (|| -> Result<()> {
        utils::ensure_dir_exists(defs::LOG_DIR)?;
        let path = late_load_log_path();
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&path)
            .with_context(|| format!("Failed to open {path}"))?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        writeln!(file, "late-load: starting")?;
        Ok(())
    })();
    if let Err(e) = result {
        warn!("failed to initialize late-load log: {e:#}");
    }
}

fn append_late_load_log(message: &str) {
    let result = (|| -> Result<()> {
        utils::ensure_dir_exists(defs::LOG_DIR)?;
        let path = late_load_log_path();
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(&path)
            .with_context(|| format!("Failed to open {path}"))?;
        writeln!(file, "{message}")?;
        Ok(())
    })();
    if let Err(e) = result {
        warn!("failed to append to late-load log: {e:#}");
    }
}

fn log_stage(message: &str) {
    info!("{message}");
    append_late_load_log(message);
}

fn log_warn(message: &str) {
    warn!("{message}");
    append_late_load_log(message);
}

fn redirect_std_to_late_load_log() -> Result<()> {
    use rustix::fs::{Mode, OFlags};
    use rustix::stdio::{dup2_stderr, dup2_stdin, dup2_stdout};

    let result = (|| -> Result<()> {
        let log = rustix::fs::open(
            late_load_log_path(),
            OFlags::WRONLY | OFlags::CREATE | OFlags::APPEND,
            Mode::from_raw_mode(0o600),
        )?;
        let null = rustix::fs::open("/dev/null", OFlags::RDWR, Mode::empty())?;
        dup2_stdin(&null)?;
        dup2_stdout(&log)?;
        dup2_stderr(&log)?;
        Ok(())
    })();
    if let Err(e) = result {
        warn!("failed to redirect stdout/stderr to late-load log: {e:#}");
        utils::reset_std()?;
    }
    Ok(())
}

pub fn run(package_name: &String, kmi: Option<String>, allow_shell: bool) -> Result<()> {
    init_late_load_log();
    let result = run_inner(package_name, kmi, allow_shell);
    if let Err(e) = &result {
        append_late_load_log(&format!("late-load failed: {e:#}"));
    }
    result
}

fn run_inner(package_name: &String, kmi: Option<String>, allow_shell: bool) -> Result<()> {
    utils::daemonize(false)?;
    log_stage("late-load command triggered!");
    dump_process_info("late-load start");

    // 1. Check if KernelSU is already loaded
    if ksuinit::has_kernelsu() {
        log_stage("KernelSU already loaded, skip loading ko");
    } else {
        // 2. Detect KMI
        let kmi = kmi.map_or_else(
            || {
            crate::boot_patch::get_current_kmi()
                .context("Failed to detect current KMI version")
            },
            Ok,
        )?;
        log_stage(&format!("Detected KMI: {kmi}"));

        // 3. Get kernelsu.ko from embedded assets
        let ko_name = format!("{kmi}_kernelsu.ko");
        let ko_data = assets::get_asset_data(&ko_name)
            .with_context(|| format!("Failed to get {ko_name} from assets"))?;

        // 4. Load the kernel module (manual relocation)
        log_stage(&format!("Loading kernelsu.ko for KMI: {kmi}..."));
        // ksud is bundled with the manager; tell the kernel so it grants
        // manager rights without needing the expected size/hash check.
        let params = if allow_shell {
            cstr!("allow_shell=1")
        } else {
            cstr!("")
        };
        ksuinit::load_module(&ko_data, params).context("Failed to load kernelsu.ko")?;
        log_stage("kernelsu.ko loaded successfully!");
        dump_process_info("after load_module");
    }

    // reset stdin/stdout/stderr, otherwise sending fds via cmd transactions
    // will be blocked by SELinux, as the fsec sid is still u:r:su:s0 instead
    // of u:r:ksu:s0. Reopen stdout/stderr to the late-load log (opened after
    // load_module switched our context) so child process output is
    // persisted, falling back to /dev/null if the log cannot be opened.
    redirect_std_to_late_load_log()?;

    // switch to init mount namespace
    log_stage("switching to init mount namespace");
    utils::switch_mnt_ns(1).context("Failed to switch to init mount namespace")?;
    utils::umask(0);

    if let Err(e) = crate::module_config::clear_all_temp_configs() {
        log_warn(&format!("clear temp configs failed: {e}"));
    }

    log_stage("installing ksud");
    utils::install(None, None).context("Failed to install ksud")?;
    crate::hot_install::clean_trash();

    // 5. Handle module updates
    log_stage("handling module updates");
    if let Err(e) = handle_updated_modules() {
        log_warn(&format!("handle updated modules failed: {e}"));
    }
    if let Err(e) = prune_modules() {
        log_warn(&format!("prune modules failed: {e}"));
    }
    if let Err(e) = restorecon::restorecon() {
        log_warn(&format!("restorecon failed: {e}"));
    }

    // 6. Load SELinux rules
    log_stage("loading SELinux rules");
    if crate::module::load_sepolicy_rule().is_err() {
        log_warn("load sepolicy.rule failed");
    }
    if let Err(e) = crate::profile::apply_sepolies() {
        log_warn(&format!("apply root profile sepolicy failed: {e}"));
    }

    // 7. Initialize features
    log_stage("initializing kernel features");
    crate::feature::init_forced_features();
    if let Err(e) = crate::feature::init_features() {
        log_warn(&format!("init features failed: {e}"));
    }

    // 8. Execute late-load stage scripts
    // Scripts that explicitly wait for a stage ("late-load", "post-mount")
    // share the boot-stage deadline so a hung script cannot stall the
    // remaining stages forever.
    log_stage("running late-load scripts");
    let wait = ScriptWait::Until(Instant::now() + defs::BOOT_STAGE_TIMEOUT);
    init_event::run_stage("late-load", wait);

    // 9. Load system.prop
    log_stage("loading system properties");
    if let Err(e) = crate::module::load_system_prop() {
        log_warn(&format!("load system.prop failed: {e}"));
    }

    // 10. Execute metamodule mount script (OverlayFS)
    log_stage("mounting metamodule");
    if let Err(e) = metamodule::exec_mount_script(defs::MODULE_DIR) {
        log_warn(&format!("execute metamodule mount failed: {e}"));
    }

    // 11. Execute post-mount stage scripts (same deadline as late-load)
    log_stage("running post-mount scripts");
    init_event::run_stage("post-mount", wait);

    // 12. Execute service stage scripts (non-blocking)
    log_stage("running service scripts");
    init_event::run_stage("service", ScriptWait::NoWait);

    // 13. Execute boot-completed stage scripts (non-blocking)
    log_stage("running boot-completed scripts");
    init_event::run_stage("boot-completed", ScriptWait::NoWait);

    // 14. Restart Manager so it picks up a fresh ksu fd
    log_stage(&format!("Restarting KernelSU Manager {package_name}..."));
    let _ = Command::new("am")
        .args(["force-stop", package_name])
        .status();
    let _ = Command::new("am")
        .args([
            "start",
            "-n",
            &format!("{package_name}/me.weishu.kernelsu.ui.MainActivity"),
        ])
        .status();

    log_stage("late-load completed");
    Ok(())
}
