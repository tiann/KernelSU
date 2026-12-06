use anyhow::{Context, Error, Ok, Result, bail};
use rustix::fs::{Mode, OFlags, open};
use rustix::process::setpgid;
use rustix::stdio::{dup2_stderr, dup2_stdin, dup2_stdout};
use std::{
    ffi::{CStr, CString, c_char, c_void},
    fs::{File, OpenOptions, create_dir_all, remove_file, write},
    io::{
        ErrorKind::{AlreadyExists, NotFound},
        Write,
    },
    path::Path,
    process::Command,
};

use crate::defs::KSU_TEMP_BACKUP_DIR_NAME;
use crate::{assets, boot_patch, defs, ksucalls, module, restorecon};
#[allow(unused_imports)]
use std::fs::{Permissions, set_permissions};
use std::os::unix::prelude::PermissionsExt;

use std::path::PathBuf;

use crate::boot_patch::BootRestoreArgs;

use rustix::{
    process,
    thread::{LinkNameSpaceType, move_into_link_name_space},
};

type PropertyReadCallback = unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char, u32);

unsafe extern "C" {
    fn __system_property_find(name: *const c_char) -> *const c_void;
    fn __system_property_read_callback(
        property_info: *const c_void,
        callback: PropertyReadCallback,
        cookie: *mut c_void,
    );
}

#[macro_export]
macro_rules! debug_select {
    ($debug:expr, $release:expr) => {{
        #[cfg(debug_assertions)]
        {
            $debug
        }
        #[cfg(not(debug_assertions))]
        {
            $release
        }
    }};
}

pub fn ensure_clean_dir(dir: impl AsRef<Path>) -> Result<()> {
    let path = dir.as_ref();
    log::debug!("ensure_clean_dir: {}", path.display());
    if path.exists() {
        log::debug!("ensure_clean_dir: {} exists, remove it", path.display());
        std::fs::remove_dir_all(path)?;
    }
    Ok(std::fs::create_dir_all(path)?)
}

pub fn ensure_file_exists<T: AsRef<Path>>(file: T) -> Result<()> {
    match File::options().write(true).create_new(true).open(&file) {
        std::result::Result::Ok(_) => Ok(()),
        Err(err) => {
            if err.kind() == AlreadyExists && file.as_ref().is_file() {
                Ok(())
            } else {
                Err(Error::from(err))
                    .with_context(|| format!("{} is not a regular file", file.as_ref().display()))
            }
        }
    }
}

pub fn ensure_dir_exists<T: AsRef<Path>>(dir: T) -> Result<()> {
    let result = create_dir_all(&dir);
    if dir.as_ref().is_dir() && result.is_ok() {
        Ok(())
    } else {
        bail!("{} is not a regular directory", dir.as_ref().display())
    }
}

pub fn ensure_binary<T: AsRef<Path>>(
    path: T,
    contents: &[u8],
    ignore_if_exist: bool,
) -> Result<()> {
    if ignore_if_exist && path.as_ref().exists() {
        return Ok(());
    }

    ensure_dir_exists(path.as_ref().parent().ok_or_else(|| {
        anyhow::anyhow!(
            "{} does not have parent directory",
            path.as_ref().to_string_lossy()
        )
    })?)?;

    if let Err(e) = remove_file(path.as_ref())
        && e.kind() != NotFound
    {
        return Err(Error::from(e))
            .with_context(|| format!("failed to unlink {}", path.as_ref().display()));
    }

    write(&path, contents)?;
    set_permissions(&path, Permissions::from_mode(0o755))?;
    Ok(())
}

unsafe extern "C" fn property_read_callback(
    cookie: *mut c_void,
    _name: *const c_char,
    value: *const c_char,
    _serial: u32,
) {
    if cookie.is_null() || value.is_null() {
        return;
    }

    let result = unsafe { &mut *cookie.cast::<Option<String>>() };
    let value = unsafe { CStr::from_ptr(value) };
    *result = Some(value.to_string_lossy().into_owned());
}

pub fn getprop(name: &str) -> Option<String> {
    let name = CString::new(name).ok()?;
    let property_info = unsafe { __system_property_find(name.as_ptr()) };
    if property_info.is_null() {
        return None;
    }

    let mut value = None;
    unsafe {
        __system_property_read_callback(
            property_info,
            property_read_callback,
            std::ptr::addr_of_mut!(value).cast(),
        );
    }
    value
}

