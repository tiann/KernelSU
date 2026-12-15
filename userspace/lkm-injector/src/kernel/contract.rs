//!
//! The 100% cross-architecture Linux kernel contract.
//!
//! Everything here holds for *every* supported kernel and architecture: the
//! shared bootstrap symbols and their BTF arities, the rename alias chains, the
//! hook target sets, the kallsyms layout candidates and the linux_banner
//! version parsing.  Architecture-restricted facts live in each backend's
//! `EXTRA_SYMBOLS` so this file never needs a feature gate.
//!
//! Capability detection (BTF first, then aliases, then layout probing) is the
//! rule; there are deliberately no version-number `if`/`else` branches here.

// ---------------------------------------------------------------------------
// Kernel symbol specifications
// ---------------------------------------------------------------------------

/// One kernel symbol the injected bootstrap needs, together with how to find
/// it and which BTF arities it is allowed to have.
///
/// `canonical` is both the map key (`RequiredSymbols::get`) and the primary
/// symbol name.  `aliases` covers renames a kernel may have picked up
/// (`memblock_reserve` became `__memblock_reserve` in 6.18, `vmalloc` became
/// `vmalloc_noprof` in 6.10).  `required` false keeps a symbol optional: a
/// missing optional symbol never fails the injection.  `expected_arities`
/// lists the `(symbol, parameter_count)` pairs the BTF validator checks, so a
/// renamed helper can carry a different arity from its canonical name.
#[derive(Clone, Copy, Debug)]
pub struct KernelSymbolSpec {
    pub canonical: &'static str,
    pub aliases: &'static [&'static str],
    pub required: bool,
    pub allow_end: bool,
    pub hint: Option<&'static str>,
    pub expected_arities: &'static [(&'static str, u16)],
}

impl KernelSymbolSpec {
    /// The canonical name followed by every alias, in resolution order.
    pub fn names(&self) -> impl Iterator<Item = &'static str> + '_ {
        std::iter::once(self.canonical).chain(self.aliases.iter().copied())
    }
}

const fn req(
    canonical: &'static str,
    expected_arities: &'static [(&'static str, u16)],
) -> KernelSymbolSpec {
    KernelSymbolSpec {
        canonical,
        aliases: &[],
        required: true,
        allow_end: false,
        hint: None,
        expected_arities,
    }
}

/// The 14 symbols every supported kernel provides (modulo renames), plus their
/// BTF arities.  This is the single source of truth shared by both
/// architectures; backends only add their four architecture-specific symbols.
pub const COMMON_SYMBOLS: &[KernelSymbolSpec] = &[
    req("_text", &[]),
    KernelSymbolSpec {
        canonical: "_end",
        aliases: &[],
        required: true,
        allow_end: true,
        hint: None,
        expected_arities: &[],
    },
    req("_stext", &[]),
    req("_etext", &[]),
    req("linux_banner", &[]),
    req("kernel_init", &[]),
    req("async_synchronize_full", &[]),
    req("load_module", &[("load_module", 3)]),
    req("strndup_user", &[("strndup_user", 2)]),
    KernelSymbolSpec {
        canonical: "memblock_reserve",
        aliases: MEMBLOCK_RESERVE_ALIASES,
        required: true,
        allow_end: false,
        hint: None,
        expected_arities: &[("memblock_reserve", 2), ("__memblock_reserve", 4)],
    },
    KernelSymbolSpec {
        canonical: "vmalloc",
        aliases: VMALLOC_ALIASES,
        required: true,
        allow_end: false,
        hint: None,
        expected_arities: &[("vmalloc", 1), ("vmalloc_noprof", 1)],
    },
    req("memcpy", &[("memcpy", 3)]),
    req("kstrdup", &[("kstrdup", 2)]),
    KernelSymbolSpec {
        canonical: "_printk",
        aliases: PRINTK_ALIASES,
        required: false,
        allow_end: false,
        hint: None,
        expected_arities: &[],
    },
];

// ---------------------------------------------------------------------------
// Symbol rename aliases
// ---------------------------------------------------------------------------

/// The exported kernel-image reservation helper. Linux 6.18 split the inline
/// unsuffixed name off and kept the out-of-line helper as __memblock_reserve.
/// Entry 0 is the primary name, entry 1 the rename fallback.
pub const MEMBLOCK_RESERVE_ALIASES: &[&str] = &["memblock_reserve", "__memblock_reserve"];

/// The module memory allocator. Linux 6.10 renamed vmalloc to vmalloc_noprof;
/// the unsuffixed name may then only be an inline wrapper.
pub const VMALLOC_ALIASES: &[&str] = &["vmalloc", "vmalloc_noprof"];

