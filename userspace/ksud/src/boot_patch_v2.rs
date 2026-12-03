//!
//! Thin ksud adapter over the standalone lkm-injector crate.
//!
//! All raw-kernel parsing, relocation, capsule handling and bootstrap linking
//! live in lkm_injector; this module only keeps the ksud-specific policy:
//! CLI argument handling, KMI selection for the bundled module, Android
//! boot-image (un)packing and partition flashing.

use std::fmt::Write as _;
use std::fs;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};

use android_bootimg::parser::BootImage;
use android_bootimg::patcher::BootImagePatchOption;

use anyhow::{Context, Result, anyhow, bail, ensure};

use regex_lite::Regex;

use lkm_injector::{
    Arch, ModuleInput, PatchOptions, PatchOutput, RestoreOutput, VerifyReport, detect_arch,
    inspect, inspect_module, patch, restore, verify,
};

use crate::{assets, boot_patch};

#[cfg(target_os = "android")]
mod android {
    use super::Result;
    use anyhow::{Context, anyhow, bail, ensure};
    use regex_lite::Regex;
    use std::fs::OpenOptions;
    use std::io::Write;
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use crate::assets::BOOTCTL_PATH;
    use crate::defs::ADB_DIR;
    use crate::utils;

    /// Reject non-GKI kernels before touching the boot partition.
    pub(super) fn ensure_gki_kernel() -> Result<()> {
        let version = get_kernel_version()?;
        ensure!(is_gki_kernel_version(version), "only support GKI kernel");
        Ok(())
    }

    fn get_kernel_version() -> Result<(i32, i32, i32)> {
        let uname = rustix::system::uname();
        let version = uname.release().to_string_lossy();
        let re = Regex::new(r"(\d+)\.(\d+)\.(\d+)")?;
        if let Some(captures) = re.captures(&version) {
            let major = captures
                .get(1)
                .and_then(|m| m.as_str().parse::<i32>().ok())
                .ok_or_else(|| anyhow!("Major version parse error"))?;
            let minor = captures
                .get(2)
                .and_then(|m| m.as_str().parse::<i32>().ok())
                .ok_or_else(|| anyhow!("Minor version parse error"))?;
            let patch = captures
                .get(3)
                .and_then(|m| m.as_str().parse::<i32>().ok())
                .ok_or_else(|| anyhow!("Patch version parse error"))?;
            Ok((major, minor, patch))
        } else {
            Err(anyhow!("Invalid kernel version string"))
        }
    }

    const fn is_gki_kernel_version(version: (i32, i32, i32)) -> bool {
        version.0 > 5 || (version.0 == 5 && version.1 >= 10)
    }

    fn get_slot_suffix(ota: bool) -> String {
        let mut slot_suffix = utils::getprop("ro.boot.slot_suffix").unwrap_or_default();
        if !slot_suffix.is_empty() && ota {
            if slot_suffix == "_a" {
                slot_suffix = "_b".to_string();
            } else {
                slot_suffix = "_a".to_string();
            }
        }
        slot_suffix
    }

    /// The boot block device node for the current (or OTA-toggled) slot.
    pub(super) fn auto_boot_partition_path(ota: bool, partition: Option<&str>) -> Result<PathBuf> {
        if let Some(part) = partition {
            ensure!(
                part == "boot",
                "partition '{part}' is not supported for v2 kernel image patching; only 'boot' is supported"
            );
        }
        let slot_suffix = get_slot_suffix(ota);
        Ok(PathBuf::from(format!(
            "/dev/block/by-name/boot{slot_suffix}"
        )))
    }

    /// Write data to the boot block device, unlocking it read-write first.
    pub(super) fn flash_partition(partition: &str, data: &[u8]) -> Result<()> {
        let mut blk = OpenOptions::new()
            .write(true)
            .truncate(false)
            .create(false)
            .open(partition)
            .with_context(|| format!("open {partition}"))?;
        unsafe {
            const BLKROSET: i32 = libc::_IO(0x12, 93);
            let mut val: libc::c_int = 0;
            if libc::ioctl(blk.as_raw_fd(), BLKROSET, &raw mut val) != 0 {
                bail!("Failed to set rw for {partition}: {}", *libc::__errno());
            }
        }
        blk.write_all(data).context("flash boot failed")?;
        blk.sync_all().context("sync boot failed")?;
        Ok(())
    }

    /// Switch the active slot back after writing the inactive OTA slot.
    pub(super) fn post_ota() -> Result<()> {
        let status = Command::new(BOOTCTL_PATH).arg("hal-info").status()?;
        if !status.success() {
            return Ok(());
        }

        let current_slot = Command::new(BOOTCTL_PATH)
            .arg("get-current-slot")
            .output()?
            .stdout;
        let current_slot = String::from_utf8(current_slot)?;
        let current_slot = current_slot.trim();
        let target_slot = i32::from(current_slot == "0");

        Command::new(BOOTCTL_PATH)
            .arg(format!("set-active-boot-slot {target_slot}"))
            .status()?;

        let post_fs_data = Path::new(ADB_DIR).join("post-fs-data.d");
        utils::ensure_dir_exists(&post_fs_data)?;
        let post_ota_sh = post_fs_data.join("post_ota.sh");

        let sh_content = format!(
            r"
{BOOTCTL_PATH} mark-boot-successful
rm -f {BOOTCTL_PATH}
rm -f /data/adb/post-fs-data.d/post_ota.sh
"
        );

        std::fs::write(&post_ota_sh, sh_content)?;
        std::fs::set_permissions(post_ota_sh, std::fs::Permissions::from_mode(0o755))?;

        Ok(())
    }
}

// ---------------------------------------------------------------------------
// CLI and top-level argument types.
// ---------------------------------------------------------------------------

// The flags mirror the classic boot-patch switches one to one; a bit set of
// switches would be less readable on the command line.
#[allow(clippy::struct_excessive_bools)]
#[derive(clap::Args, Debug)]
pub struct BootPatchV2Args {
    /// Source boot image or raw kernel image (Image/bzImage); auto-selected on Android if omitted
    #[arg(short, long)]
    pub boot: Option<PathBuf>,

    /// Kernel module(s) to inject in load order (repeatable; use @bundled for the built-in KMI kernelsu.ko)
    #[arg(short, long, value_name = "SPEC")]
    pub module: Vec<String>,

    /// Output file or directory; defaults to kernelsu_patched_<timestamp>.img (skipped when --flash is used alone)
    #[arg(short, long, alias = "out")]
    pub output: Option<PathBuf>,

    /// File name of the output when writing to a directory or default output
    #[arg(long, default_value = None)]
    pub out_name: Option<String>,

    /// Override KMI version for @bundled module selection
    #[arg(long, default_value = None)]
    pub kmi: Option<String>,

