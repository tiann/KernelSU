//!
//! A standalone multi-architecture injector for KernelSU LKM capsules in raw
//! kernel images (`Image` / `bzImage`).
//!
//! The crate carries no KernelSU-specific policy: it turns a raw kernel image
//! plus one or more `.ko` modules into a patched image (and back) while
//! recording everything the bootstrap needs in a self-contained capsule.

pub(crate) mod backend;
pub(crate) mod bootstrap;
pub(crate) mod btf;
pub(crate) mod bytes;
pub(crate) mod capsule;
pub(crate) mod elf;
pub(crate) mod image;
pub(crate) mod modinfo;
pub(crate) mod pipeline;
pub(crate) mod restore;
pub(crate) mod symbols;

#[cfg(feature = "arch-arm64")]
pub(crate) mod arm64;
#[cfg(feature = "arch-x86_64")]
pub(crate) mod x86_64;
#[cfg(feature = "arch-x86_64")]
pub(crate) mod x86_64_layout;

mod error;
pub use error::{Error, Result};

// ---------------------------------------------------------------------------
// Architectures
// ---------------------------------------------------------------------------

/// A kernel architecture understood by this crate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arch {
    /// 64-bit ARM (`Image`).
    Arm64,
    /// x86-64 (`bzImage`).
    X86_64,
}

impl Arch {
    /// The architecture label used by the release assets and diagnostics.
    pub const fn name(self) -> &'static str {
        match self {
            Arch::Arm64 => "aarch64",
            Arch::X86_64 => "x86_64",
        }
    }

    /// The ELF `e_machine` identifier for this architecture.
    pub const fn elf_machine(self) -> u16 {
        match self {
            Arch::Arm64 => elf::EM_AARCH64,
            Arch::X86_64 => elf::EM_X86_64,
        }
    }

    /// Map an ELF `e_machine` to an architecture, if it is one we know.
    pub const fn from_elf_machine(machine: u16) -> Option<Self> {
        match machine {
            elf::EM_AARCH64 => Some(Arch::Arm64),
            elf::EM_X86_64 => Some(Arch::X86_64),
            _ => None,
        }
    }

    /// The architecture of the machine this build runs on, if supported.
    pub fn current_target() -> Option<Self> {
        if cfg!(target_arch = "aarch64") {
            Some(Arch::Arm64)
        } else if cfg!(target_arch = "x86_64") {
            Some(Arch::X86_64)
        } else {
            None
        }
    }
}

impl std::fmt::Display for Arch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

#[cfg(all(feature = "arch-arm64", feature = "arch-x86_64"))]
static SUPPORTED_ARCHES: &[Arch] = &[Arch::Arm64, Arch::X86_64];
#[cfg(all(feature = "arch-arm64", not(feature = "arch-x86_64")))]
static SUPPORTED_ARCHES: &[Arch] = &[Arch::Arm64];
#[cfg(all(not(feature = "arch-arm64"), feature = "arch-x86_64"))]
static SUPPORTED_ARCHES: &[Arch] = &[Arch::X86_64];
#[cfg(not(any(feature = "arch-arm64", feature = "arch-x86_64")))]
static SUPPORTED_ARCHES: &[Arch] = &[];

/// The architectures this build can patch.
pub fn supported_arches() -> &'static [Arch] {
    SUPPORTED_ARCHES
}

/// Whether this build can patch `arch`.
pub fn is_arch_supported(arch: Arch) -> bool {
    supported_arches().contains(&arch)
}

/// Lightweight raw kernel magic detection for both supported architectures.
///
/// This always examines both signatures, even when the matching backend is not
/// compiled in, so `patch`/`verify`/`restore`/`inspect` can report
/// [`Error::UnsupportedArchitecture`] precisely instead of "unrecognized".
pub fn detect_arch(kernel: &[u8]) -> Option<Arch> {
    const ARM64_MAGIC_OFFSET: usize = 0x38;
    const ARM64_MAGIC: &[u8; 4] = b"ARM\x64";
    if kernel.len() >= ARM64_MAGIC_OFFSET + ARM64_MAGIC.len()
        && &kernel[ARM64_MAGIC_OFFSET..ARM64_MAGIC_OFFSET + ARM64_MAGIC.len()] == ARM64_MAGIC
    {
        return Some(Arch::Arm64);
    }
    if backend::is_x86_bz_image_magic(kernel) {
        return Some(Arch::X86_64);
    }
    None
}