/// The boot logger. Since 5.15 the real symbol is _printk; older kernels keep a
/// real printk. The symbol is optional: a missing logger only costs the boot
/// messages, never the injection.
pub const PRINTK_ALIASES: &[&str] = &["_printk", "printk"];

/// Names of `strndup_user`.  The bootstrap redirects load_module()'s call to
/// this function and restores it afterwards.
#[allow(dead_code)]
pub const STRNDUP_USER_ALIASES: &[&str] = &["strndup_user"];

/// Names of the async-synchronisation function the kernel_init hook targets.
/// Every GKI series names one of these; keeping the full set here removes the
/// arm64/x86 drift that used to miss `async_synchronize_full_domain` on arm64.
#[allow(dead_code)]
pub const ASYNC_HOOK_TARGETS: &[&str] = &[
    "async_synchronize_full",
    "async_synchronize_cookie_domain",
    "async_synchronize_full_domain",
];

// ---------------------------------------------------------------------------
// Kallsyms address-table layouts
// ---------------------------------------------------------------------------

/// The two kallsyms address-table layouts, as (label, offsets_offset,
/// relative_base_offset) ordered oldest-first.
///
/// Pre-6.4 stores the relative base and offsets *before* the names; 6.4+ moved
/// the address table to the end of the kallsyms block. Both are tried for every
/// name table, and the caller accepts the unique layout that decodes cleanly.
pub fn kallsyms_layout_candidates(
    pre_offsets_offset: usize,
    pre_relative_base_offset: usize,
    new_offsets_offset: usize,
    new_relative_base_offset: usize,
) -> [(&'static str, usize, usize); 2] {
    [
        ("pre-6.4", pre_offsets_offset, pre_relative_base_offset),
        ("6.4+", new_offsets_offset, new_relative_base_offset),
    ]
}

// ---------------------------------------------------------------------------
// GKI load_info ABI
// ---------------------------------------------------------------------------

/// The baseline GKI `struct load_info` ABI recovered from BTF (or the fallback).
#[derive(Clone, Copy, Debug)]
pub struct GkiAbi {
    pub load_info_structure_size: Option<u64>,
    pub load_info_storage_size: u64,
    pub load_info_hdr_offset: u64,
    pub load_info_len_offset: u64,
    pub gfp_kernel: u64,
}

/// Minimum storage a `struct load_info` occupies on the stack.
pub const MINIMUM_LOAD_INFO_STORAGE_SIZE: u64 = 256;
/// Upper bound of a sane `struct load_info` storage size.
pub const MAXIMUM_LOAD_INFO_STORAGE_SIZE: u64 = 4096;

/// Baseline load_info ABI before the kernel BTF overlays the real struct
/// layout. These are the pre-BTF defaults every supported GKI series ships with.
pub const GKI_ABI_FALLBACK: GkiAbi = GkiAbi {
    load_info_structure_size: None,
    load_info_storage_size: MINIMUM_LOAD_INFO_STORAGE_SIZE,
    load_info_hdr_offset: 16,
    load_info_len_offset: 24,
    gfp_kernel: 0xcc0,
};

/// Oldest GKI series (major.minor) still supported when the kernel carries no
/// usable vmlinux BTF.
pub const MIN_GKI_SERIES_WITHOUT_BTF: (u32, u32) = (5, 10);

/// Whether a kernel of major.minor may be injected when it has no BTF.
pub fn gki_series_supported_without_btf(major: u32, minor: u32) -> bool {
    (major, minor) >= MIN_GKI_SERIES_WITHOUT_BTF
}

// ---------------------------------------------------------------------------
// linux_banner version parsing
// ---------------------------------------------------------------------------

/// The fixed prefix every linux_banner (and several decoy printk format strings)
/// starts with before the UTS release token.
pub const BANNER_PREFIX: &str = "Linux version ";

/// Whether line begins with a kernel release token shaped like
/// <ascii digits>.<ascii digits> (e.g. 5.10.276-android12-9).
pub fn release_token_is_version(line: &str) -> bool {
    let release = line.split(' ').next().unwrap_or(line);
    let Some((major, rest)) = release.split_once('.') else {
        return false;
    };
    !major.is_empty()
        && major.bytes().all(|byte| byte.is_ascii_digit())
        && rest
            .bytes()
            .next()
            .is_some_and(|byte| byte.is_ascii_digit())
}

/// Extract the release token from a full linux_banner line that starts with
/// BANNER_PREFIX.
pub fn release_from_banner_line(line: &str) -> Option<&str> {
    let suffix = line.strip_prefix(BANNER_PREFIX)?;
    let release = suffix.split(' ').next().unwrap_or(suffix);
    (!release.is_empty()).then_some(release)
}