pub fn is_safe_mode() -> bool {
    let safemode = getprop("persist.sys.safemode")
        .as_ref()
        .is_some_and(|prop| prop == "1")
        || getprop("ro.sys.safemode")
            .as_ref()
            .is_some_and(|prop| prop == "1");
    log::info!("safemode: {safemode}");
    if safemode {
        return true;
    }
    let safemode = ksucalls::check_kernel_safemode();
    log::info!("kernel_safemode: {safemode}");
    safemode
}

pub fn get_zip_uncompressed_size(zip_path: &str) -> Result<u64> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(zip_path)?)?;
    let mut total: u64 = 0;
    for i in 0..zip.len() {
        total += zip.by_index(i)?.size();
    }
    Ok(total)
}

pub fn switch_mnt_ns(pid: i32) -> Result<()> {
    use rustix::{
        fd::AsFd,
        fs::{Mode, OFlags, open},
    };
    let path = format!("/proc/{pid}/ns/mnt");
    let fd = open(path, OFlags::RDONLY, Mode::from_raw_mode(0))?;
    let current_dir = std::env::current_dir();
    move_into_link_name_space(fd.as_fd(), Some(LinkNameSpaceType::Mount))?;
    if let std::result::Result::Ok(current_dir) = current_dir {
        let _ = std::env::set_current_dir(current_dir);
    }
    Ok(())
}

fn parse_proc_environ_var(data: &[u8], target_key: &str) -> Option<String> {
    for entry in data.split(|&b| b == 0) {
        let std::result::Result::Ok(entry) = std::str::from_utf8(entry) else {
            continue;
        };
        let Some((key, value)) = entry.split_once('=') else {
            continue;
        };
        if key == target_key && !value.is_empty() {
            return Some(value.to_string());
        }
    }
    None
}

fn parse_init_exports(content: &str) -> Vec<(String, String)> {
    let mut vars = Vec::new();
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some(rest) = line
            .strip_prefix("export")
            .filter(|r| r.starts_with(|c: char| c.is_ascii_whitespace()))
        else {
            continue;
        };
        let rest = rest.trim_start();
        let Some(split_idx) = rest.find(|c: char| c.is_ascii_whitespace()) else {
            continue;
        };
        let key = &rest[..split_idx];
        let mut value = rest[split_idx..].trim();
        if value.len() >= 2 && value.starts_with('"') && value.ends_with('"') {
            value = &value[1..value.len() - 1];
        }
        if key.is_empty()
            || value.is_empty()
            || key.contains('=')
            || key.contains('\0')
            || value.contains('\0')
            || value.contains("${")
        {
            continue;
        }
        vars.push((key.to_string(), value.to_string()));
    }
    vars
}

/// Merge `PATH` from `proc_init_environ` with the `export` lines of `export_files`, later files
/// overriding earlier ones. Missing files are skipped.
fn collect_init_env_from(
    proc_init_environ: &Path,
    export_files: &[&Path],
) -> Vec<(String, String)> {
    let mut vars = std::collections::BTreeMap::new();

    match std::fs::read(proc_init_environ) {
        std::result::Result::Ok(data) => {
            if let Some(path) = parse_proc_environ_var(&data, "PATH") {
                vars.insert("PATH".to_string(), path);
            }
        }
        Err(e) if e.kind() == NotFound => {}
        Err(e) => log::warn!("failed to read {}: {e}", proc_init_environ.display()),
    }

    for file in export_files {
        match std::fs::read_to_string(file) {
            std::result::Result::Ok(content) => {
                for (key, value) in parse_init_exports(&content) {
                    vars.insert(key, value);
                }
            }
            Err(e) if e.kind() == NotFound => {}
            Err(e) => log::warn!("failed to read {}: {e}", file.display()),
        }
    }

    vars.into_iter().collect()
}

/// Collect Android's global init environment variables from `/proc/1/environ` (`PATH`),
/// `/init.environ.rc` (imported by `init.rc`), and `/data/system/environ/classpath` (written by
/// `derive_classpath` on Android 12+, loaded by `init.rc` with `load_exports`).
#[must_use]
pub fn collect_init_env() -> Vec<(String, String)> {
    collect_init_env_from(
        Path::new("/proc/1/environ"),
        &[
            Path::new("/init.environ.rc"),
            Path::new("/data/system/environ/classpath"),
        ],
    )
}

/// Whether `key` is read by the dynamic linker (`LD_PRELOAD`, `LD_LIBRARY_PATH`, ...). `init`
/// never sets these, so a caller's values must not reach module scripts and their daemons.
fn is_linker_env(key: &std::ffi::OsStr) -> bool {
    use std::os::unix::ffi::OsStrExt;
    key.as_bytes().starts_with(b"LD_")
}