// ---------------------------------------------------------------------------
// Report types shared with the engine
// ---------------------------------------------------------------------------

/// A module's `vermagic` before and after an override.
#[derive(Clone, Debug)]
pub struct VermagicRewrite {
    pub previous: String,
    pub current: String,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct BtfReport {
    pub file_offset: usize,
    pub size: usize,
    pub type_count: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct ModuleInjectionReport {
    pub index: usize,
    pub name: String,
    pub size: usize,
    pub args: String,
    pub optional: bool,
    pub vermagic: Option<VermagicRewrite>,
    pub fixup_count: usize,
    pub chained_symbols: Vec<(String, String)>,
    pub unresolved: Vec<String>,
}

#[derive(Debug)]
pub(crate) struct ImageInjectionReport {
    pub arch: &'static backend::ArchDescriptor,
    pub kernel_release: String,
    pub btf: Option<BtfReport>,
    pub replaced: Option<restore::ReplacedInjection>,
    pub kallsyms_layout: &'static str,
    pub kallsyms_count: usize,
    pub capsule_offset: usize,
    pub capsule_size: usize,
    pub bootstrap_offset: usize,
    pub bootstrap_size: usize,
    pub modules: Vec<ModuleInjectionReport>,
    pub details: backend::ReportDetails,
}

// ---------------------------------------------------------------------------
// Public API types
// ---------------------------------------------------------------------------

/// One kernel module to inject.
#[derive(Clone, Debug)]
pub struct ModuleInput {
    pub bytes: Vec<u8>,
    /// Arguments handed to `load_module()`.
    pub args: String,
    /// Continue the chain if this module fails to load.
    pub optional: bool,
    /// Optional display name; defaults to the module's `.modinfo name=`.
    pub label: Option<String>,
}

/// Metadata read from a kernel module `.ko`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleInfo {
    pub name: String,
    pub vermagic: Option<String>,
    pub depends: Vec<String>,
    pub arch: Option<Arch>,
}

/// BTF information recovered from the kernel, when present.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BtfInfo {
    pub file_offset: usize,
    pub size: usize,
    pub type_count: usize,
}

/// Options for [`patch`].
#[derive(Clone, Copy, Debug)]
pub struct PatchOptions {
    /// Allow re-patching an already patched image (undoing the previous one).
    pub allow_repatch: bool,
    /// Verify the freshly built image before returning it.
    pub verify_after_patch: bool,
    /// Rewrite each injected module's `vermagic` to match the target kernel.
    pub override_vermagic: bool,
}

impl Default for PatchOptions {
    fn default() -> Self {
        Self {
            allow_repatch: true,
            verify_after_patch: true,
            override_vermagic: false,
        }
    }
}

/// Per-module summary of an injection.
#[derive(Clone, Debug)]
pub struct PatchedModuleSummary {
    pub index: usize,
    pub name: String,
    pub size: usize,
    pub args: String,
    pub optional: bool,
    pub vermagic: Option<VermagicRewrite>,
    pub fixup_count: usize,
    pub chained_symbols: Vec<(String, String)>,
    pub unresolved: Vec<String>,
}

/// The result of [`patch`]: the patched raw kernel image plus a report.
#[derive(Clone, Debug)]
pub struct PatchOutput {
    pub arch: Arch,
    pub kernel_release: String,
    /// True when a prior injection was undone before re-patching.
    pub repatched: bool,
    /// Capsule of the injection that was replaced, when `repatched`.
    pub replaced_capsule_offset: Option<usize>,
    pub replaced_capsule_size: Option<usize>,
    pub replaced_sites: Option<usize>,
    pub btf: Option<BtfInfo>,
    pub kallsyms_layout: &'static str,
    pub kallsyms_count: usize,
    pub capsule_offset: usize,
    pub capsule_size: usize,
    pub bootstrap_offset: usize,
    pub bootstrap_size: usize,
    pub modules: Vec<PatchedModuleSummary>,
    pub details: Vec<(String, String)>,
    pub patched_kernel: Vec<u8>,
}

