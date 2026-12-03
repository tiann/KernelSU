//!
//! Multi-architecture backend registry and narrow abstractions for
//! kernel image patching and restoration.

use anyhow::{Result, bail};

#[cfg(feature = "arch-arm64")]
use super::bootstrap::BOOTSTRAP_ARM64_OBJECT;
#[cfg(feature = "arch-x86_64")]
use super::bootstrap::BOOTSTRAP_X86_64_OBJECT;
use super::bootstrap::{BootstrapLayoutSpec, BootstrapRelocator, LinkedBootstrap};
use super::btf::KernelBtf;
use super::bytes::read_u16;
use super::capsule::Capsule;
use super::elf::{EM_AARCH64, EM_X86_64};
use super::image::ImageLayout;
use super::restore::{PatchedImage, RestoreCave, RestoreRecord, RestoreSite};
use super::symbols::{GkiAbi, RequiredSymbolSpec, RequiredSymbols, SymbolMap};

pub const EM_RISCV: u16 = 243;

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
/// Rebuilt kernel image bytes paired with backend report details.
pub type ContainerOutput = (Vec<u8>, ReportDetails);

/// Unpacked kernel payload and its container session.
pub struct UnpackedContainer {
    pub content: Vec<u8>,
    pub session: Box<dyn ContainerSession>,
}

/// Architecture-specific container handler spanning unpack and repack.
pub trait ContainerSession {
    /// Encode the original container metadata before any injection.
    fn default_container_state(&self) -> Result<Vec<u8>>;

    /// Parse layout and bounds on the clean decompressed image.
    fn prepare_image(
        &self,
        content: &[u8],
        original_container_state: Option<&[u8]>,
    ) -> Result<PreparedImage>;

    /// Repack a restored decompressed image back into its container.
    fn repack_restored(
        &self,
        restored_content: Vec<u8>,
        record: &RestoreRecord,
    ) -> Result<ContainerOutput>;
}

/// Decompressed image layout and target-specific patching handle.
pub struct PreparedImage {
    pub layout: Box<dyn ImageLayout>,
    pub kernel_total_size: usize,
    pub fixup_bounds_size: usize,
    pub target: Box<dyn InjectionTarget>,
}

/// Architecture-specific patch plan produced before capsule/bootstrap linking.
pub struct PatchPlan {
    pub capsule_offset: usize,
    pub original_content: Vec<u8>,
    pub sites: Vec<RestoreSite>,
    pub caves: Vec<RestoreCave>,
    pub code_offset: usize,
    pub code_cave_size: usize,
    pub code_address: u64,
    #[cfg_attr(not(feature = "arch-x86_64"), allow(dead_code))]
    pub init_code_offset: Option<usize>,
    pub init_code_cave_size: Option<usize>,
    pub init_code_address: Option<u64>,
    pub async_synchronize_full_address: u64,
    pub strndup_user_address: u64,
    pub memblock_reserve_address: u64,
    pub extra_definitions: Vec<(&'static str, u64)>,
}

/// Architecture-specific analysis, site patching, and container rebuilding.
pub trait InjectionTarget {
    fn validate_symbols(&self, required: &RequiredSymbols) -> Result<()>;

    fn analyze_and_plan(
        &self,
        content: &[u8],
        symbols: &SymbolMap,
        required: &RequiredSymbols,
        bootstrap_spec: BootstrapLayoutSpec,
        kernel_btf: Option<&KernelBtf>,
    ) -> Result<PatchPlan>;

    fn reserve_extension(&self, required: &RequiredSymbols, capsule_end: usize) -> Result<usize>;

    fn apply_and_repack(
        &self,
        content: Vec<u8>,
        plan: &PatchPlan,
        bootstrap: &LinkedBootstrap,
        capsule: &Capsule,
        abi: &GkiAbi,
        reserve_extension: usize,
    ) -> Result<ContainerOutput>;
}

/// Backend contract implemented once per supported kernel architecture.
pub trait ArchBackend: Sync {
    fn descriptor(&self) -> &'static ArchDescriptor;

    fn probe_raw_kernel(&self, data: &[u8]) -> bool;

    fn relocator(&self) -> &'static dyn BootstrapRelocator;

    fn required_symbols(&self) -> &'static [RequiredSymbolSpec];

    fn kernel_address_validator(&self) -> fn(u64) -> bool;

    fn unpack(&self, raw_kernel: &[u8]) -> Result<UnpackedContainer>;

    #[allow(dead_code)]
    fn verify_patched_site(&self, content: &[u8], site: &RestoreSite) -> Result<()>;

    fn undo_capsule_from_content(&self, content: &[u8], patched: &PatchedImage) -> Result<Vec<u8>>;
}

#[cfg(feature = "arch-arm64")]
pub const ARM64_DESCRIPTOR: ArchDescriptor = ArchDescriptor {
    e_machine: EM_AARCH64,
    name: "AArch64",
    container_name: "Image",
    pointer_size: 8,
    bootstrap_object: BOOTSTRAP_ARM64_OBJECT,
};

#[cfg(feature = "arch-x86_64")]
pub const X86_64_DESCRIPTOR: ArchDescriptor = ArchDescriptor {
    e_machine: EM_X86_64,
    name: "x86-64",
    container_name: "bzImage",
    pointer_size: 8,
    bootstrap_object: BOOTSTRAP_X86_64_OBJECT,
};

pub static BACKENDS: &[&dyn ArchBackend] = &[
    #[cfg(feature = "arch-arm64")]
    &super::arm64::ARM64_BACKEND,
    #[cfg(feature = "arch-x86_64")]
    &super::x86_64::X86_64_BACKEND,
];

pub fn supported_backends() -> &'static [&'static dyn ArchBackend] {
    BACKENDS
}

pub fn backend_for_machine(e_machine: u16) -> Option<&'static dyn ArchBackend> {
    BACKENDS
        .iter()
        .copied()
        .find(|backend| backend.descriptor().e_machine == e_machine)
}

pub fn arch_label(e_machine: u16) -> &'static str {
    if let Some(backend) = backend_for_machine(e_machine) {
        return backend.descriptor().name;
    }
    match e_machine {
        EM_AARCH64 => "AArch64",
        EM_X86_64 => "x86-64",
        EM_RISCV => "RISC-V",
        _ => "unknown",
    }
}

/// Lightweight x86 `bzImage` header magic check that does not pull in the x86
/// decompression dependencies.
pub fn is_x86_bz_image_magic(data: &[u8]) -> bool {
    data.len() >= 0x208 + 4
        && read_u16(data, 0x1fe).ok() == Some(0xaa55)
        && data.get(0x202..0x206) == Some(b"HdrS".as_slice())
}

/// Probe `raw_kernel` against the registered backends without defaulting silently.
pub fn detect_backend(raw_kernel: &[u8]) -> Result<&'static dyn ArchBackend> {
    if let Some(backend) = supported_backends()
        .iter()
        .copied()
        .find(|backend| backend.probe_raw_kernel(raw_kernel))
    {
        return Ok(backend);
    }
    bail!("unrecognized raw kernel image format")
}