/// Names of the dynamic linker variables in the current process environment.
#[must_use]
pub fn inherited_linker_env() -> Vec<std::ffi::OsString> {
    std::env::vars_os()
        .map(|(key, _)| key)
        .filter(|key| is_linker_env(key))
        .collect()
}

/// Restore Android's global init environment variables into the current process, and drop the
/// caller's dynamic linker variables.
///
/// Must only be called while the process is single-threaded (e.g., right after `daemonize()`).
pub fn restore_init_env() {
    let removed = inherited_linker_env();
    let vars = collect_init_env();
    // SAFETY: callers invoke this in a single-threaded daemonized process before spawning children.
    unsafe {
        for key in &removed {
            std::env::remove_var(key);
        }
        for (key, value) in &vars {
            std::env::set_var(key, value);
        }
    }
    if !removed.is_empty() {
        log::info!("removed inherited linker variables: {removed:?}");
    }
    if !vars.is_empty() {
        log::info!("restored {} init environment variable(s)", vars.len());
    }
}

fn switch_cgroup(grp: &str, pid: u32) {
    let path = Path::new(grp).join("cgroup.procs");
    if !path.exists() {
        return;
    }

    let fp = OpenOptions::new().append(true).open(path);
    if let std::result::Result::Ok(mut fp) = fp {
        let _ = write!(fp, "{pid}");
    }
}

pub fn switch_cgroups() {
    let pid = std::process::id();
    switch_cgroup("/acct", pid);
    switch_cgroup("/dev/cg2_bpf", pid);
    switch_cgroup("/sys/fs/cgroup", pid);

    if getprop("ro.config.per_app_memcg")
        .as_ref()
        .is_none_or(|prop| prop != "false")
    {
        switch_cgroup("/dev/memcg/apps", pid);
    }
}

pub fn umask(mask: u32) {
    process::umask(rustix::fs::Mode::from_raw_mode(mask));
}

pub fn has_magisk() -> bool {
    which::which("magisk").is_ok()
}

fn link_ksud_to_bin() -> Result<()> {
    let ksu_bin = PathBuf::from(defs::DAEMON_PATH);
    let ksu_bin_link = PathBuf::from(defs::DAEMON_LINK_PATH);
    if ksu_bin.exists() && !ksu_bin_link.exists() {
        std::os::unix::fs::symlink(&ksu_bin, &ksu_bin_link)?;
    }
    Ok(())
}

pub fn install(libadbroot: Option<PathBuf>, data_path: Option<PathBuf>) -> Result<()> {
    ensure_dir_exists(defs::ADB_DIR)?;
    let _ = std::fs::remove_file(defs::DAEMON_PATH);
    std::fs::copy(
        // We should use /proc/self/exe, DO NOT resolve the real path
        // So that if someone execute /data/adb/ksud install, ksud won't be removed unexpectedly
        "/proc/self/exe",
        defs::DAEMON_PATH,
    )?;
    restorecon::lsetfilecon(defs::DAEMON_PATH, restorecon::KSU_CON)?;
    // install binary assets
    assets::ensure_binaries(false).with_context(|| "Failed to extract assets")?;

    link_ksud_to_bin()?;

    if let Some(libadbroot) = libadbroot {
        ensure_dir_exists(defs::LIBRARY_DIR)?;
        let _ = std::fs::remove_file(defs::LIBADBROOT_PATH);
        let _ = std::fs::copy(libadbroot, defs::LIBADBROOT_PATH);
    }

    if let Some(data_path) = data_path {
        let backup_path = data_path.join(KSU_TEMP_BACKUP_DIR_NAME);
        if backup_path.is_dir() {
            for ent in backup_path.read_dir()? {
                let ent = ent?;
                if ent.file_type().is_ok_and(|v| v.is_file()) {
                    let name = ent.file_name().to_string_lossy().to_string();
                    let target = format!("{}{name}", defs::KSU_BACKUP_DIR);
                    if name.starts_with(defs::KSU_BACKUP_FILE_PREFIX)
                        && std::fs::rename(ent.path(), &target).is_err()
                    {
                        std::fs::copy(ent.path(), &target).with_context(|| {
                            format!("failed to move {} -> {target}", ent.path().display())
                        })?;
                        log::info!("move boot backup {name}");
                    }
                }
            }
            std::fs::remove_dir_all(&backup_path)?;
        }
    }

    Ok(())
}

