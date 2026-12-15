//!
//! Public and internal data contracts shared across the LKM injector.
//!
//! This module is a leaf: it depends on no other module of the crate.  Every
//! other module may depend on it.

// ---------------------------------------------------------------------------
// ELF machine identifiers
// ---------------------------------------------------------------------------

/// ELF `e_machine` for 64-bit ARM.
pub const EM_AARCH64: u16 = 183;
/// ELF `e_machine` for x86-64.
pub const EM_X86_64: u16 = 62;
/// ELF `e_machine` for RISC-V.
pub const EM_RISCV: u16 = 243;

/// Human-readable label for an ELF `e_machine` identifier.
pub fn arch_label(e_machine: u16) -> &'static str {
    match e_machine {
        EM_AARCH64 => "AArch64",
        EM_X86_64 => "x86-64",
        EM_RISCV => "RISC-V",
        _ => "unknown",
    }
}

// ---------------------------------------------------------------------------
// Architecture descriptor / report types
// ---------------------------------------------------------------------------

/// Static metadata describing one kernel architecture supported by the injector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArchDescriptor {
    /// Persistent ELF `e_machine` identifier.
    pub e_machine: u16,
    /// Human-readable architecture label.
    pub name: &'static str,
    /// Kernel image container name (e.g. `Image`, `bzImage`).
    pub container_name: &'static str,
    /// Target pointer size in bytes.
    pub pointer_size: u8,
    /// Embedded `ET_REL` bootstrap stub object bytes.
    pub bootstrap_object: &'static [u8],
}

/// Key-value diagnostic lines appended to injection/restore reports.
pub type ReportDetails = Vec<(&'static str, String)>;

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
            Arch::Arm64 => EM_AARCH64,
            Arch::X86_64 => EM_X86_64,
        }
    }

    /// Map an ELF `e_machine` to an architecture, if it is one we know.
    pub const fn from_elf_machine(machine: u16) -> Option<Self> {
        match machine {
            EM_AARCH64 => Some(Arch::Arm64),
            EM_X86_64 => Some(Arch::X86_64),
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

// ---------------------------------------------------------------------------
// Report types shared with the engine
// ---------------------------------------------------------------------------

/// A module's `vermagic` before and after an override.
#[derive(Clone, Debug)]
pub struct VermagicRewrite {
    pub previous: String,
    pub current: String,
}

// ---------------------------------------------------------------------------
// Public API types
// ---------------------------------------------------------------------------

/// Candidate metadata for [`crate::resolve_module_selector`].
#[derive(Debug, Clone, Copy)]
pub struct ModuleSelectorCandidate<'a> {
    pub name: Option<&'a str>,
    pub file_stem: Option<&'a str>,
}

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

/// Options for `patch`.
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

/// The result of `patch`: the patched raw kernel image plus a report.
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

/// The result of `verify`.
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

/// The result of `restore`: the restored raw kernel image plus a report.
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

/// The result of `inspect`.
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
}

impl KernelStatus {
    pub(crate) fn unsupported(arch: Arch) -> Self {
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
        }
    }

    pub(crate) fn clean(
        arch: Arch,
        kernel_release: Option<String>,
        kernel_banner: Option<String>,
    ) -> Self {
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
        }
    }
}
