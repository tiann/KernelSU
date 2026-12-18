use adb_client::ADBDeviceExt;
use adb_client::tcp::ADBTcpDevice;
use anyhow::{Context, Result, bail};
use log::{error, info};
use prop_rs_android::resetprop::ResetProp;
use prop_rs_android::sys_prop;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::Command;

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

fn exec_shell_commands(commands: &[(&str, &[&str])], log_prefix: &str) -> Result<()> {
    for (cmd, args) in commands {
        info!("{log_prefix}: {cmd} {}", args.join(" "));
        let status = Command::new(cmd)
            .args(*args)
            .status()
            .with_context(|| format!("Failed to execute {cmd}"))?;
        if !status.success() {
            bail!("{cmd} {} exited with {status}", args.join(" "));
        }
    }
    Ok(())
}

fn enable_adb_root(port: u16) -> Result<()> {
    // We are in limited root by magica
    anyhow::ensure!(
        rustix::process::getuid().as_raw() == 0,
        "must be run as root"
    );

    sys_prop::init().context("Failed to initialize system property API")?;
    let rp = resetprop();

    let debuggable_context = sys_prop::get_context("ro.debuggable")
        .context("Failed to get context for ro.debuggable")?;
    info!("ro.debuggable context: {debuggable_context}");

    let adb_secure_context = sys_prop::get_context("ro.adb.secure")
        .context("Failed to get context for ro.adb.secure")?;
    info!("ro.adb.secure context: {adb_secure_context}");

    let props_serial = "/dev/__properties__/properties_serial";
    let debuggable_context = format!("/dev/__properties__/{debuggable_context}");
    let adb_secure_context = format!("/dev/__properties__/{adb_secure_context}");
    let port_str = port.to_string();

    // chmod property files to writable
    exec_shell_commands(
        &[
            ("chmod", &["0644", props_serial]),
            ("chmod", &["0644", &debuggable_context]),
            ("chmod", &["0644", &adb_secure_context]),
        ],
        "Executing",
    )?;

    // Set properties via internal API
    rp.set("ro.debuggable", "1")
        .context("Failed to set ro.debuggable")?;
    info!("Executing: resetprop -n ro.debuggable 1");
    rp.set("ro.adb.secure", "0")
        .context("Failed to set ro.adb.secure")?;
    info!("Executing: resetprop -n ro.adb.secure 0");

    // Restore permissions and restart adbd
    exec_shell_commands(
        &[
            ("chmod", &["0444", props_serial]),
            ("chmod", &["0444", &debuggable_context]),
            ("chmod", &["0444", &adb_secure_context]),
            ("setprop", &["service.adb.root", "1"]),
            ("setprop", &["service.adb.tcp.port", &port_str]),
            ("setprop", &["ctl.restart", "adbd"]),
        ],
        "Executing",
    )?;

    Ok(())
}

pub fn disable_adb_root() -> Result<()> {
    // We have full root now, no need to chmod
    sys_prop::init().context("Failed to initialize system property API")?;
    let rp = resetprop();

    info!("Restoring: resetprop -n ro.debuggable 0");
    rp.set("ro.debuggable", "0")
        .context("Failed to set ro.debuggable")?;

    info!("Restoring: resetprop -n ro.adb.secure 1");
    rp.set("ro.adb.secure", "1")
        .context("Failed to set ro.adb.secure")?;

    for prop in &[
        "service.adb.root",
        "service.adb.tcp.port",
        "ro.boot.selinux",
    ] {
        info!("Restoring: resetprop --delete {prop}");
        let _ = rp.delete(prop);
        if let Ok(ctx) = sys_prop::get_context(prop) {
            let _ = rp.rebuild(&ctx);
        }
    }

    exec_shell_commands(&[("setprop", &["ctl.restart", "adbd"])], "Restoring")?;

    Ok(())
}

