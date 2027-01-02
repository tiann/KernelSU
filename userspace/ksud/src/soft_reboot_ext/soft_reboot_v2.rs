use std::{
    cell::Cell,
    fs::{File, OpenOptions},
    io::{self, Read, Seek, Write},
    os::{
        fd::{AsRawFd, OwnedFd},
        unix::fs::OpenOptionsExt,
    },
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use log::{error, info, warn};
use prop_rs_android::{resetprop::ResetProp, sys_prop};
use rustix::{
    event::{PollFd, PollFlags, poll},
    fs::{MemfdFlags, Timespec, memfd_create},
    io::{Errno, FdFlags, fcntl_getfd, fcntl_setfd, read},
    pipe::{PipeFlags, pipe_with},
    process::chdir,
};

use crate::{
    assets, defs,
    init_event::run_stage,
    ksucalls,
    module::ScriptWait,
    soft_reboot_ext::soft_reboot_flow::{status_until, wait_until, with_restoration},
    utils::{self, switch_mnt_ns},
};

const WAITSYS_FD_ENV: &str = "KSU_WAITSYS_FD";
const UNPRIV_BPF_SYSCTL_PATH: &str = "/proc/sys/kernel/unprivileged_bpf_disabled";

struct StageLog {
    file: File,
    started: Instant,
    pid: u32,
}

impl StageLog {
    fn open() -> Result<Self> {
        let dir = Path::new(defs::LOG_DIR);
        std::fs::create_dir_all(dir)?;
        let path = dir.join("soft_reboot.log");
        // Keep exactly one previous run: an old trace is the only record of a
        // black screen the user had to force-reboot out of.
        if std::fs::metadata(&path).is_ok_and(|meta| meta.len() > 256 * 1024) {
            let _ = std::fs::rename(&path, dir.join("soft_reboot.old.log"));
        }
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&path)?;
        ensure!(
            file.metadata()?.is_file(),
            "soft reboot log is not a regular file"
        );
        // Persist the directory entry as well as the file contents.
        File::open(dir)?.sync_all()?;
        if let Some(parent) = dir.parent() {
            File::open(parent)?.sync_all()?;
        }
        let mut trace = Self {
            file,
            started: Instant::now(),
            pid: std::process::id(),
        };
        let boot_id = std::fs::read_to_string("/proc/sys/kernel/random/boot_id")
            .unwrap_or_else(|_| "unknown".into());
        let domain =
            std::fs::read_to_string("/proc/self/attr/current").unwrap_or_else(|_| "unknown".into());
        trace.write(
            "begin",
            &format!(
                "boot_id={} domain={}",
                boot_id.trim(),
                domain.trim_matches(['\0', '\n'])
            ),
        )?;
        Ok(trace)
    }

    fn write(&mut self, stage: &str, detail: &str) -> io::Result<()> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let line = format!(
            "{now} pid={} +{}ms {stage}: {}\n",
            self.pid,
            self.started.elapsed().as_millis(),
            detail.replace('\n', " | ")
        );
        self.file.write_all(line.as_bytes())?;
        self.file.sync_data()
    }

    fn mark(&mut self, stage: &str, detail: &str) {
        if let Err(error) = self.write(stage, detail) {
            warn!("soft reboot trace I/O failed: {stage}: {error}; detail: {detail}");
        }
    }

    /// A trace that silently stops recording turns the next black screen into
    /// another blind investigation.  Refuse to continue once it is unusable:
    /// touching `stop` without a durable trail is worse than doing nothing.
    fn ensure_writable(&mut self) -> Result<()> {
        self.write("trace_check", "writable")
            .context("soft reboot trace is not writable; services left running")
    }

    fn command(&mut self, label: &str, command: &mut Command, deadline: Instant) -> Result<()> {
        self.mark(label, "begin");
        // init answers a refused `start`/`stop` on stderr, not in the status
        // code alone.  Keep that text in the trace, otherwise the log only
        // says "exit status: 1" and the actual denial is lost again.
        let mut output = memfd_create("soft-reboot-stderr", MemfdFlags::CLOEXEC)
            .ok()
            .map(File::from);
        if let Some(pipe) = output.as_ref().and_then(|file| file.try_clone().ok()) {
            command.stderr(Stdio::from(pipe));
        }
        let result = status_until(command, deadline)
            .with_context(|| format!("{label}: command failed"))
            .and_then(|status| {
                ensure!(status.success(), "{label}: {status}");
                Ok(())
            });
        let message = output.as_mut().and_then(|file| {
            file.rewind().ok()?;
            let mut text = String::new();
            file.take(4096).read_to_string(&mut text).ok()?;
            let text = text.trim().replace(['\n', '\r'], " | ");
            (!text.is_empty()).then_some(text)
        });
        match message {
            Some(message) => self.mark(label, &format!("{result:?} :: {message}")),
            None => self.mark(label, &format!("{result:?}")),
        }
        result
    }
}