    /// Replace an existing output file
    #[arg(long, default_value = "false")]
    pub force: bool,

    /// Patch the inactive OTA slot when --boot is omitted and mark it active after --flash (Android only)
    #[cfg(target_os = "android")]
    #[arg(short = 'u', long, default_value = "false")]
    pub ota: bool,

    /// Flash the patched boot image to the boot partition (Android only)
    #[cfg(target_os = "android")]
    #[arg(short, long, default_value = "false")]
    pub flash: bool,

    /// Target partition override (only 'boot' is valid for v2; Android only)
    #[cfg(target_os = "android")]
    #[arg(long, default_value = None)]
    pub partition: Option<String>,

    /// load_module() arguments for a single injected module, e.g. "bundled=1"
    ///
    /// This is the raw escape hatch: the string is stored in the capsule and
    /// handed to load_module() by the bootstrap.  The ramdisk's /ksu_config
    /// is deliberately ignored -- the stub loads the module before ksuinit
    /// runs, so ksuinit skips it and those settings would never reach the
    /// module.
    ///
    /// Conflicts with the named flags below: pass either the raw string or the
    /// flags, never both.
    #[arg(
        long,
        conflicts_with_all = [
            "allow_shell",
            "no_custom_rc",
            "no_preinit",
            "force_feature",
            "block_module",
            "bundled"
        ]
    )]
    pub module_args: Option<String>,

    /// Per-module load_module() arguments (<TARGET>=<ARGS>, repeatable).
    /// <TARGET> matches a 0-based index (0 or #0), .modinfo name=, or file stem.
    #[arg(long = "module-args-for", value_name = "TARGET=ARGS")]
    pub module_args_for: Vec<String>,

    /// Mark a module as optional so load failure does not abort the chain (<TARGET>, repeatable).
    #[arg(long = "optional-module", value_name = "TARGET")]
    pub optional_module: Vec<String>,

    #[command(flatten)]
    pub config: boot_patch::KsuConfigArgs,

    /// Mark the kernelsu module as the bundled one (bundled=1)
    #[arg(long, default_value = "false")]
    pub bundled: bool,

    /// Rewrite the injected modules' vermagic to match this kernel
    ///
    /// Most builds do not need this: Android/GKI kernels check the KMI CRCs
    /// rather than the release string, so a module built for the same KMI loads
    /// even when the kernel versions differ.  Use it when a normal boot ends in
    /// "version magic '...' should be '...'" -- it performs the same rewrite
    /// ksuinit does after such a failure, so the module loads on kernels that
    /// insist on an exact match.
    #[arg(long, default_value = "false")]
    pub override_vermagic: bool,
}

impl BootPatchV2Args {
    /// The arguments the bootstrap hands to load_module() for a single module.
    ///
    /// Either the raw --module-args string, or the ones the named flags spell
    /// out -- the same module_param names the classic boot-patch writes into
    /// the ramdisk's /ksu_config.  clap guarantees the two cannot be combined.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn load_args(&self) -> String {
        if let Some(args) = &self.module_args {
            return args.clone();
        }
        self.ksu_config_load_args()
    }

    fn ksu_config_load_args(&self) -> String {
        let mut args = Vec::new();
        if self.bundled {
            args.push("bundled=1".to_owned());
        }
        self.config.apply(&mut args);
        args.join(" ")
    }
}

#[allow(clippy::struct_excessive_bools)]
#[derive(clap::Args, Debug)]
pub struct BootRestoreV2Args {
    /// Patched boot image or raw kernel image; auto-selected on Android if omitted
    #[arg(short, long)]
    pub boot: Option<PathBuf>,

    /// Output file or directory; defaults to kernelsu_restore_<timestamp>.img
    #[arg(short, long, alias = "out")]
    pub output: Option<PathBuf>,

    /// File name of the output when writing to a directory or default output
    #[arg(long, default_value = None)]
    pub out_name: Option<String>,

    /// Replace an existing output file
    #[arg(long, default_value = "false")]
    pub force: bool,

    /// Only check the capsule, the record and the restored SHA-256
    #[arg(long, default_value = "false")]
    pub verify_only: bool,

    /// Restore from the inactive OTA slot when --boot is omitted (Android only)
    #[cfg(target_os = "android")]
    #[arg(short = 'u', long, default_value = "false")]
    pub ota: bool,

    /// Flash the restored image to the boot partition (Android only)
    #[cfg(target_os = "android")]
    #[arg(short, long, default_value = "false")]
    pub flash: bool,

    /// Target partition override (only 'boot' is valid for v2; Android only)
    #[cfg(target_os = "android")]
    #[arg(long, default_value = None)]
    pub partition: Option<String>,
}

// ---------------------------------------------------------------------------
// Report rendering.
// ---------------------------------------------------------------------------

/// Human-readable architecture label and kernel container name, matching the
/// strings the previous in-tree implementation printed.
const fn arch_display(arch: Arch) -> (&'static str, &'static str) {
    match arch {
        Arch::Arm64 => ("AArch64", "Image"),
        Arch::X86_64 => ("x86-64", "bzImage"),
    }
}

fn format_patch_report(report: &PatchOutput) -> String {
    let (arch_name, container) = arch_display(report.arch);
    let mut out = String::new();
    let _ = writeln!(out, "- Architecture: {arch_name} ({container})");
    if report.repatched {
        let _ = writeln!(
            out,
            "- Previous injection: undone ({} instructions, capsule 0x{:x}, {} bytes)",
            report.replaced_sites.unwrap_or(0),
            report.replaced_capsule_offset.unwrap_or(0),
            report.replaced_capsule_size.unwrap_or(0),
        );
    }
    let _ = writeln!(out, "- Kernel: {}", report.kernel_release);
    match report.btf {
        Some(btf) => {
            let _ = writeln!(
                out,
                "- BTF: v1 at 0x{:x}, {} bytes, {} types",
                btf.file_offset, btf.size, btf.type_count
            );
        }
        None => {
            let _ = writeln!(out, "- BTF: unavailable; using built-in GKI ABI");
        }
    }
    let _ = writeln!(
        out,
        "- Kallsyms: {} ({} symbols)",
        report.kallsyms_layout, report.kallsyms_count
    );
    let _ = writeln!(
        out,
        "- Bootstrap: offset 0x{:x}, {} bytes",
        report.bootstrap_offset, report.bootstrap_size
    );
    for module in &report.modules {
        let _ = writeln!(
            out,
            "- Module[{}] {}: {} bytes, optional={}, args={:?}, fixups={}, unresolved={}",
            module.index,
            module.name,
            module.size,
            module.optional,
            module.args,
            module.fixup_count,
            module.unresolved.len()
        );
        if let Some(vermagic) = &module.vermagic {
            let _ = writeln!(
                out,
                "  - Vermagic overridden: {} -> {}",
                vermagic.previous, vermagic.current
            );
        }
        if !module.chained_symbols.is_empty() {
            let deps = module
                .chained_symbols
                .iter()
                .map(|(symbol, exporter)| format!("{symbol} <- {exporter}"))
                .collect::<Vec<_>>()
                .join(", ");
            let _ = writeln!(out, "  - Chained symbols: {deps}");
        }
        if !module.unresolved.is_empty() {
            let _ = writeln!(
                out,
                "  - Native resolver symbols: {}",
                module.unresolved.join(", ")
            );
        }
    }
    for (label, value) in &report.details {
        let _ = writeln!(out, "- {label}: {value}");
    }
    out
}