/// The result of [`verify`].
#[derive(Clone, Debug)]
pub struct VerifyReport {
    pub arch: Arch,
    pub patched: bool,
    pub capsule_offset: usize,
    pub capsule_size: usize,
    pub patched_sites: usize,
    pub patched_caves: usize,
    pub original_content_len: u64,
    pub details: Vec<(String, String)>,
}

/// The result of [`restore`]: the restored raw kernel image plus a report.
#[derive(Clone, Debug)]
pub struct RestoreOutput {
    pub arch: Arch,
    pub capsule_offset: usize,
    pub capsule_size: usize,
    pub patched_sites: usize,
    pub patched_caves: usize,
    pub original_content_len: u64,
    pub details: Vec<(String, String)>,
    pub restored_kernel: Vec<u8>,
}

/// The result of [`inspect`].
#[derive(Clone, Debug)]
pub struct KernelStatus {
    pub arch: Arch,
    pub arch_supported: bool,
    pub patched: bool,
    pub capsule_version: Option<u32>,
    pub restore_version: Option<u16>,
    pub modules: Vec<ModuleInfo>,
    pub restorable: bool,
    pub kernel_release: Option<String>,
    /// Full `linux_banner` line recovered from the decompressed kernel, when present.
    ///
    /// This carries the same banner `kernel_release` was derived from, which lets
    /// callers scan the decompressed bytes for a KMI tag even when the release
    /// string itself does not name one.
    pub kernel_banner: Option<String>,
    pub capsule_offset: Option<usize>,
    pub capsule_size: Option<usize>,
    pub hook_name: Option<String>,
}

impl KernelStatus {
    fn unsupported(arch: Arch) -> Self {
        Self {
            arch,
            arch_supported: false,
            patched: false,
            capsule_version: None,
            restore_version: None,
            modules: Vec::new(),
            restorable: false,
            kernel_release: None,
            kernel_banner: None,
            capsule_offset: None,
            capsule_size: None,
            hook_name: None,
        }
    }

