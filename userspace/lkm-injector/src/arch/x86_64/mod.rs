//!
//! x86-64 (`bzImage`) LKM injection for `ksud boot-patch-v2`.

#![allow(clippy::too_many_arguments)]

pub(crate) mod backend;
pub(crate) mod boot_patched;
pub(crate) mod container;
pub(crate) mod isa;
pub(crate) mod layout;
pub(crate) mod sites;
#[cfg(test)]
pub(crate) mod tests;

pub(crate) use backend::X86_64_BACKEND;

use crate::kernel::contract::KernelSymbolSpec;

/// The four x86-64-specific kernel symbols. The shared 14 live in
/// [`crate::kernel::contract::COMMON_SYMBOLS`]; [`crate::arch::all_symbols`]
/// merges both.
pub const EXTRA_SYMBOLS: &[KernelSymbolSpec] = &[
    KernelSymbolSpec {
        canonical: "__end_of_kernel_reserve",
        aliases: &[],
        required: true,
        allow_end: true,
        hint: None,
        expected_arities: &[],
    },
    KernelSymbolSpec {
        canonical: "text_poke_early",
        aliases: &[],
        required: true,
        allow_end: false,
        hint: None,
        expected_arities: &[("text_poke_early", 3)],
    },
    KernelSymbolSpec {
        canonical: "page_offset_base",
        aliases: &[],
        required: true,
        allow_end: false,
        hint: Some("the kernel has no page_offset_base (CONFIG_RANDOMIZE_MEMORY is required)"),
        expected_arities: &[],
    },
    KernelSymbolSpec {
        canonical: "phys_base",
        aliases: &[],
        required: true,
        allow_end: false,
        hint: None,
        expected_arities: &[],
    },
];