fn format_restore_body(
    arch: Arch,
    capsule_offset: usize,
    capsule_size: usize,
    patched_sites: usize,
    patched_caves: usize,
    original_content_len: u64,
    details: &[(String, String)],
) -> String {
    let (arch_name, container) = arch_display(arch);
    let mut out = String::new();
    let _ = writeln!(out, "- Architecture: {arch_name} ({container})");
    let _ = writeln!(
        out,
        "- Capsule: offset 0x{capsule_offset:x}, {capsule_size} bytes removed"
    );
    let _ = writeln!(
        out,
        "- Undone: {patched_sites} patched instructions, {patched_caves} bootstrap {}",
        if patched_caves == 1 { "cave" } else { "caves" }
    );
    let _ = writeln!(
        out,
        "- Kernel image: 0x{original_content_len:x} bytes, SHA-256 matches the original"
    );
    for (label, value) in details {
        if label.is_empty() {
            let _ = writeln!(out, "- {value}");
        } else {
            let _ = writeln!(out, "- {label}: {value}");
        }
    }
    out
}

fn format_restore_report(report: &RestoreOutput) -> String {
    format_restore_body(
        report.arch,
        report.capsule_offset,
        report.capsule_size,
        report.patched_sites,
        report.patched_caves,
        report.original_content_len,
        &report.details,
    )
}

fn format_verify_report(report: &VerifyReport) -> String {
    format_restore_body(
        report.arch,
        report.capsule_offset,
        report.capsule_size,
        report.patched_sites,
        report.patched_caves,
        report.original_content_len,
        &report.details,
    )
}

// ---------------------------------------------------------------------------
// Raw kernel detection.
// ---------------------------------------------------------------------------

/// Whether data is a raw kernel image instead of an Android boot image.
fn is_known_raw_kernel(data: &[u8]) -> bool {
    !data.starts_with(b"ANDROID!") && detect_arch(data).is_some()
}

#[cfg(test)]
fn is_raw_kernel(data: &[u8]) -> bool {
    is_known_raw_kernel(data)
}

// ---------------------------------------------------------------------------
// KMI parsing.
// ---------------------------------------------------------------------------

/// Recover the KMI from a kernel release or vermagic string, e.g.
/// `6.6.30-android15-8-g12345678` -> `android15-6.6`.
fn parse_kmi_str(version: &str) -> Result<String> {
    let re = Regex::new(r"(.* )?(\d+\.\d+)(\S+)?(android\d+)(.*)")?;
    let cap = re
        .captures(version)
        .ok_or_else(|| anyhow!("Failed to get KMI from boot/modules"))?;
    let android_version = cap.get(4).map_or("", |m| m.as_str());
    let kernel_version = cap.get(2).map_or("", |m| m.as_str());
    Ok(format!("{android_version}-{kernel_version}"))
}

// ---------------------------------------------------------------------------
// Output and boot source resolution.
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
struct OutputSpec {
    path: PathBuf,
    force: bool,
}

impl OutputSpec {
    fn resolve(
        out: Option<&Path>,
        out_name: Option<&str>,
        default_prefix: &str,
        force: bool,
    ) -> Result<Self> {
        if let Some(name) = out_name {
            ensure!(!name.is_empty(), "--out-name must not be empty");
        }
        let make_default_name = || {
            let now = chrono::Utc::now();
            format!("{default_prefix}_{}.img", now.format("%Y%m%d_%H%M%S"))
        };
        let path = if let Some(out_path) = out {
            let has_trailing_sep = out_path.to_string_lossy().ends_with(['/', '\\']);
            if out_path.is_dir() {
                let name = out_name.map_or_else(make_default_name, str::to_owned);
                out_path.join(name)
            } else if out_name.is_some() || has_trailing_sep {
                ensure!(
                    !out_path.is_file(),
                    "--out-name cannot be used when -o/--output points to an existing file: {}",
                    out_path.display()
                );
                let name = out_name.map_or_else(make_default_name, str::to_owned);
                out_path.join(name)
            } else {
                out_path.to_path_buf()
            }
        } else {
            let dir = std::env::current_dir()?;
            let name = out_name.map_or_else(make_default_name, str::to_owned);
            dir.join(name)
        };
        Ok(Self { path, force })
    }