pub fn uninstall(package_name: &str) -> Result<()> {
    if Path::new(defs::MODULE_DIR).exists() {
        println!("- Uninstall modules..");
        module::uninstall_all_modules()?;
        module::prune_modules()?;
    }
    println!("- Removing directories..");
    std::fs::remove_dir_all(defs::WORKING_DIR).ok();
    std::fs::remove_file(defs::DAEMON_PATH).ok();
    std::fs::remove_dir_all(defs::MODULE_DIR).ok();
    std::fs::remove_dir_all(defs::PREINIT_DIR_VOLD).ok();
    std::fs::remove_dir_all(defs::PREINIT_DIR_WATCHDOG).ok();
    std::fs::remove_dir_all(defs::PREINIT_DIR_DEFAULT).ok();
    println!("- Restore boot image..");
    boot_patch::restore(BootRestoreArgs {
        boot: None,
        flash: true,
        out: None,
        out_name: None,
    })?;
    println!("- Uninstall KernelSU manager..");
    Command::new("pm")
        .args(["uninstall", package_name])
        .spawn()?;
    println!("- Rebooting in 5 seconds..");
    std::thread::sleep(std::time::Duration::from_secs(5));
    Command::new("reboot").spawn()?;
    Ok(())
}

pub fn reset_std() -> Result<()> {
    let null_fd = open("/dev/null", OFlags::RDWR, Mode::empty())?;
    dup2_stdin(&null_fd)?;
    dup2_stdout(&null_fd)?;
    dup2_stderr(&null_fd)?;
    Ok(())
}

pub fn daemonize_with<F: FnOnce() -> Result<()>>(use_init_pgrp: bool, configure: F) -> Result<()> {
    if !create_daemon_impl(use_init_pgrp, configure)? {
        unsafe { libc::_exit(0) }
    }
    Ok(())
}

pub fn daemonize(use_init_pgrp: bool) -> Result<()> {
    daemonize_with(use_init_pgrp, || Ok(()))
}

pub fn create_daemon(use_init_pgrp: bool) -> Result<bool> {
    create_daemon_with(use_init_pgrp, || Ok(()))
}

pub fn create_daemon_with<F: FnOnce() -> Result<()>>(
    use_init_pgrp: bool,
    configure: F,
) -> Result<bool> {
    create_daemon_impl(use_init_pgrp, configure)
}

fn create_daemon_impl<F: FnOnce() -> Result<()>>(
    use_init_pgrp: bool,
    configure: F,
) -> Result<bool> {
    unsafe {
        let pid = libc::fork();
        if pid < 0 {
            bail!("fork error {}", std::io::Error::last_os_error());
        } else if pid > 0 {
            let mut status: i32 = -1;
            loop {
                if libc::waitpid(pid, &raw mut status, 0) < 0 {
                    if *libc::__errno() != libc::EINTR {
                        libc::_exit(1);
                    }
                } else {
                    break;
                }
            }
            if !libc::WIFEXITED(status) || libc::WEXITSTATUS(status) != 0 {
                bail!("child exited with unexpected status {status}")
            }
            return Ok(false);
        }
    }

    let do_configure = || -> Result<()> {
        detach_process_group(use_init_pgrp);
        switch_cgroups();
        configure()?;
        reset_std()?;

        unsafe {
            let pid = libc::fork();
            if pid < 0 {
                bail!("fork error {}", std::io::Error::last_os_error());
            } else if pid > 0 {
                libc::_exit(0);
            }
        }
        Ok(())
    };

    if let Err(e) = do_configure() {
        log::error!("failed to configure daemon: {e:?}");
        unsafe {
            libc::_exit(1);
        }
    }

    Ok(true)
}