struct Waitsys {
    child: Child,
    read_fd: OwnedFd,
}

impl Waitsys {
    fn spawn() -> Result<Self> {
        let waitsys = assets::get_asset_data("waitsys").context("waitsys is not embedded")?;
        let executable_fd = memfd_create("waitsys", MemfdFlags::CLOEXEC)
            .context("failed to create waitsys memfd")?;
        let mut executable = File::from(executable_fd);
        executable
            .write_all(&waitsys)
            .context("failed to write waitsys to memfd")?;

        let (read_fd, write_fd) =
            pipe_with(PipeFlags::CLOEXEC).context("failed to create waitsys pipe")?;
        fcntl_setfd(
            &write_fd,
            fcntl_getfd(&write_fd).context("get write_fd flags")? & !FdFlags::CLOEXEC,
        )
        .context("set write_fd flags")?;

        let mut cmd = Command::new(format!("/proc/self/fd/{}", executable.as_raw_fd()));
        cmd.env(WAITSYS_FD_ENV, format!("{}", write_fd.as_raw_fd()));
        let child = cmd.spawn()?;

        drop(write_fd);
        drop(executable);
        Ok(Self { child, read_fd })
    }

    fn wait_for_signal(&self, expected: u8, timeout: Duration) -> Result<()> {
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                bail!("timed out waiting for signal {expected}");
            }
            let remaining = Timespec::try_from(remaining)?;
            let mut poll_fd = [PollFd::new(&self.read_fd, PollFlags::IN)];
            let ready = match poll(&mut poll_fd, Some(&remaining)) {
                Err(Errno::INTR) => continue,
                result => result,
            }?;
            if ready == 0 {
                bail!("timed out waiting for signal {expected}");
            }

            let mut signal = [0_u8; 1];
            let bytes_read = match read(&self.read_fd, &mut signal) {
                Err(Errno::INTR) => continue,
                result => result,
            }?;
            ensure!(
                bytes_read == 1,
                "waitsys pipe closed before signal {expected}"
            );
            let signal = signal[0];
            ensure!(
                signal == expected,
                "unexpected waitsys signal {signal}, expected {expected}"
            );
            return Ok(());
        }
    }

    fn terminate(&mut self) -> Result<()> {
        if self.child.try_wait()?.is_none() {
            self.child.kill().context("kill waitsys")?;
            ensure!(
                wait_until(&mut self.child, Instant::now() + Duration::from_millis(200))?.is_some(),
                "waitsys cleanup timed out"
            );
        }
        Ok(())
    }
}

fn terminate_waitsys(waitsys: &mut Option<Waitsys>, trace: &mut StageLog) {
    if let Some(mut waitsys) = waitsys.take() {
        trace.mark("waitsys_cleanup", &format!("{:?}", waitsys.terminate()));
    }
}

fn toolbox(program: &str) -> Command {
    Command::new(Path::new("/system/bin").join(program))
}

/// `skip_svc` bypasses property_service, so this works even while init is
/// starting up.  Used to read the service table and for the single legitimate
/// write of sys.boot_completed=0 that marks this boot as unfinished.
const fn resetprop() -> ResetProp {
    ResetProp {
        skip_svc: true,
        persistent: false,
        persist_only: false,
        verbose: false,
        show_context: false,
        rebuild: false,
    }
}

fn reset_boot_completed() -> Result<()> {
    sys_prop::init().context("Failed to initialize system property API")?;
    resetprop()
        .set("sys.boot_completed", "0")
        .context("Failed to set sys.boot_completed to 0")?;
    Ok(())
}