    fn ensure_is_free(&self, inputs: &[(&str, &Path)]) -> Result<()> {
        if !self.path.exists() {
            return Ok(());
        }
        let output = std::fs::canonicalize(&self.path)
            .with_context(|| format!("cannot resolve output {}", self.path.display()))?;
        for (label, input) in inputs {
            let input = std::fs::canonicalize(input)
                .with_context(|| format!("cannot resolve {label} {}", input.display()))?;
            ensure!(output != input, "refusing to overwrite the input {label}");
        }
        ensure!(
            self.force,
            "output already exists: {}; use --force",
            output.display()
        );
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum BootSource {
    File(PathBuf),
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    BlockDevice(PathBuf),
}

impl BootSource {
    /// Resolve the input image: a user-supplied file, or -- on Android -- the
    /// `boot` block device of the current (or OTA-toggled) slot.
    fn resolve(boot: Option<&Path>, ota: bool, partition: Option<&str>) -> Result<Self> {
        if let Some(image) = boot {
            #[cfg(target_os = "android")]
            if let Some(part) = partition {
                ensure!(
                    part == "boot",
                    "partition '{part}' is not supported for v2 kernel image patching; only 'boot' is supported"
                );
            }
            #[cfg(not(target_os = "android"))]
            let _ = (ota, partition);
            ensure!(image.exists(), "boot image not found: {}", image.display());
            return Ok(Self::File(std::fs::canonicalize(image)?));
        }
        #[cfg(target_os = "android")]
        {
            Ok(Self::BlockDevice(android::auto_boot_partition_path(
                ota, partition,
            )?))
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = (ota, partition);
            bail!("Please specify a boot image");
        }
    }

    fn path(&self) -> &Path {
        match self {
            Self::File(path) | Self::BlockDevice(path) => path,
        }
    }

    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    const fn is_file(&self) -> bool {
        matches!(self, Self::File(_))
    }
}

// ---------------------------------------------------------------------------
// Boot image / raw kernel handling.
// ---------------------------------------------------------------------------

/// The boot image bytes and the raw kernel block inside it.
struct BootKernel {
    boot_data: Option<Vec<u8>>,
    raw_kernel: Vec<u8>,
}

impl BootKernel {
    const fn is_boot_image(&self) -> bool {
        self.boot_data.is_some()
    }

    /// How the messages and the report name this input.
    const fn label(&self) -> &'static str {
        if self.is_boot_image() {
            "boot image"
        } else {
            "kernel image"
        }
    }
}

fn read_boot_kernel(boot: &Path) -> Result<BootKernel> {
    let data =
        fs::read(boot).with_context(|| format!("cannot read kernel image {}", boot.display()))?;
    if is_known_raw_kernel(&data) {
        let arch = detect_arch(&data).context("unrecognized raw kernel image format")?;
        println!("- Reading raw kernel image ({})", arch_display(arch).1);
        return Ok(BootKernel {
            boot_data: None,
            raw_kernel: data,
        });
    }
    println!("- Reading boot image");
    let mut raw_kernel = Vec::new();
    {
        let boot_image = BootImage::parse(&data).with_context(|| {
            format!(
                "{} is neither a raw kernel image (Image/bzImage) nor an Android boot image",
                boot.display()
            )
        })?;
        let kernel = boot_image
            .get_blocks()
            .get_kernel()
            .context("boot image does not contain a kernel")?;
        println!("- Decompressing kernel");
        kernel
            .dump(&mut raw_kernel, false)
            .context("cannot decompress boot kernel")?;
    }
    Ok(BootKernel {
        boot_data: Some(data),
        raw_kernel,
    })
}

/// Undo the container: a patched kernel image is written back as it is, a
/// patched boot kernel is compressed into the boot image it came from.
fn repack_boot_kernel(state: &BootKernel, kernel: Vec<u8>) -> Result<Vec<u8>> {
    let Some(boot_data) = &state.boot_data else {
        return Ok(kernel);
    };
    let boot_image = BootImage::parse(boot_data).context("cannot parse boot image")?;
    println!("- Repacking boot image");
    let mut patcher = BootImagePatchOption::new(&boot_image);
    patcher.replace_kernel(Box::new(Cursor::new(kernel)), false);
    let mut repacked = Cursor::new(Vec::with_capacity(boot_data.len()));
    patcher
        .patch(&mut repacked)
        .context("cannot repack boot image")?;
    Ok(repacked.into_inner())
}

fn write_boot_image(repacked: &[u8], output: &Path, source: &Path, label: &str) -> Result<()> {
    let output_parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(output_parent)
        .with_context(|| format!("cannot create output directory {}", output_parent.display()))?;
    let mut temporary =
        tempfile::NamedTempFile::new_in(output_parent).context("cannot create temporary output")?;
    temporary
        .write_all(repacked)
        .with_context(|| format!("cannot write patched {label}"))?;
    temporary.flush().context("cannot flush patched output")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let meta = fs::metadata(source)
            .with_context(|| format!("cannot stat {label} {}", source.display()))?;
        let mode = if meta.is_file() {
            meta.permissions().mode() & 0o777
        } else {
            0o644
        };
        temporary
            .as_file()
            .set_permissions(fs::Permissions::from_mode(mode))
            .with_context(|| format!("cannot copy {label} permissions"))?;
    }
    temporary.persist(output).map_err(|error| {
        anyhow!(
            "cannot persist {label} {}: {}",
            output.display(),
            error.error
        )
    })?;
    println!("- Output {label} written to {}", output.display());
    Ok(())
}

// ---------------------------------------------------------------------------
// KMI selection and bundled module loading.
// ---------------------------------------------------------------------------

/// Resolve KMI after container unpacking and linux_banner recovery:
/// 1. Explicit --kmi override
/// 2. linux_banner release string recovered from the unpacked kernel
/// 3. Fallback scan over the decompressed linux_banner line -- never the
///    compressed raw container bytes, which would scan compressed data on a
///    raw `bzImage` input.
fn resolve_kmi_for_injection(
    explicit_kmi: Option<&str>,
    kernel_release: &str,
    kernel_banner: Option<&str>,
) -> Result<String> {
    if let Some(kmi) = explicit_kmi {
        ensure!(!kmi.is_empty(), "--kmi must not be empty");
        return Ok(kmi.to_owned());
    }
    if let Ok(kmi) = parse_kmi_str(kernel_release) {
        return Ok(kmi);
    }
    if let Some(banner) = kernel_banner {
        // `parse_kmi` scans NUL-terminated banners; the recovered line has its
        // terminator stripped, so restore it before scanning.
        let mut bytes = banner.as_bytes().to_vec();
        bytes.push(0);
        if let Ok(kmi) = boot_patch::parse_kmi(&bytes) {
            return Ok(kmi);
        }
    }
    bail!("cannot detect KMI from the boot image kernel")
}

/// The kernelsu.ko that ships with KernelSU for kmi, as it is laid out in
/// the release assets (aarch64/..., x86_64/...); boot-patch-v2 uses it
/// when --module is not given or @bundled is specified.
fn bundled_module_name(arch: Arch, kmi: &str) -> String {
    #[cfg(target_os = "android")]
    {
        let _ = arch;
        format!("{kmi}_kernelsu.ko")
    }
    #[cfg(not(target_os = "android"))]
    {
        format!("{}/{kmi}_kernelsu.ko", arch.name())
    }
}

fn read_module_name(bytes: &[u8]) -> Option<String> {
    inspect_module(bytes).ok().map(|info| info.name)
}

fn load_bundled_module(arch: Arch, kmi: &str) -> Result<Vec<u8>> {
    let name = bundled_module_name(arch, kmi);
    println!("- KMI: {kmi}");
    println!("- Using bundled module: {name}");
    Ok(assets::get_asset_data(&name)
        .with_context(|| format!("no bundled KernelSU module for KMI {kmi}: {name}"))?
        .into_owned())
}

// ---------------------------------------------------------------------------
// Module chain policy resolution (ksud-specific CLI semantics).
// ---------------------------------------------------------------------------

struct LoadedModuleSpec {
    display_name: String,
    modinfo_name: Option<String>,
    file_stem: Option<String>,
    is_bundled: bool,
    bytes: Vec<u8>,
}

impl LoadedModuleSpec {
    fn is_kernelsu(&self) -> bool {
        self.is_bundled || self.modinfo_name.as_deref() == Some("kernelsu")
    }
}