pub fn detach_process_group(use_init_pgrp: bool) {
    if use_init_pgrp {
        if let Err(e) = ksucalls::set_init_pgrp() {
            log::error!("failed to switch to init group: {e:?}");
        } else {
            return;
        }
    }
    if let Err(e2) = setpgid(None, None) {
        log::error!("failed to set process group: {e2:?}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn parse_proc_environ_extracts_path_only() {
        let raw = b"INIT_AVB_VERSION=1.4\0PATH=/product/bin:/apex/com.android.art/bin:/system/bin\0SELINUX_STARTED_AT=123\0";
        assert_eq!(
            parse_proc_environ_var(raw, "PATH").as_deref(),
            Some("/product/bin:/apex/com.android.art/bin:/system/bin")
        );
        assert_eq!(parse_proc_environ_var(raw, "BOOTCLASSPATH"), None);
    }

    #[test]
    fn parse_proc_environ_skips_empty_and_invalid_utf8() {
        let raw = b"\xff\xfe=bad\0PATH=\0";
        assert_eq!(parse_proc_environ_var(raw, "PATH"), None);
    }

    #[test]
    fn parse_init_exports_handles_rc_and_classpath_syntax() {
        let rc = "\
# set up the global environment
on early-init
    export ANDROID_BOOTLOGO 1
    export ANDROID_ROOT /system
    export ANDROID_ART_ROOT /apex/com.android.art
    export QUOTED_VAL \"/data/some path\"
    export EMPTY_QUOTED \"\"
    export WITH_PROP ${ro.build.id}
    exported_not_keyword foo bar
    export MISSING_VALUE
    export BAD=KEY /value
";
        let parsed = parse_init_exports(rc);
        assert_eq!(
            parsed,
            vec![
                ("ANDROID_BOOTLOGO".to_string(), "1".to_string()),
                ("ANDROID_ROOT".to_string(), "/system".to_string()),
                (
                    "ANDROID_ART_ROOT".to_string(),
                    "/apex/com.android.art".to_string()
                ),
                ("QUOTED_VAL".to_string(), "/data/some path".to_string()),
            ]
        );
    }

    #[test]
    fn collect_init_env_merges_sources_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let proc_env = dir.path().join("environ");
        let init_rc = dir.path().join("init.environ.rc");
        let classpath = dir.path().join("classpath");

        std::fs::write(
            &proc_env,
            b"INIT_AVB_VERSION=1.4\0PATH=/apex/com.android.art/bin:/system/bin\0",
        )
        .unwrap();
        std::fs::write(
            &init_rc,
            "on early-init\n    export ANDROID_ROOT /system\n    export BOOTCLASSPATH /old.jar\n",
        )
        .unwrap();
        std::fs::write(
            &classpath,
            "export BOOTCLASSPATH /apex/core-oj.jar:/system/framework/framework.jar\n\
             export DEX2OATBOOTCLASSPATH /apex/core-oj.jar\n",
        )
        .unwrap();

        let collected: BTreeMap<_, _> =
            collect_init_env_from(&proc_env, &[init_rc.as_path(), classpath.as_path()])
                .into_iter()
                .collect();

        assert_eq!(
            collected.get("PATH").map(String::as_str),
            Some("/apex/com.android.art/bin:/system/bin")
        );
        assert_eq!(
            collected.get("ANDROID_ROOT").map(String::as_str),
            Some("/system")
        );
        assert_eq!(
            collected.get("BOOTCLASSPATH").map(String::as_str),
            Some("/apex/core-oj.jar:/system/framework/framework.jar")
        );
        assert_eq!(
            collected.get("DEX2OATBOOTCLASSPATH").map(String::as_str),
            Some("/apex/core-oj.jar")
        );
        assert!(!collected.contains_key("INIT_AVB_VERSION"));
    }

    #[test]
    fn collect_init_env_tolerates_missing_files() {
        let dir = tempfile::tempdir().unwrap();
        let proc_env = dir.path().join("missing_environ");
        let init_rc = dir.path().join("init.environ.rc");
        let missing_classpath = dir.path().join("missing_classpath");

        // Before Android 12 init.environ.rc exported BOOTCLASSPATH and there is no classpath file
        std::fs::write(
            &init_rc,
            "export ANDROID_DATA /data\nexport BOOTCLASSPATH /system/framework/core.jar\n",
        )
        .unwrap();

        let collected: BTreeMap<_, _> =
            collect_init_env_from(&proc_env, &[init_rc.as_path(), missing_classpath.as_path()])
                .into_iter()
                .collect();

        assert_eq!(
            collected.get("ANDROID_DATA").map(String::as_str),
            Some("/data")
        );
        assert_eq!(
            collected.get("BOOTCLASSPATH").map(String::as_str),
            Some("/system/framework/core.jar")
        );
        assert!(!collected.contains_key("PATH"));
    }

    #[test]
    fn is_linker_env_matches_ld_prefix_only() {
        use std::ffi::OsStr;
        assert!(is_linker_env(OsStr::new("LD_PRELOAD")));
        assert!(is_linker_env(OsStr::new("LD_LIBRARY_PATH")));
        assert!(!is_linker_env(OsStr::new("OLD_PWD")));
        assert!(!is_linker_env(OsStr::new("ld_preload")));
        assert!(!is_linker_env(OsStr::new("PATH")));
    }
}
