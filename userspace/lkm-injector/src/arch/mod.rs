//!
//! The architecture adaptation layer: backend registry, the narrow container and
//! injection contracts, and the cross-architecture kernel symbol merge.

use std::collections::BTreeMap;

use anyhow::{Result, bail};

use crate::bytes::read_u16;
use crate::kernel::btf::KernelBtf;
use crate::kernel::contract::{COMMON_SYMBOLS, KernelSymbolSpec};
use crate::kernel::layout::ImageLayout;
use crate::kernel::symbols::{GkiAbi, ImageSpanPolicy, RequiredSymbols, SymbolMap};
use crate::payload::bootstrap::BootstrapObject;
use crate::payload::bootstrap::{BootstrapLayoutSpec, BootstrapRelocator, LinkedBootstrap};
use crate::payload::capsule::Capsule;
use crate::payload::restore_record::{PatchedImage, RestoreCave, RestoreRecord, RestoreSite};
use crate::types::Arch;
#[cfg(feature = "arch-arm64")]
use crate::types::EM_AARCH64;
#[cfg(feature = "arch-x86_64")]
use crate::types::EM_X86_64;
pub(crate) use crate::types::{ArchDescriptor, ReportDetails};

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
#[allow(dead_code)]
pub struct PatchPlan {
    pub capsule_offset: usize,
    pub original_content: Vec<u8>,
    pub sites: Vec<RestoreSite>,
    pub caves: Vec<RestoreCave>,
    pub code_offset: usize,
    pub code_cave_size: usize,
    pub code_address: u64,
    pub async_synchronize_full_address: u64,
    pub strndup_user_address: u64,
    pub memblock_reserve_address: u64,
    /// The (link-time) address of load_module()'s strndup_user call
    /// instruction. The bootstrap temporarily redirects it at runtime and
    /// restores it afterwards; it is deliberately NOT a static restore site.
    pub strndup_site_address: u64,
    /// Original bytes of that call instruction (4 bytes for an arm64 bl, 5
    /// bytes for an x86-64 call rel32), embedded as the restore target constant.
    pub strndup_original_insn: Vec<u8>,
    /// Architecture-specific extra link definitions gathered while planning.
    pub extra_definitions: Vec<(&'static str, u64)>,
}

/// The architecture-specific bootstrap link definitions plus the pre-link
/// strndup adapter address, so the flow can re-check it against the linked
/// bootstrap without ever naming the assembly symbol itself.
pub struct ArchBootstrapBindings {
    pub definitions: BTreeMap<&'static str, u64>,
    pub strndup_adapter_address: u64,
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

    /// The bootstrap link definitions for the runtime self-restoring
    /// strndup_user hook, derived from the original call instruction and the
    /// adapter's link-time address.  Both instruction encodings are
    /// PC-relative, so the constants are KASLR-invariant.
    #[allow(dead_code)]
    fn strndup_patch_definitions(
        &self,
        original: &[u8],
        site_address: u64,
        adapter_address: u64,
    ) -> Result<Vec<(&'static str, u64)>>;

    /// Everything architecture-specific the bootstrap needs beyond the common
    /// `ksu_*` definitions: the plan's extra definitions plus the runtime
    /// self-restoring strndup_user hook constants.  This keeps the assembly
    /// symbol details (`ksu_strndup_user_adapter`, the patched instruction
    /// words) out of the shared flow.
    fn arch_bootstrap_definitions(
        &self,
        plan: &PatchPlan,
        bootstrap: &BootstrapObject<'_>,
        bootstrap_base: u64,
    ) -> Result<ArchBootstrapBindings>;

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

    /// The architecture-specific kernel symbols (only four per architecture).
    /// The shared [`COMMON_SYMBOLS`] are added by [`all_symbols`].
    fn extra_symbols(&self) -> &'static [KernelSymbolSpec];

    /// Optionally drop known-duplicate symbols the generic kallsyms map keeps
    /// (for example a static `load_module` from an unrelated translation
    /// unit) once the image is available.  Default: leave the map untouched.
    fn refine_symbols(&self, _content: &[u8], symbols: SymbolMap) -> Result<SymbolMap> {
        Ok(symbols)
    }

    /// How strictly `_end - _text` must match the container's image size when
    /// recovering kallsyms.  Defaults to the exact ARM64 `Image` contract;
    /// x86-64 overrides it because its ELF can carry trailing metadata.
    fn image_span_policy(&self) -> ImageSpanPolicy {
        ImageSpanPolicy::Exact
    }

    fn kernel_address_validator(&self) -> fn(u64) -> bool;

    fn unpack(&self, raw_kernel: &[u8]) -> Result<UnpackedContainer>;

    #[allow(dead_code)]
    fn verify_patched_site(&self, content: &[u8], site: &RestoreSite) -> Result<()>;

    fn undo_capsule_from_content(&self, content: &[u8], patched: &PatchedImage) -> Result<Vec<u8>>;
}

/// The full symbol list for one backend: the shared contract plus the four
/// architecture-specific symbols, used for both symbol resolution and BTF
/// arity validation.
pub fn all_symbols(backend: &dyn ArchBackend) -> Vec<KernelSymbolSpec> {
    let mut specs = COMMON_SYMBOLS.to_vec();
    specs.extend_from_slice(backend.extra_symbols());
    specs
}

/// The flattened `(symbol, arity)` list for BTF validation.
pub fn all_arities(backend: &dyn ArchBackend) -> Vec<(&'static str, u16)> {
    all_symbols(backend)
        .iter()
        .flat_map(|spec| spec.expected_arities.iter().copied())
        .collect()
}

#[cfg(feature = "arch-arm64")]
pub const ARM64_DESCRIPTOR: ArchDescriptor = ArchDescriptor {
    e_machine: EM_AARCH64,
    name: "AArch64",
    container_name: "Image",
    pointer_size: 8,
    bootstrap_object: crate::payload::bootstrap::BOOTSTRAP_ARM64_OBJECT,
};

#[cfg(feature = "arch-x86_64")]
pub const X86_64_DESCRIPTOR: ArchDescriptor = ArchDescriptor {
    e_machine: EM_X86_64,
    name: "x86-64",
    container_name: "bzImage",
    pointer_size: 8,
    bootstrap_object: crate::payload::bootstrap::BOOTSTRAP_X86_64_OBJECT,
};

pub static BACKENDS: &[&dyn ArchBackend] = &[
    #[cfg(feature = "arch-arm64")]
    &arm64::ARM64_BACKEND,
    #[cfg(feature = "arch-x86_64")]
    &x86_64::X86_64_BACKEND,
];

pub fn supported_backends() -> &'static [&'static dyn ArchBackend] {
    BACKENDS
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
/// [`Error::UnsupportedArchitecture`](crate::Error::UnsupportedArchitecture)
/// precisely instead of "unrecognized".
pub fn detect_arch(kernel: &[u8]) -> Option<Arch> {
    const ARM64_MAGIC_OFFSET: usize = 0x38;
    const ARM64_MAGIC: &[u8; 4] = b"ARM\x64";
    if kernel.len() >= ARM64_MAGIC_OFFSET + ARM64_MAGIC.len()
        && &kernel[ARM64_MAGIC_OFFSET..ARM64_MAGIC_OFFSET + ARM64_MAGIC.len()] == ARM64_MAGIC
    {
        return Some(Arch::Arm64);
    }
    if is_x86_bz_image_magic(kernel) {
        return Some(Arch::X86_64);
    }
    None
}

#[cfg(feature = "arch-arm64")]
pub(crate) mod arm64;
#[cfg(feature = "arch-x86_64")]
pub(crate) mod x86_64;