fn resolve_module_target(specs: &[LoadedModuleSpec], target: &str) -> Result<usize> {
    ensure!(!target.is_empty(), "module target must not be empty");
    if let Some(rest) = target.strip_prefix('#') {
        ensure!(
            !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()),
            "invalid module index target '{target}'"
        );
        let idx: usize = rest
            .parse()
            .with_context(|| format!("invalid module index target '{target}'"))?;
        ensure!(
            idx < specs.len(),
            "module target '{target}' is out of range (chain has {} modules)",
            specs.len()
        );
        return Ok(idx);
    }
    if target.bytes().all(|b| b.is_ascii_digit()) {
        let idx: usize = target
            .parse()
            .with_context(|| format!("invalid module index target '{target}'"))?;
        ensure!(
            idx < specs.len(),
            "module target '{target}' is out of range (chain has {} modules)",
            specs.len()
        );
        return Ok(idx);
    }

    let matches: Vec<usize> = specs
        .iter()
        .enumerate()
        .filter_map(|(idx, spec)| {
            let matched = spec.modinfo_name.as_deref() == Some(target)
                || spec.file_stem.as_deref() == Some(target)
                || (spec.is_bundled && target == "@bundled");
            matched.then_some(idx)
        })
        .collect();

    if matches.is_empty() {
        bail!("module target '{target}' did not match any module in the chain");
    }
    if matches.len() > 1 {
        bail!(
            "module target '{target}' is ambiguous (matches module indices {matches:?}); specify 0-based index or #index"
        );
    }
    Ok(matches[0])
}

fn resolve_chain_policies(
    args: &BootPatchV2Args,
    specs: &[LoadedModuleSpec],
) -> Result<Vec<(String, bool)>> {
    ensure!(!specs.is_empty(), "at least one kernel module is required");
    args.config.validate()?;

    if args.module_args.is_some() {
        ensure!(
            specs.len() == 1,
            "--module-args cannot be used with {} modules; use --module-args-for <TARGET>=<ARGS> instead",
            specs.len()
        );
        ensure!(
            args.module_args_for.is_empty(),
            "cannot combine --module-args with --module-args-for"
        );
    }

    let mut assigned_args: Vec<Option<String>> = vec![None; specs.len()];
    for entry in &args.module_args_for {
        let Some((target, raw_args)) = entry.split_once('=') else {
            bail!("invalid --module-args-for '{entry}': expected <TARGET>=<ARGS>");
        };
        let idx = resolve_module_target(specs, target)?;
        ensure!(
            assigned_args[idx].is_none(),
            "duplicate --module-args-for assignment for module #{idx} (target '{target}')"
        );
        assigned_args[idx] = Some(raw_args.to_owned());
    }

    let mut optional_flags = vec![false; specs.len()];
    for target in &args.optional_module {
        let idx = resolve_module_target(specs, target)?;
        optional_flags[idx] = true;
    }

    let ksu_args = args.ksu_config_load_args();
    if !ksu_args.is_empty() {
        let ksu_indices: Vec<usize> = specs
            .iter()
            .enumerate()
            .filter_map(|(idx, spec)| spec.is_kernelsu().then_some(idx))
            .collect();
        ensure!(
            !ksu_indices.is_empty(),
            "KernelSU config flags (--bundled/--allow-shell/--no-custom-rc/--no-preinit/--force-feature/--block-module) require a kernelsu module (@bundled or .modinfo name=kernelsu) in the chain"
        );
        ensure!(
            ksu_indices.len() == 1,
            "multiple kernelsu modules found in chain ({ksu_indices:?}); cannot disambiguate target for KernelSU config flags"
        );
        let ksu_idx = ksu_indices[0];
        ensure!(
            assigned_args[ksu_idx].is_none(),
            "cannot combine --module-args-for on the kernelsu module (#{ksu_idx}) with --bundled or KernelSU config flags"
        );
        assigned_args[ksu_idx] = Some(ksu_args);
    }

    if let Some(raw) = &args.module_args {
        assigned_args[0] = Some(raw.clone());
    }

    Ok(assigned_args
        .into_iter()
        .zip(optional_flags)
        .map(|(arg, optional)| (arg.unwrap_or_default(), optional))
        .collect())
}

// ---------------------------------------------------------------------------
// Entry points.
// ---------------------------------------------------------------------------

