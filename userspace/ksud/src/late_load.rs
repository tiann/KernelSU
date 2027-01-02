use anyhow::{Context, Result};
use log::{info, warn};
use rustix::cstr;
use std::{borrow::Cow, path::Path, process::Command, time::Instant};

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

    info!(
        "[{label}] pid={pid}, uid={uid}, gid={gid}, groups=[{}], selinux={}, {seccomp}",
        groups.join(","),
        selinux.trim(),
    );
}

fn read_module_data(module: Option<&Path>, kmi: Option<String>) -> Result<Cow<'static, [u8]>> {
    if let Some(path) = module {
        return std::fs::read(path)
            .with_context(|| format!("Failed to read kernel module {}", path.display()))
            .map(Cow::Owned);
    }

    let kmi = kmi.map_or_else(
        || crate::boot_patch::get_current_kmi().context("Failed to detect current KMI version"),
        Ok,
    )?;
    info!("Detected KMI: {kmi}");

    let ko_name = format!("{kmi}_kernelsu.ko");
    assets::get_asset_data(&ko_name).with_context(|| format!("Failed to get {ko_name} from assets"))
}

pub fn run(
    package_name: &str,
    kmi: Option<String>,
    allow_shell: bool,
    module: Option<&Path>,
) -> Result<()> {
    utils::daemonize(false)?;
    info!("late-load command triggered!");
    dump_process_info("late-load start");

    // 1. Check if KernelSU is already loaded
    if ksuinit::has_kernelsu() {
        info!("KernelSU already loaded, skip loading ko");
    } else {
        let ko_data = read_module_data(module, kmi)?;

        // 2. Load kernelsu.ko from memory with manual relocation
        if let Some(path) = module {
            info!("Loading kernel module from {}...", path.display());
        } else {
            info!("Loading embedded kernelsu.ko...");
        }
        // bundled flag is meaningless in jailbreak mode since we can't flash boot to update it.
        let params = if allow_shell {
            cstr!("allow_shell=1")
        } else {
            cstr!("")
        };
        ksuinit::load_module(&ko_data, params).context("Failed to load kernel module")?;
        info!("Kernel module loaded successfully!");
        dump_process_info("after load_module");
    }

    // We need to reset stdin/stdout/stderr; otherwise, sending file descriptors via cmd transactions
    // will be blocked by SELinux because its fsec->sid is still u:r:su:s0 instead of u:r:ksu:s0.
    utils::reset_std()?;

    // Late-load inherits the caller's mount namespace, so switch to init's.
    utils::switch_mnt_ns(1).context("Failed to switch to init mount namespace")?;

    utils::umask(0);

    if let Err(e) = crate::module_config::clear_all_temp_configs() {
        warn!("clear temp configs failed: {e}");
    }

    utils::install(None, None).context("Failed to install ksud")?;

    crate::module::init_module_dirs();
    crate::hot_install::clean_trash();

    // 5. Handle module updates
    if let Err(e) = handle_updated_modules() {
        warn!("handle updated modules failed: {e}");
    }

    if let Err(e) = prune_modules() {
        warn!("prune modules failed: {e}");
    }

    if let Err(e) = restorecon::restorecon() {
        warn!("restorecon failed: {e}");
    }

    // 6. Load SELinux rules
    if crate::module::load_sepolicy_rule().is_err() {
        warn!("load sepolicy.rule failed");
    }

    if let Err(e) = crate::profile::apply_sepolies() {
        warn!("apply root profile sepolicy failed: {e}");
    }

    // 7. Initialize features
    crate::feature::init_forced_features();
    if let Err(e) = crate::feature::init_features() {
        warn!("init features failed: {e}");
    }

    // 8. Execute late-load stage scripts with a shared boot deadline
    let wait = ScriptWait::Until(Instant::now() + defs::BOOT_STAGE_TIMEOUT);
    init_event::run_stage("late-load", wait);

    // 9. Load system.prop
    if let Err(e) = crate::module::load_system_prop() {
        warn!("load system.prop failed: {e}");
    }

    // 10. Execute metamodule mount script (OverlayFS)
    if let Err(e) = metamodule::exec_mount_script(defs::MODULE_DIR) {
        warn!("execute metamodule mount failed: {e}");
    }

    // 11. Execute post-mount stage scripts using the same deadline
    init_event::run_stage("post-mount", wait);

    // 12. Execute service stage scripts (non-blocking)
    init_event::run_stage("service", ScriptWait::NoWait);

    // 13. Execute boot-completed stage scripts (non-blocking)
    init_event::run_stage("boot-completed", ScriptWait::NoWait);

    // 14. Restart Manager so it gets a fresh ksu fd from the newly loaded kernel module
    info!("Restarting KernelSU Manager {package_name}...");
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

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::read_module_data;
    use std::io::Write;

    #[test]
    fn explicit_module_is_read_without_kmi_detection() {
        let mut module = tempfile::NamedTempFile::new().unwrap();
        module.write_all(b"custom kernelsu module").unwrap();

        let data =
            read_module_data(Some(module.path()), Some("unsupported-kmi".to_string())).unwrap();

        assert_eq!(&*data, b"custom kernelsu module");
    }

    #[test]
    fn missing_explicit_module_reports_its_path() {
        let path = std::path::Path::new("/definitely/missing/kernelsu.ko");

        let error = read_module_data(Some(path), None).unwrap_err();

        assert!(error.to_string().contains(path.to_string_lossy().as_ref()));
    }
}