fn probe(program: &str, args: &[&str], deadline: Instant) -> Result<String> {
    let fd = memfd_create("soft-reboot-probe", MemfdFlags::CLOEXEC)?;
    let mut output = File::from(fd);
    let status = status_until(
        toolbox(program)
            .args(args)
            .stdout(Stdio::from(output.try_clone()?)),
        deadline.min(Instant::now() + Duration::from_secs(3)),
    )?;
    ensure!(status.success(), "{program}: {status}");
    output.rewind()?;
    let mut text = String::new();
    output.take(256 * 1024).read_to_string(&mut text)?;
    Ok(text)
}

fn system_server(deadline: Instant) -> Result<u32> {
    probe("pidof", &["-s", "system_server"], deadline)?
        .trim()
        .parse()
        .context("invalid system_server PID")
}

/// The bare minimum that has to be up for a user to see anything.  Recovery
/// works from the set observed right before `stop`; this list is the floor used
/// when that set was already degraded.
const MINIMUM_SERVICES: [&str; 4] = ["servicemanager", "surfaceflinger", "zygote", "netd"];

fn service_running(name: &str) -> bool {
    utils::getprop(&format!("init.svc.{name}")).as_deref() == Some("running")
}

/// Services running before `stop` that are not running now.  `start` with no
/// arguments aborts at the first service it cannot start, so everything after
/// that point in init's order is never reached; this set is the only honest
/// answer to "what did the restart actually miss".
///
/// Critical floor services (`MINIMUM_SERVICES`) are placed FIRST so that if the
/// recovery budget expires partway through per-service retries, `zygote` (which
/// otherwise sorts alphabetically last) and `surfaceflinger` are never starved.
fn still_down(baseline: &[String]) -> Vec<String> {
    let mut missing: Vec<String> = Vec::new();
    for name in MINIMUM_SERVICES {
        if !service_running(name) {
            missing.push(name.to_string());
        }
    }
    for name in baseline {
        if !service_running(name) && !missing.iter().any(|entry| entry == name) {
            missing.push(name.clone());
        }
    }
    missing
}

/// Transient / oneshot services that should never be treated as persistent
/// baseline requirements after a soft reboot (`check_framework` explicitly
/// waits for `bootanim` to STOP).
const TRANSIENT_SERVICES: [&str; 1] = ["bootanim"];

fn running_services() -> Result<Vec<String>> {
    sys_prop::init().context("Failed to initialize system property API")?;
    let all = resetprop()
        .list_all()
        .context("cannot enumerate init services")?;
    let mut services: Vec<String> = all
        .into_iter()
        .filter(|(key, value)| key.starts_with("init.svc.") && value == "running")
        .map(|(key, _)| key["init.svc.".len()..].to_string())
        .filter(|name| !TRANSIENT_SERVICES.contains(&name.as_str()))
        .collect();
    services.sort();
    services.dedup();
    Ok(services)
}

fn start_service(trace: &mut StageLog, name: &str, deadline: Instant) {
    let mut command = toolbox("start");
    command.arg(name);
    if let Err(error) = trace.command(&format!("start:{name}"), &mut command, deadline) {
        warn!("start {name} failed: {error:#}");
    }
}

/// Ensure `kernel.unprivileged_bpf_disabled` does not block `netd` on restart.
///
/// Android's `netd` intentionally drops `CAP_BPF` and `CAP_SYS_ADMIN` (relying on
/// SELinux + app seccomp to isolate untrusted apps), yet calls `bpf(BPF_MAP_CREATE)`
/// inside `libnetd_updatable_init()`.  On cold boot `netd` starts while stock GKI
/// still has `unprivileged_bpf_disabled=0`; if any hardening module or script later
/// flips it to `2` (reversible disable), restarting `netd` during soft reboot fails
/// with `-EPERM` (`SIGABRT`), triggering `onrestart restart zygote` in a crash loop
/// until `init` forces a full reboot.
fn ensure_netd_bpf_compat(trace: &mut StageLog) {
    let Ok(raw) = std::fs::read_to_string(UNPRIV_BPF_SYSCTL_PATH) else {
        return;
    };
    match raw.trim() {
        "0" => {}
        "2" => match std::fs::write(UNPRIV_BPF_SYSCTL_PATH, "0\n") {
            Ok(()) => {
                info!("soft_reboot: reset unprivileged_bpf_disabled 2 -> 0 for netd compat");
                trace.mark("bpf_sysctl_guard", "unprivileged_bpf_disabled: 2 -> 0");
            }
            Err(error) => {
                warn!("soft_reboot: failed to reset unprivileged_bpf_disabled=2: {error}");
                trace.mark(
                    "bpf_sysctl_guard",
                    &format!("unprivileged_bpf_disabled=2 reset failed: {error}"),
                );
            }
        },
        other => {
            warn!(
                "soft_reboot: unprivileged_bpf_disabled={other} (non-zero; netd may fail on restart)"
            );
            trace.mark(
                "bpf_sysctl_guard",
                &format!("unprivileged_bpf_disabled={other} (cannot auto-reset)"),
            );
        }
    }
}