pub fn patch_boot(args: &BootPatchV2Args) -> Result<()> {
    #[cfg(target_os = "android")]
    let (ota, flash, partition) = (args.ota, args.flash, args.partition.as_deref());
    #[cfg(not(target_os = "android"))]
    let (ota, flash, partition): (bool, bool, Option<&str>) = (false, false, None);

    #[cfg(target_os = "android")]
    if args.boot.is_none() {
        android::ensure_gki_kernel()?;
    }

    let boot_source = BootSource::resolve(args.boot.as_deref(), ota, partition)?;

    #[cfg(target_os = "android")]
    if !boot_source.is_file() {
        println!("- Bootdevice: {}", boot_source.path().display());
    }

    let raw_specs: Vec<String> = if args.module.is_empty() {
        vec!["@bundled".to_owned()]
    } else {
        args.module.clone()
    };

    let mut bundled_count = 0usize;
    let mut module_paths: Vec<PathBuf> = Vec::new();
    for spec in &raw_specs {
        if spec == "@bundled" {
            bundled_count += 1;
            ensure!(
                bundled_count <= 1,
                "@bundled may only be specified once in --module"
            );
        } else {
            let path = PathBuf::from(spec);
            ensure!(
                path.is_file(),
                "kernel module does not exist: {}",
                path.display()
            );
            module_paths.push(path);
        }
    }

    #[cfg(target_os = "android")]
    let should_write_output = !flash || args.output.is_some() || args.out_name.is_some();
    #[cfg(not(target_os = "android"))]
    let should_write_output = true;

    let output_spec = if should_write_output {
        let mut inputs: Vec<(&str, &Path)> = vec![("input image", boot_source.path())];
        for path in &module_paths {
            inputs.push(("kernel module", path.as_path()));
        }
        let spec = OutputSpec::resolve(
            args.output.as_deref(),
            args.out_name.as_deref(),
            "kernelsu_patched",
            args.force,
        )?;
        spec.ensure_is_free(&inputs)?;
        Some(spec)
    } else {
        None
    };

    #[cfg(target_os = "android")]
    if flash {
        let _ = assets::ensure_binaries(false);
    }

    let state = read_boot_kernel(boot_source.path())?;
    if flash {
        ensure!(
            state.is_boot_image(),
            "--flash writes a boot image; use --output with a raw kernel image"
        );
    }

    println!("- Recovering BTF/kallsyms and kernel metadata");
    let status = inspect(&state.raw_kernel)?;
    if !status.arch_supported {
        return Err(lkm_injector::Error::UnsupportedArchitecture(status.arch).into());
    }
    let arch = status.arch;

    let mut specs = Vec::with_capacity(raw_specs.len());
    for (idx, spec) in raw_specs.iter().enumerate() {
        if spec == "@bundled" {
            let kmi = resolve_kmi_for_injection(
                args.kmi.as_deref(),
                status.kernel_release.as_deref().unwrap_or_default(),
                status.kernel_banner.as_deref(),
            )?;
            let bytes = load_bundled_module(arch, &kmi)?;
            let modinfo_name = read_module_name(&bytes);
            let display_name = modinfo_name
                .clone()
                .unwrap_or_else(|| "kernelsu".to_owned());
            specs.push(LoadedModuleSpec {
                display_name,
                modinfo_name,
                file_stem: None,
                is_bundled: true,
                bytes,
            });
        } else {
            let path = Path::new(spec);
            println!("- Module[{idx}]: {}", path.display());
            let bytes = fs::read(path)
                .with_context(|| format!("cannot read kernel module {}", path.display()))?;
            let modinfo_name = read_module_name(&bytes);
            let file_stem = path.file_stem().and_then(|s| s.to_str()).map(str::to_owned);
            let display_name = modinfo_name
                .clone()
                .or_else(|| file_stem.clone())
                .unwrap_or_else(|| spec.clone());
            specs.push(LoadedModuleSpec {
                display_name,
                modinfo_name,
                file_stem,
                is_bundled: false,
                bytes,
            });
        }
    }

    let policies = resolve_chain_policies(args, &specs)?;
    let modules: Vec<ModuleInput> = specs
        .into_iter()
        .zip(policies)
        .map(|(spec, (load_args, optional))| {
            if !load_args.is_empty() {
                println!("- Module '{}' params: {load_args}", spec.display_name);
            }
            ModuleInput {
                bytes: spec.bytes,
                args: load_args,
                optional,
                label: Some(spec.display_name),
            }
        })
        .collect();

    println!("- Injecting module chain");
    let options = PatchOptions {
        allow_repatch: true,
        verify_after_patch: true,
        override_vermagic: args.override_vermagic,
    };
    let output = patch(&state.raw_kernel, &modules, &options)?;
    print!("{}", format_patch_report(&output));

    let repacked = repack_boot_kernel(&state, output.patched_kernel)?;
    if let Some(spec) = &output_spec {
        write_boot_image(&repacked, &spec.path, boot_source.path(), state.label())?;
    }

    #[cfg(target_os = "android")]
    if flash {
        let target_partition = android::auto_boot_partition_path(ota, partition)?;
        println!("- Flashing {}", target_partition.display());
        android::flash_partition(&target_partition.display().to_string(), &repacked)?;
        if ota {
            android::post_ota()?;
        }
    }
    Ok(())
}