fn connect_to_device(port: u16) -> Result<ADBTcpDevice> {
    const MAX_RETRIES: u32 = 30;
    for attempt in 1..=MAX_RETRIES {
        info!("Waiting for adbd to restart... (attempt {attempt}/{MAX_RETRIES})");
        std::thread::sleep(std::time::Duration::from_secs(1));

        let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
        info!("Connecting to ADB device at {addr}");
        match ADBTcpDevice::new(addr).context("Failed to create ADBTcpDevice") {
            Ok(device) => return Ok(device),
            Err(e) => {
                error!("Failed to connect to ADB device: {e:?}, retry after 1s");
            }
        }
    }
    bail!("Failed to connect to ADB device after {MAX_RETRIES} attempts")
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn resolve_module_path(path: &Path, working_dir: &Path) -> Result<PathBuf> {
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        working_dir.join(path)
    };
    path.canonicalize()
        .with_context(|| format!("Failed to resolve kernel module {}", path.display()))
}

fn build_late_load_command(
    self_path: &Path,
    package_name: &str,
    allow_shell: bool,
    module: Option<&Path>,
) -> String {
    let mut command = format!(
        "{} late-load --post-magica --package-name {}",
        shell_quote(&self_path.to_string_lossy()),
        shell_quote(package_name)
    );
    if allow_shell {
        command.push_str(" --allow-shell");
    }
    if let Some(path) = module {
        command.push_str(" --module ");
        command.push_str(&shell_quote(&path.to_string_lossy()));
    }
    command
}

pub fn run(port: u16, package_name: &str, allow_shell: bool, module: Option<&Path>) -> Result<()> {
    let module = if let Some(path) = module {
        let working_dir =
            std::env::current_dir().context("Failed to get current working directory")?;
        Some(resolve_module_path(path, &working_dir)?)
    } else {
        None
    };

    enable_adb_root(port)?;

    let mut device = connect_to_device(port)?;

    let self_path = std::env::current_exe().context("Failed to get self exe path")?;

    // Execute late-load with --post-magica via adb shell.
    // The late-load process has full root + su domain and will:
    // 1. Load kernelsu.ko, enforce SELinux, run stage scripts
    // 2. Restore adb properties (disable adb root/tcp mode)
    let cmd = build_late_load_command(&self_path, package_name, allow_shell, module.as_deref());
    info!("Executing '{cmd}' via adb shell...");
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    if let Err(e) = device.shell_command(&cmd, Some(&mut stdout), Some(&mut stderr)) {
        info!("adb shell finished with error (may be expected): {e}");
    }
    if !stdout.is_empty() {
        info!("stdout: {}", String::from_utf8_lossy(&stdout));
    }
    if !stderr.is_empty() {
        info!("stderr: {}", String::from_utf8_lossy(&stderr));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{build_late_load_command, resolve_module_path};
    use std::fs;
    use std::path::Path;

    #[test]
    fn embedded_module_command_preserves_default_behavior() {
        let command = build_late_load_command(
            Path::new("/data/adb/ksud"),
            "me.weishu.kernelsu",
            false,
            None,
        );

        assert_eq!(
            command,
            "'/data/adb/ksud' late-load --post-magica --package-name 'me.weishu.kernelsu'"
        );
    }

    #[test]
    fn explicit_module_and_allow_shell_are_forwarded() {
        let command = build_late_load_command(
            Path::new("/data/adb/ksud"),
            "me.weishu.kernelsu",
            true,
            Some(Path::new("/data/local/tmp/custom'kernelsu.ko")),
        );

        assert_eq!(
            command,
            r"'/data/adb/ksud' late-load --post-magica --package-name 'me.weishu.kernelsu' --allow-shell --module '/data/local/tmp/custom'\''kernelsu.ko'"
        );
    }

    #[test]
    fn relative_module_path_is_resolved_before_forwarding() {
        let working_dir = tempfile::tempdir().unwrap();
        let nested_dir = working_dir.path().join("nested");
        fs::create_dir(&nested_dir).unwrap();
        let module_path = nested_dir.join("kernelsu.ko");
        fs::write(&module_path, b"custom kernelsu module").unwrap();

        let resolved =
            resolve_module_path(Path::new("nested/kernelsu.ko"), working_dir.path()).unwrap();
        let command = build_late_load_command(
            Path::new("/data/adb/ksud"),
            "me.weishu.kernelsu",
            false,
            Some(&resolved),
        );

        assert_eq!(resolved, module_path.canonicalize().unwrap());
        assert_eq!(
            command,
            format!(
                "'/data/adb/ksud' late-load --post-magica --package-name 'me.weishu.kernelsu' --module '{}'",
                resolved.display()
            )
        );
    }
}