    fn clean(arch: Arch, kernel_release: Option<String>, kernel_banner: Option<String>) -> Self {
        Self {
            arch,
            arch_supported: true,
            patched: false,
            capsule_version: None,
            restore_version: None,
            modules: Vec::new(),
            restorable: false,
            kernel_release,
            kernel_banner,
            capsule_offset: None,
            capsule_size: None,
            hook_name: None,
        }
    }
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// Read metadata from a kernel module `.ko` without patching anything.
pub fn inspect_module(ko_bytes: &[u8]) -> Result<ModuleInfo> {
    let machine = module_elf_machine(ko_bytes)
        .ok_or_else(|| Error::InvalidModule("not a little-endian ELF64 object".to_owned()))?;
    let name = modinfo::read_module_name(ko_bytes)
        .ok_or_else(|| Error::InvalidModule("module has no .modinfo name= entry".to_owned()))?;
    let vermagic = modinfo::module_vermagic(ko_bytes, machine).ok().flatten();
    let depends = modinfo::read_module_field(ko_bytes, "depends")
        .map(|value| {
            value
                .split(',')
                .map(str::trim)
                .filter(|entry| !entry.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    Ok(ModuleInfo {
        name,
        vermagic,
        depends,
        arch: Arch::from_elf_machine(machine),
    })
}

/// Inspect a raw kernel image: architecture, injection status and capsule data.
pub fn inspect(kernel: &[u8]) -> Result<KernelStatus> {
    let arch = detect_arch(kernel).ok_or(Error::UnrecognizedKernel)?;
    if !is_arch_supported(arch) {
        return Ok(KernelStatus::unsupported(arch));
    }
    let backend = backend::detect_backend(kernel)?;
    let desc = backend.descriptor();
    let unpacked = backend.unpack(kernel)?;
    let kernel_banner = linux_banner_line(&unpacked.content);
    let kernel_release = linux_banner_release(&unpacked.content);
    let Some(patched) = restore::open_injection(&unpacked.content, desc.e_machine)? else {
        return Ok(KernelStatus::clean(arch, kernel_release, kernel_banner));
    };

    let capsules = capsule::find_capsules(&unpacked.content);
    let view = capsules
        .iter()
        .find(|view| view.offset == patched.capsule_offset);
    let (capsule_version, modules) = match view {
        Some(view) => (
            Some(view.version),
            view.modules
                .iter()
                .filter_map(|entry| module_info_from_capsule(&unpacked.content, entry))
                .collect::<Vec<_>>(),
        ),
        None => (None, Vec::new()),
    };

    Ok(KernelStatus {
        arch,
        arch_supported: true,
        patched: true,
        capsule_version,
        restore_version: Some(restore::RESTORE_VERSION),
        modules,
        restorable: !patched.record.sites.is_empty(),
        kernel_release,
        kernel_banner,
        capsule_offset: Some(patched.capsule_offset),
        capsule_size: Some(patched.capsule_size),
        hook_name: None,
    })
}

/// Inject one or more kernel modules into a raw kernel image.
pub fn patch(
    kernel: &[u8],
    modules: &[ModuleInput],
    options: &PatchOptions,
) -> Result<PatchOutput> {
    let arch = detect_arch(kernel).ok_or(Error::UnrecognizedKernel)?;
    if !is_arch_supported(arch) {
        return Err(Error::UnsupportedArchitecture(arch));
    }
    if modules.is_empty() {
        return Err(Error::Other(anyhow::anyhow!(
            "at least one kernel module is required"
        )));
    }
    let backend = backend::detect_backend(kernel)?;
    if !options.allow_repatch {
        let desc = backend.descriptor();
        let unpacked = backend.unpack(kernel)?;
        if restore::open_injection(&unpacked.content, desc.e_machine)?.is_some() {
            return Err(Error::AlreadyPatched);
        }
    }

    let chain: Vec<pipeline::ChainModuleInput<'_>> = modules
        .iter()
        .map(|module| pipeline::ChainModuleInput {
            name: module_display_name(module),
            bytes: &module.bytes,
            load_args: module.args.clone(),
            optional: module.optional,
        })
        .collect();

    let prepared = pipeline::prepare_injection(backend, kernel)?;
    let (patched_kernel, report) = prepared.inject(&chain, options.override_vermagic)?;
    let output = patch_output_from_report(arch, report, patched_kernel);

    if options.verify_after_patch {
        let backend = backend::detect_backend(&output.patched_kernel)?;
        let desc = backend.descriptor();
        let unpacked = backend.unpack(&output.patched_kernel)?;
        restore::open_patched_image(&unpacked.content, desc.e_machine, desc.container_name)?;
    }

    Ok(output)
}

/// Verify that a patched raw kernel image is intact and restorable.
pub fn verify(kernel: &[u8]) -> Result<VerifyReport> {
    let arch = detect_arch(kernel).ok_or(Error::UnrecognizedKernel)?;
    if !is_arch_supported(arch) {
        return Err(Error::UnsupportedArchitecture(arch));
    }
    let backend = backend::detect_backend(kernel)?;
    let desc = backend.descriptor();
    let unpacked = backend.unpack(kernel)?;
    restore::open_patched_image(&unpacked.content, desc.e_machine, desc.container_name)
        .map_err(|error| error.downcast::<Error>().unwrap_or(Error::NotPatched))?;
    let verified = pipeline::verify_and_restore_content(backend, kernel)?;
    let report = &verified.report;
    Ok(VerifyReport {
        arch,
        patched: true,
        capsule_offset: report.capsule_offset,
        capsule_size: report.capsule_size,
        patched_sites: report.patched_sites,
        patched_caves: report.patched_caves,
        original_content_len: report.original_content_len,
        details: report_details(&report.details),
    })
}

/// Restore a patched raw kernel image to its original bytes.
pub fn restore(kernel: &[u8]) -> Result<RestoreOutput> {
    let arch = detect_arch(kernel).ok_or(Error::UnrecognizedKernel)?;
    if !is_arch_supported(arch) {
        return Err(Error::UnsupportedArchitecture(arch));
    }
    let backend = backend::detect_backend(kernel)?;
    let desc = backend.descriptor();
    let unpacked = backend.unpack(kernel)?;
    restore::open_patched_image(&unpacked.content, desc.e_machine, desc.container_name)
        .map_err(|error| error.downcast::<Error>().unwrap_or(Error::NotPatched))?;
    let restored = pipeline::restore_image(backend, kernel)?;
    let report = &restored.report;
    Ok(RestoreOutput {
        arch,
        capsule_offset: report.capsule_offset,
        capsule_size: report.capsule_size,
        patched_sites: report.patched_sites,
        patched_caves: report.patched_caves,
        original_content_len: report.original_content_len,
        details: report_details(&report.details),
        restored_kernel: restored.image,
    })
}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

fn module_elf_machine(module: &[u8]) -> Option<u16> {
    if module.len() >= 20 && module.starts_with(b"\x7fELF") && module[4] == 2 && module[5] == 1 {
        Some(u16::from_le_bytes([module[18], module[19]]))
    } else {
        None
    }
}

fn module_display_name(module: &ModuleInput) -> String {
    if let Some(label) = &module.label
        && !label.is_empty()
    {
        return label.clone();
    }
    modinfo::read_module_name(&module.bytes).unwrap_or_else(|| "module".to_owned())
}

fn module_info_from_capsule(
    content: &[u8],
    entry: &capsule::CapsuleModuleView,
) -> Option<ModuleInfo> {
    let bytes =
        content.get(entry.module_offset..entry.module_offset.checked_add(entry.module_size)?)?;
    let name = modinfo::read_module_name(bytes)?;
    let machine = module_elf_machine(bytes);
    let vermagic =
        machine.and_then(|machine| modinfo::module_vermagic(bytes, machine).ok().flatten());
    Some(ModuleInfo {
        name,
        vermagic,
        depends: Vec::new(),
        arch: machine.and_then(Arch::from_elf_machine),
    })
}

/// The full `linux_banner` line (minus the `Linux version ` prefix), read
/// from the decompressed kernel image.
fn linux_banner_line(content: &[u8]) -> Option<String> {
    const NEEDLE: &[u8] = b"Linux version ";
    let position = content
        .windows(NEEDLE.len())
        .position(|window| window == NEEDLE)?;
    let tail = &content[position + NEEDLE.len()..];
    let line_end = tail
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(tail.len());
    if line_end == 0 {
        return None;
    }
    Some(String::from_utf8_lossy(&tail[..line_end]).into_owned())
}

fn linux_banner_release(content: &[u8]) -> Option<String> {
    let line = linux_banner_line(content)?;
    let release_end = line.find(' ').unwrap_or(line.len());
    if release_end == 0 {
        return None;
    }
    Some(line[..release_end].to_owned())
}

fn report_details(details: &[(&'static str, String)]) -> Vec<(String, String)> {
    details
        .iter()
        .map(|(label, value)| ((*label).to_owned(), value.clone()))
        .collect()
}

fn patch_output_from_report(
    arch: Arch,
    report: ImageInjectionReport,
    patched_kernel: Vec<u8>,
) -> PatchOutput {
    let arch = Arch::from_elf_machine(report.arch.e_machine).unwrap_or(arch);
    let (repatched, replaced_capsule_offset, replaced_capsule_size, replaced_sites) =
        match report.replaced.as_ref() {
            Some(replaced) => (
                true,
                Some(replaced.capsule_offset),
                Some(replaced.capsule_size),
                Some(replaced.patched_sites),
            ),
            None => (false, None, None, None),
        };
    let btf = report.btf.map(|btf| BtfInfo {
        file_offset: btf.file_offset,
        size: btf.size,
        type_count: btf.type_count,
    });
    PatchOutput {
        arch,
        kernel_release: report.kernel_release,
        repatched,
        replaced_capsule_offset,
        replaced_capsule_size,
        replaced_sites,
        btf,
        kallsyms_layout: report.kallsyms_layout,
        kallsyms_count: report.kallsyms_count,
        capsule_offset: report.capsule_offset,
        capsule_size: report.capsule_size,
        bootstrap_offset: report.bootstrap_offset,
        bootstrap_size: report.bootstrap_size,
        modules: report
            .modules
            .into_iter()
            .map(|module| PatchedModuleSummary {
                index: module.index,
                name: module.name,
                size: module.size,
                args: module.args,
                optional: module.optional,
                vermagic: module.vermagic,
                fixup_count: module.fixup_count,
                chained_symbols: module.chained_symbols,
                unresolved: module.unresolved,
            })
            .collect(),
        details: report_details(&report.details),
        patched_kernel,
    }
}