/// Undo a boot-patch-v2 injection, using only what the capsule records.
pub fn restore_boot(args: &BootRestoreV2Args) -> Result<()> {
    #[cfg(target_os = "android")]
    let (ota, flash, partition) = (args.ota, args.flash, args.partition.as_deref());
    #[cfg(not(target_os = "android"))]
    let (ota, flash, partition): (bool, bool, Option<&str>) = (false, false, None);

    let boot_source = BootSource::resolve(args.boot.as_deref(), ota, partition)?;

    #[cfg(target_os = "android")]
    if !boot_source.is_file() {
        println!("- Bootdevice: {}", boot_source.path().display());
    }

    if args.verify_only {
        let state = read_boot_kernel(boot_source.path())?;
        println!("- Reading the restore record");
        let verified = verify(&state.raw_kernel)?;
        print!("{}", format_verify_report(&verified));
        println!("- Nothing written (--verify-only)");
        return Ok(());
    }

    #[cfg(target_os = "android")]
    let should_write_output = !flash || args.output.is_some() || args.out_name.is_some();
    #[cfg(not(target_os = "android"))]
    let should_write_output = true;

    let output_spec = if should_write_output {
        let spec = OutputSpec::resolve(
            args.output.as_deref(),
            args.out_name.as_deref(),
            "kernelsu_restore",
            args.force,
        )?;
        spec.ensure_is_free(&[("input image", boot_source.path())])?;
        Some(spec)
    } else {
        None
    };

    #[cfg(target_os = "android")]
    if flash {
        let _ = assets::ensure_binaries(false);
    }

    let state = read_boot_kernel(boot_source.path())?;
    if flash {
        ensure!(
            state.is_boot_image(),
            "--flash writes a boot image; use --output with a raw kernel image"
        );
    }
    println!("- Reading the restore record");
    let restored = restore(&state.raw_kernel)?;
    print!("{}", format_restore_report(&restored));

    let repacked = repack_boot_kernel(&state, restored.restored_kernel)?;
    if let Some(spec) = &output_spec {
        write_boot_image(&repacked, &spec.path, boot_source.path(), state.label())?;
    }
    #[cfg(target_os = "android")]
    if flash {
        let target_partition = android::auto_boot_partition_path(ota, partition)?;
        println!("- Flashing {}", target_partition.display());
        android::flash_partition(&target_partition.display().to_string(), &repacked)?;
        if ota {
            android::post_ota()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;

    #[derive(Parser)]
    struct TestCli {
        #[command(flatten)]
        patch: BootPatchV2Args,
    }

    fn parse(extra: &[&str]) -> Result<TestCli, clap::Error> {
        let mut argv = vec!["ksud", "-b", "boot.img", "-o", "out.img"];
        argv.extend_from_slice(extra);
        TestCli::try_parse_from(argv)
    }

    fn fake_spec(name: &str, stem: Option<&str>, is_bundled: bool) -> LoadedModuleSpec {
        LoadedModuleSpec {
            display_name: name.to_owned(),
            modinfo_name: Some(name.to_owned()),
            file_stem: stem.map(str::to_owned),
            is_bundled,
            bytes: Vec::new(),
        }
    }

    /// The named flags spell out the same module_param names the classic
    /// boot-patch writes into the ramdisk's /ksu_config.
    #[test]
    fn config_flags_become_load_args() {
        assert_eq!(parse(&[]).unwrap().patch.load_args(), "");
        assert_eq!(
            parse(&["--allow-shell"]).unwrap().patch.load_args(),
            "allow_shell=1"
        );
        assert_eq!(
            parse(&["--no-custom-rc", "--bundled"])
                .unwrap()
                .patch
                .load_args(),
            "bundled=1 norc=1"
        );
        assert_eq!(
            parse(&["--bundled", "--no-custom-rc", "--allow-shell"])
                .unwrap()
                .patch
                .load_args(),
            "bundled=1 norc=1 allow_shell=1"
        );
        assert_eq!(
            parse(&["--no-preinit"]).unwrap().patch.load_args(),
            "preinit=0"
        );
        assert_eq!(
            parse(&["--module-args", "ksu_probe=1"])
                .unwrap()
                .patch
                .load_args(),
            "ksu_probe=1"
        );
        assert_eq!(
            parse(&["--force-feature", "su_compat=0"])
                .unwrap()
                .patch
                .load_args(),
            "force_feature=su_compat:0"
        );
        assert_eq!(
            parse(&[
                "--bundled",
                "--allow-shell",
                "--force-feature",
                "su_compat=0",
                "--force-feature",
                "adb_root=1"
            ])
            .unwrap()
            .patch
            .load_args(),
            "bundled=1 allow_shell=1 force_feature=su_compat:0,adb_root:1"
        );
        assert_eq!(
            parse(&["--block-module", "vr"]).unwrap().patch.load_args(),
            "block_modules=vr"
        );
        assert_eq!(
            parse(&["--block-module", "vr,vklp"])
                .unwrap()
                .patch
                .load_args(),
            "block_modules=vr,vklp"
        );
        assert_eq!(
            parse(&[
                "--bundled",
                "--allow-shell",
                "--force-feature",
                "su_compat=0",
                "--block-module",
                "vr",
                "--block-module",
                "mkp"
            ])
            .unwrap()
            .patch
            .load_args(),
            "bundled=1 allow_shell=1 force_feature=su_compat:0 block_modules=vr,mkp"
        );
    }

    /// A raw string and the named flags describe the same thing, so clap has to
    /// reject the combination instead of silently picking one of them.
    #[test]
    fn module_args_conflicts_with_the_config_flags() {
        assert!(parse(&["--module-args", "x", "--allow-shell"]).is_err());
        assert!(parse(&["--module-args", "x", "--no-custom-rc"]).is_err());
        assert!(parse(&["--module-args", "x", "--no-preinit"]).is_err());
        assert!(parse(&["--module-args", "x", "--bundled"]).is_err());
        assert!(parse(&["--module-args", "x", "--force-feature", "su_compat=0"]).is_err());
        assert!(parse(&["--module-args", "x", "--block-module", "vr"]).is_err());
    }

    #[test]
    fn repeated_module_cli_preserves_order_and_binds_policies() {
        let cli = parse(&[
            "-m",
            "a.ko",
            "-m",
            "@bundled",
            "-m",
            "b.ko",
            "--allow-shell",
            "--bundled",
            "--module-args-for",
            "a_mod=foo=1",
            "--module-args-for",
            "#2=bar=2",
            "--optional-module",
            "b",
        ])
        .unwrap();
        assert_eq!(cli.patch.module, vec!["a.ko", "@bundled", "b.ko"]);

        let specs = vec![
            fake_spec("a_mod", Some("a"), false),
            fake_spec("kernelsu", None, true),
            fake_spec("b_mod", Some("b"), false),
        ];
        let resolved = resolve_chain_policies(&cli.patch, &specs).unwrap();
        assert_eq!(
            resolved,
            vec![
                ("foo=1".to_owned(), false),
                ("bundled=1 allow_shell=1".to_owned(), false),
                ("bar=2".to_owned(), true),
            ]
        );
    }

    #[test]
    fn rejects_ksu_config_flags_without_kernelsu_module() {
        let cli = parse(&["-m", "a.ko", "-m", "b.ko", "--allow-shell"]).unwrap();
        let specs = vec![
            fake_spec("a_mod", Some("a"), false),
            fake_spec("b_mod", Some("b"), false),
        ];
        let err = resolve_chain_policies(&cli.patch, &specs).unwrap_err();
        assert!(err.to_string().contains("kernelsu"), "{err}");
    }

    #[test]
    fn rejects_ambiguous_missing_or_duplicate_module_targets() {
        let specs = vec![
            fake_spec("dup", Some("first"), false),
            fake_spec("dup", Some("second"), false),
        ];
        let missing = parse(&["-m", "x.ko", "-m", "y.ko", "--optional-module", "nope"]).unwrap();
        assert!(resolve_chain_policies(&missing.patch, &specs).is_err());

        let ambiguous = parse(&["-m", "x.ko", "-m", "y.ko", "--optional-module", "dup"]).unwrap();
        assert!(resolve_chain_policies(&ambiguous.patch, &specs).is_err());

        let dup_args = parse(&[
            "-m",
            "x.ko",
            "-m",
            "y.ko",
            "--module-args-for",
            "0=a=1",
            "--module-args-for",
            "first=b=2",
        ])
        .unwrap();
        assert!(resolve_chain_policies(&dup_args.patch, &specs).is_err());

        let multi_raw = parse(&["-m", "x.ko", "-m", "y.ko", "--module-args", "a=1"]).unwrap();
        let err = resolve_chain_policies(&multi_raw.patch, &specs).unwrap_err();
        assert!(err.to_string().contains("--module-args-for"), "{err}");
    }

    #[test]
    fn ksu_config_targets_modinfo_kernelsu_file_and_formats_report() {
        let cli = parse(&["-m", "dep.ko", "-m", "custom_ksu.ko", "--allow-shell"]).unwrap();
        let specs = vec![
            fake_spec("dep", Some("dep"), false),
            fake_spec("kernelsu", Some("custom_ksu"), false),
        ];
        let resolved = resolve_chain_policies(&cli.patch, &specs).unwrap();
        assert_eq!(
            resolved,
            vec![(String::new(), false), ("allow_shell=1".to_owned(), false),]
        );

        let conflict = parse(&[
            "-m",
            "dep.ko",
            "-m",
            "custom_ksu.ko",
            "--allow-shell",
            "--module-args-for",
            "kernelsu=x=1",
        ])
        .unwrap();
        assert!(resolve_chain_policies(&conflict.patch, &specs).is_err());

        let report = PatchOutput {
            arch: Arch::Arm64,
            kernel_release: "6.12.0".to_owned(),
            repatched: false,
            replaced_capsule_offset: None,
            replaced_capsule_size: None,
            replaced_sites: None,
            btf: None,
            kallsyms_layout: "6.4+",
            kallsyms_count: 10,
            capsule_offset: 0,
            capsule_size: 0,
            bootstrap_offset: 0x1000,
            bootstrap_size: 0x400,
            modules: vec![
                lkm_injector::PatchedModuleSummary {
                    index: 0,
                    name: "dep".to_owned(),
                    size: 100,
                    args: "foo=1".to_owned(),
                    optional: false,
                    vermagic: Some(lkm_injector::VermagicRewrite {
                        previous: "6.12.0-old".to_owned(),
                        current: "6.12.0".to_owned(),
                    }),
                    fixup_count: 1,
                    chained_symbols: Vec::new(),
                    unresolved: Vec::new(),
                },
                lkm_injector::PatchedModuleSummary {
                    index: 1,
                    name: "kernelsu".to_owned(),
                    size: 200,
                    args: "allow_shell=1".to_owned(),
                    optional: true,
                    vermagic: None,
                    fixup_count: 2,
                    chained_symbols: vec![("dep_sym".to_owned(), "dep".to_owned())],
                    unresolved: vec!["native_sym".to_owned()],
                },
            ],
            details: Vec::new(),
            patched_kernel: Vec::new(),
        };
        let rendered = format_patch_report(&report);
        assert!(rendered.contains("Module[0] dep"));
        assert!(rendered.contains("Vermagic overridden: 6.12.0-old -> 6.12.0"));
        assert!(rendered.contains("Module[1] kernelsu"));
        assert!(rendered.contains("optional=true"));
        assert!(rendered.contains("Chained symbols: dep_sym <- dep"));
        assert!(rendered.contains("Native resolver symbols: native_sym"));
    }

    #[test]
    fn block_module_list_is_validated_before_patching() {
        assert!(parse(&[]).unwrap().patch.config.validate().is_ok());
        assert!(
            parse(&["--block-module", "vr,mkp"])
                .unwrap()
                .patch
                .config
                .validate()
                .is_ok()
        );

        let many: Vec<String> = (0..30).map(|i| format!("module_name_{i:03}")).collect();
        let long = many.join(",");
        assert!(long.len() > 255);
        let cli = parse(&["--block-module", long.as_str()]).unwrap();
        assert!(cli.patch.config.validate().is_err());
    }

    #[test]
    fn raw_kernel_images_are_detected() {
        let mut bz_image = vec![0_u8; 0x210];
        bz_image[0x1fe..0x200].copy_from_slice(&0xaa55_u16.to_le_bytes());
        bz_image[0x202..0x206].copy_from_slice(b"HdrS");
        assert!(is_raw_kernel(&bz_image));
        assert_eq!(detect_arch(&bz_image), Some(Arch::X86_64));

        let mut image = vec![0_u8; 0x40];
        image[0x38..0x3c].copy_from_slice(b"ARM\x64");
        assert!(is_raw_kernel(&image));
        assert_eq!(detect_arch(&image), Some(Arch::Arm64));

        assert!(!is_raw_kernel(b"ANDROID!"));
        assert!(!is_raw_kernel(&[0_u8; 0x400]));
        assert!(detect_arch(&[0_u8; 0x400]).is_none());

        let mut boot_image = vec![0_u8; 0x40];
        boot_image[..8].copy_from_slice(b"ANDROID!");
        boot_image[0x38..0x3c].copy_from_slice(b"ARM\x64");
        assert!(!is_raw_kernel(&boot_image));
    }

    #[test]
    fn raw_kernel_input_is_written_back_as_it_is() {
        let state = BootKernel {
            boot_data: None,
            raw_kernel: vec![1, 2, 3],
        };
        assert_eq!(state.label(), "kernel image");
        assert!(!state.is_boot_image());
        assert_eq!(repack_boot_kernel(&state, vec![4, 5]).unwrap(), vec![4, 5]);

        let state = BootKernel {
            boot_data: Some(vec![0; 8]),
            raw_kernel: vec![1, 2, 3],
        };
        assert_eq!(state.label(), "boot image");
        assert!(state.is_boot_image());
    }

    #[test]
    fn resolves_kmi_from_release_and_decompressed_banner() {
        let banner = "Linux version 6.6.30-android15-8-g12345678 (build@host) #1 SMP";

        // Release-based resolution (kernel_release from the unpacked banner).
        let kmi =
            resolve_kmi_for_injection(None, "6.6.30-android15-8-g12345678", Some(banner)).unwrap();
        assert_eq!(kmi, "android15-6.6");

        // Explicit --kmi overrides everything.
        let overridden = resolve_kmi_for_injection(
            Some("android14-6.1"),
            "6.6.30-android15-8-g12345678",
            Some(banner),
        )
        .unwrap();
        assert_eq!(overridden, "android14-6.1");

        // Fallback scan over the decompressed banner when the release lacks an
        // android tag, without ever touching the compressed container bytes.
        let fallback = resolve_kmi_for_injection(None, "6.6.30", Some(banner)).unwrap();
        assert_eq!(fallback, "android15-6.6");

        // Without any banner the fallback still fails rather than scanning the
        // wrong (compressed) bytes.
        assert!(resolve_kmi_for_injection(None, "6.6.30", None).is_err());
    }

    #[test]
    fn v2_cli_args_support_optional_boot_out_alias_and_kmi() {
        #[derive(Parser)]
        struct TestRestoreCli {
            #[command(flatten)]
            restore: BootRestoreV2Args,
        }

        let patch_cli = TestCli::try_parse_from([
            "ksud",
            "--out",
            "/tmp/out_dir",
            "--out-name",
            "patched.img",
            "--kmi",
            "android15-6.6",
        ])
        .unwrap();
        assert!(patch_cli.patch.boot.is_none());
        assert_eq!(
            patch_cli.patch.output.as_deref(),
            Some(Path::new("/tmp/out_dir"))
        );
        assert_eq!(patch_cli.patch.out_name.as_deref(), Some("patched.img"));
        assert_eq!(patch_cli.patch.kmi.as_deref(), Some("android15-6.6"));
        let restore_cli = TestRestoreCli::try_parse_from([
            "ksud",
            "--out",
            "/tmp/out_dir",
            "--out-name",
            "restored.img",
            "--verify-only",
        ])
        .unwrap();
        assert!(restore_cli.restore.boot.is_none());
        assert_eq!(
            restore_cli.restore.output.as_deref(),
            Some(Path::new("/tmp/out_dir"))
        );
        assert_eq!(
            restore_cli.restore.out_name.as_deref(),
            Some("restored.img")
        );
        assert!(restore_cli.restore.verify_only);
    }

    #[test]
    fn bundled_module_uses_release_asset_layout() {
        let name = bundled_module_name(Arch::Arm64, "android12-5.10");
        #[cfg(target_os = "android")]
        assert_eq!(name, "android12-5.10_kernelsu.ko");
        #[cfg(not(target_os = "android"))]
        assert_eq!(name, "aarch64/android12-5.10_kernelsu.ko");
        // The asset itself only exists in a release build; the naming
        // convention is what this test is about.
        if let Ok(asset) = assets::get_asset_data(&name) {
            assert!(!asset.is_empty());
        }
    }

    #[test]
    fn detects_kmi_from_boot_kernel_banner() {
        let kernel = b"Linux version 6.1.157-android14-11-gki-test\0";
        assert_eq!(boot_patch::parse_kmi(kernel).unwrap(), "android14-6.1");
    }
}
