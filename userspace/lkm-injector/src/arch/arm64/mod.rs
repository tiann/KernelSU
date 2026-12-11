//!
//! AArch64 (`Image`) LKM injection: kallsyms/BTF recovery, patch site
//! discovery, text tail cave selection and capsule placement.

#![allow(clippy::similar_names)]

pub(crate) mod backend;
pub(crate) mod container;
pub(crate) mod isa;
pub(crate) mod layout;
pub(crate) mod sites;
#[cfg(test)]
pub(crate) mod tests;

pub(crate) use backend::ARM64_BACKEND;

use crate::kernel::contract::KernelSymbolSpec;

/// The four arm64-specific kernel symbols. The shared 14 live in
/// [`crate::kernel::contract::COMMON_SYMBOLS`]; [`crate::arch::all_symbols`]
/// merges both.
pub const EXTRA_SYMBOLS: &[KernelSymbolSpec] = &[
    KernelSymbolSpec {
        canonical: "arm64_memblock_init",
        aliases: &[],
        required: true,
        allow_end: false,
        hint: None,
        expected_arities: &[],
    },
    KernelSymbolSpec {
        canonical: "memstart_addr",
        aliases: &[],
        required: true,
        allow_end: false,
        hint: None,
        expected_arities: &[],
    },
    KernelSymbolSpec {
        canonical: "kimage_voffset",
        aliases: &[],
        required: true,
        allow_end: false,
        hint: None,
        expected_arities: &[],
    },
    KernelSymbolSpec {
        canonical: "aarch64_insn_patch_text_nosync",
        aliases: &[],
        required: true,
        allow_end: false,
        hint: None,
        expected_arities: &[("aarch64_insn_patch_text_nosync", 2)],
    },
];