/// Bring the services back, cheapest pass first: one batch `start`, a settle,
/// then a per-service `start` for whatever the batch aborted on, then a bounded
/// wait.  Never reports success while a single baseline service is still down.
fn restore_services(trace: &mut StageLog, baseline: &[String]) -> Result<()> {
    ensure_netd_bpf_compat(trace);
    let deadline = Instant::now() + defs::SOFT_REBOOT_RECOVERY_TIMEOUT;
    if let Err(error) = trace.command(
        "start:batch",
        &mut toolbox("start"),
        (Instant::now() + defs::SOFT_REBOOT_CONTROL_TIMEOUT).min(deadline),
    ) {
        warn!("batch start failed: {error:#}");
    }
    let settle = (Instant::now() + defs::SOFT_REBOOT_SETTLE_TIMEOUT).min(deadline);
    while Instant::now() < settle && !still_down(baseline).is_empty() {
        std::thread::sleep(Duration::from_millis(50));
    }
    let missing = still_down(baseline);
    trace.mark("services_missing_after_batch", &format!("{missing:?}"));
    for name in &missing {
        start_service(
            trace,
            name,
            (Instant::now() + defs::SOFT_REBOOT_START_TIMEOUT).min(deadline),
        );
    }
    loop {
        let missing = still_down(&[]);
        if missing.is_empty() {
            return Ok(());
        }
        if Instant::now() >= deadline {
            bail!("core services still stopped after recovery: {missing:?}");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Readiness means the user can see something: a fresh system_server, a window
/// manager that finished booting, real SurfaceFlinger layers, no boot animation,
/// the minimum service floor and the boot property.  Any of those still wrong
/// is a black screen, whatever the exit codes said.
fn check_framework(
    previous_pid: Option<u32>,
    teardown_confirmed: bool,
    deadline: Instant,
) -> Result<()> {
    let pid = system_server(deadline)?;
    // A new PID is only meaningful as evidence when the old framework was
    // actually torn down.  Without a confirmed teardown, the old server still
    // owning the display is the healthy outcome.
    if teardown_confirmed && let Some(previous) = previous_pid {
        ensure!(
            pid != previous,
            "system_server has not restarted (PID {pid})"
        );
    }
    let window = probe("dumpsys", &["-t", "2", "window", "policy"], deadline)?;
    ensure!(
        window
            .split_ascii_whitespace()
            .any(|field| field == "mSystemBooted=true"),
        "window manager has not finished booting"
    );
    let display = probe(
        "dumpsys",
        &["-t", "2", "SurfaceFlinger", "--list"],
        deadline,
    )?;
    ensure!(
        !display.trim().is_empty()
            && !display.contains("Can't find service")
            && !display.contains("DUMP TIMEOUT")
            && !display.contains("Permission Denial"),
        "SurfaceFlinger did not return a valid layer list"
    );
    let down = still_down(&[]);
    ensure!(down.is_empty(), "minimum services still down: {down:?}");
    ensure!(
        utils::getprop("init.svc.bootanim").as_deref() != Some("running"),
        "boot animation is still running"
    );
    ensure!(
        utils::getprop("sys.boot_completed").as_deref() == Some("1"),
        "sys.boot_completed is not 1"
    );
    ensure!(
        system_server(deadline)? == pid,
        "system_server changed during readiness checks"
    );
    Ok(())
}

fn wait_for_framework(
    trace: &mut StageLog,
    previous_pid: Option<u32>,
    teardown_confirmed: bool,
) -> Result<()> {
    trace.mark("framework_ready", "begin");
    let deadline = Instant::now() + defs::BOOT_COMPLETED_TIMEOUT;
    let mut last_failure = String::new();
    let mut last_retry = Instant::now();
    loop {
        // Keep driving `start` only for the critical minimum floor services.
        // Retrying every transient/oneshot vendor service from the pre-stop
        // snapshot every 3s for up to 120s destabilizes init/HALs on ColorOS.
        let down = still_down(&[]);
        if !down.is_empty() && last_retry.elapsed() >= Duration::from_secs(3) {
            trace.mark("service_retry", &format!("{down:?}"));
            for name in &down {
                start_service(
                    trace,
                    name,
                    (Instant::now() + defs::SOFT_REBOOT_START_TIMEOUT).min(deadline),
                );
            }
            last_retry = Instant::now();
        }
        match check_framework(previous_pid, teardown_confirmed, deadline) {
            Ok(()) => {
                info!("soft reboot ready: framework running again");
                return Ok(());
            }
            Err(error) => {
                let failure = format!("{error:#}");
                if last_failure != failure {
                    trace.mark("framework_pending", &failure);
                    last_failure = failure;
                }
                if Instant::now() >= deadline {
                    return Err(error).context("framework readiness timed out");
                }
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// Undo our own `sys.boot_completed=0` when the emulation never actually tore
/// the framework down.  This is not faking a boot: it restores the value that
/// was already there, because nothing rebooted.
fn restore_boot_completed(trace: &mut StageLog, previous: Option<String>) {
    let target = previous.unwrap_or_else(|| "1".to_string());
    let rp = resetprop();
    let result = rp.set("sys.boot_completed", &target);
    trace.mark(
        "boot_completed_restored",
        &format!("target={target} result={result:?}"),
    );
}

fn perform_soft_reboot(trace: &mut StageLog) -> Result<()> {
    // This path doubles as a rescue when the framework is already dead, so a
    // missing system_server is a normal input, not a reason to refuse.
    let previous_pid = system_server(Instant::now() + Duration::from_secs(3)).ok();
    let baseline = running_services().context("cannot snapshot services before stop")?;
    trace.mark(
        "baseline",
        &format!("previous_system_server={previous_pid:?} running={baseline:?}"),
    );
    if baseline.is_empty() {
        bail!("init reports no running services; refusing to stop anything");
    }
    let boot_completed_before = utils::getprop("sys.boot_completed");
    trace.mark(
        "boot_completed_before",
        &format!("{boot_completed_before:?}"),
    );

    trace.mark("module_reboot_stage", "begin");
    run_stage(
        "emulated-soft-reboot",
        ScriptWait::Until(Instant::now() + defs::EMULATED_SOFT_REBOOT_TIMEOUT),
    );
    trace.mark("module_reboot_stage", "returned");

    // Reset before stop so the value observed later means "this boot finished",
    // not "some previous boot did".  Nothing writes it back by hand.
    trace.mark(
        "reset_boot_completed",
        &format!("{:?}", reset_boot_completed()),
    );

    trace.mark("waitsys_ready", "begin");
    let mut waitsys = match Waitsys::spawn() {
        Ok(waitsys) => Some(waitsys),
        Err(error) => {
            trace.mark("waitsys_ready", &format!("spawn failed: {error:#}"));
            None
        }
    };
    if let Some(observer) = waitsys.as_ref() {
        let ready = observer.wait_for_signal(1, defs::WAITSYS_READY_TIMEOUT);
        trace.mark("waitsys_ready", &format!("{ready:?}"));
        if ready.is_err() {
            terminate_waitsys(&mut waitsys, trace);
        }
    }

    let teardown_confirmed = Cell::new(false);
    let (phase, recovery) = with_restoration(
        trace,
        |trace| -> Result<()> {
            let stop = trace.command(
                "stop",
                &mut toolbox("stop"),
                Instant::now() + defs::SOFT_REBOOT_CONTROL_TIMEOUT,
            );
            if stop.is_ok()
                && let Some(observer) = waitsys.as_ref()
            {
                trace.mark("waitsys_stopped", "begin");
                let observed = observer.wait_for_signal(2, defs::WAITSYS_STOP_TIMEOUT);
                trace.mark("waitsys_stopped", &format!("{observed:?}"));
            }
            terminate_waitsys(&mut waitsys, trace);
            stop?;
            // Boot-time module work must not run against a live old framework.
            // A slow teardown is recorded, not fatal: the restore pass below
            // runs either way, so proceeding cannot make the screen worse.
            let deadline = Instant::now() + defs::SOFT_REBOOT_STOP_TIMEOUT;
            loop {
                let targets_stopped = ["zygote", "surfaceflinger"].iter().all(|name| {
                    utils::getprop(&format!("init.svc.{name}")).as_deref() == Some("stopped")
                });
                let old_gone =
                    previous_pid.is_none_or(|pid| !Path::new(&format!("/proc/{pid}")).exists());
                if targets_stopped && old_gone {
                    teardown_confirmed.set(true);
                    break;
                }
                if Instant::now() >= deadline {
                    trace.mark("old_framework_slow", "teardown not observed in time");
                    bail!("old framework did not stop in time");
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            trace.command(
                "post_fs_data",
                Command::new("/proc/self/exe").arg("post-fs-data"),
                Instant::now() + defs::SOFT_REBOOT_POST_FS_TIMEOUT,
            )
        },
        |trace| restore_services(trace, &baseline),
    );
    trace.mark("stopped_phase_result", &format!("{phase:?}"));
    trace.mark("service_recovery_result", &format!("{recovery:?}"));
    // A failed restore is not fatal: the readiness loop below keeps driving
    // `start` for the whole boot budget, which is the only thing that can still
    // bring the screen back.  It stays in the trace as the reason.
    if let Err(error) = &recovery {
        error!("service restore did not converge: {error:#}");
    }

    // `stop` did not stop anything: the old framework still owns the display.
    // Every readiness signal is already good, so there is no black screen to
    // wait out.  Undo the property we cleared and report the real cause.
    let framework_untouched = !teardown_confirmed.get()
        && previous_pid.is_some_and(|previous| {
            system_server(Instant::now() + Duration::from_secs(3)).is_ok_and(|pid| pid == previous)
        });
    if framework_untouched {
        // Report this as a failure, not as a finished reboot: the display never
        // went away because nothing was restarted, so claiming success would
        // hide the very defect this path keeps hitting.
        restore_boot_completed(trace, boot_completed_before);
        let reason = match &phase {
            Ok(()) => "stop had no effect on the framework".to_string(),
            Err(error) => format!("{error:#}"),
        };
        trace.mark("restart_noop", &reason);
        return Err(anyhow::anyhow!(
            "soft reboot had no effect: framework still PID {}, {reason}",
            previous_pid.unwrap_or(0)
        ));
    }

    let service_stage = trace.command(
        "on_services",
        Command::new("/proc/self/exe").arg("services"),
        Instant::now() + defs::SOFT_REBOOT_CONTROL_TIMEOUT,
    );
    let ready = wait_for_framework(trace, previous_pid, teardown_confirmed.get());
    trace.mark("framework_ready", &format!("{ready:?}"));
    // The screen is the only thing the user can judge this by.  Once the
    // framework is verified up, an earlier post-fs-data or `services` failure
    // is reported in the trace and in logcat, but it must not turn a recovered
    // device into a reported failure.
    ready?;
    if let Err(error) = &phase {
        warn!("post-fs-data did not complete, framework recovered anyway: {error:#}");
    }
    if let Err(error) = &service_stage {
        warn!("service stage did not complete, framework recovered anyway: {error:#}");
    }
    trace.command(
        "on_boot_completed",
        Command::new("/proc/self/exe").arg("boot-completed"),
        Instant::now() + defs::SOFT_REBOOT_CONTROL_TIMEOUT,
    )
}

pub fn soft_reboot() -> Result<()> {
    ksucalls::ensure_uapi_version_matched().context("soft reboot requires a matching UAPI")?;
    utils::daemonize_with(true, || {
        switch_mnt_ns(1)?;
        chdir("/")?;
        Ok(())
    })?;
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(Path::new(defs::WORKING_DIR).join("soft_reboot.lock"))
        .context("open soft reboot lock")?;
    ensure!(
        lock.metadata()?.is_file(),
        "soft reboot lock is not a regular file"
    );
    lock.try_lock()
        .context("another soft reboot may already be running")?;
    let mut trace =
        StageLog::open().context("cannot persist soft reboot trace; services unchanged")?;
    // Verified before the first `stop`: a reboot with no durable trace is a
    // blind reboot, and that is exactly what has been happening.
    trace.ensure_writable()?;
    let result = perform_soft_reboot(&mut trace);
    trace.mark("finish", &format!("{result:?}"));
    if let Err(error) = &result {
        error!("soft reboot did not complete: {error:#}");
    }
    result
}
