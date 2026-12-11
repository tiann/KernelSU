//!
//! Architecture-shared direct-branch scanning: locating the unique call site a
//! bootstrap stub replaces, and the common hook sites every backend patches.

#![allow(clippy::too_many_arguments)]

use std::collections::HashSet;

use anyhow::{Result, ensure};

use crate::bytes::get_slice_mut;
use crate::kernel::contract::{ASYNC_HOOK_TARGETS, STRNDUP_USER_ALIASES};
use crate::kernel::layout::{BranchCodec, ImageLayout};
use crate::kernel::symbols::{MapSymbol, RequiredSymbols, SymbolMap, symbol_addresses};

/// A matched direct call instruction (fixed or variable length).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub struct CallMatch {
    pub offset: usize,
    pub address: u64,
    pub len: usize,
    pub target: u64,
}

/// A scanner that locates direct call sequences (such as ARM64 `BL`, x86-64
/// `call rel32`, or RISC-V `jal` / `jalr`).
#[allow(dead_code)]
pub trait CallSiteScanner {
    /// Minimum instruction sequence length in bytes.
    const MIN_LEN: usize;
    /// Offset step between candidate instruction starts.
    const ALIGNMENT: usize;
    /// Instruction name used in diagnostics.
    const NAME: &'static str;

    /// Decode a call starting at `offset` within `[..end)` at virtual `address`.
    fn scan_at(content: &[u8], offset: usize, end: usize, address: u64) -> Option<CallMatch>;
}

impl<B: BranchCodec> CallSiteScanner for B {
    const MIN_LEN: usize = B::LENGTH;
    const ALIGNMENT: usize = B::ALIGNMENT;
    const NAME: &'static str = B::NAME;

    fn scan_at(content: &[u8], offset: usize, end: usize, address: u64) -> Option<CallMatch> {
        if offset.checked_add(B::LENGTH)? > end {
            return None;
        }
        let target = B::decode(content, offset, address)?;
        Some(CallMatch {
            offset,
            address,
            len: B::LENGTH,
            target,
        })
    }
}

/// Offsets that may contain a direct call inside `function`.
///
/// The range stops at the next symbol, so a call in a neighbouring function is
/// never attributed to this one.
#[allow(dead_code)]
pub fn patch_site_scan_range<S: CallSiteScanner>(
    layout: &dyn ImageLayout,
    content: &[u8],
    symbols: &SymbolMap,
    image_base: u64,
    function: &MapSymbol,
    maximum_scan_size: usize,
) -> Result<(usize, usize)> {
    use anyhow::Context;
    let start = layout.offset_of(function.address, image_base, S::MIN_LEN, &function.name)?;
    let end_address = function
        .address
        .checked_add(u64::try_from(maximum_scan_size)?)
        .context("function scan range overflow")?;
    let end_address = symbols
        .next_address(function.address)
        .map_or(end_address, |next| end_address.min(next));
    let end = layout.offset_or_end(end_address, image_base, content.len());
    ensure!(
        end > start,
        "cannot establish a scan range for {}",
        function.name
    );
    Ok((start, end))
}

/// The one direct call in `function` that targets one of `accepted_targets`.
#[allow(dead_code)]
pub fn find_unique_direct_call<S: CallSiteScanner>(
    layout: &dyn ImageLayout,
    content: &[u8],
    symbols: &SymbolMap,
    image_base: u64,
    function: &MapSymbol,
    accepted_targets: &HashSet<u64>,
    label: &str,
    maximum_scan_size: usize,
) -> Result<CallMatch> {
    let (start, end) = patch_site_scan_range::<S>(
        layout,
        content,
        symbols,
        image_base,
        function,
        maximum_scan_size,
    )?;
    let mut matches = Vec::new();
    let mut offset = start;
    while offset + S::MIN_LEN <= end {
        let address = layout.address_of(offset, image_base);
        if let Some(address) = address
            && let Some(matched) = S::scan_at(content, offset, end, address)
            && accepted_targets.contains(&matched.target)
        {
            matches.push(matched);
        }
        offset += S::ALIGNMENT;
    }
    ensure!(
        matches.len() == 1,
        "{label}: expected exactly one direct {} in {}, found {}{}",
        S::NAME,
        function.name,
        matches.len(),
        if matches.is_empty() {
            String::new()
        } else {
            format!(
                " at {}",
                matches
                    .iter()
                    .map(|call| format!("0x{:x}", call.offset))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        }
    );
    Ok(matches[0])
}

/// Ensure none of the half-open byte ranges overlap.
#[allow(dead_code)]
pub fn check_non_overlapping(ranges: &[(usize, usize, &str)]) -> Result<()> {
    for (index, &(start, end, label)) in ranges.iter().enumerate() {
        for &(other_start, other_end, other_label) in &ranges[index + 1..] {
            ensure!(
                start.max(other_start) >= end.min(other_end),
                "{label} overlaps {other_label}"
            );
        }
    }
    Ok(())
}

/// A base address that cannot underflow, for callers that only want to know
/// whether the bytes at an offset decode as a branch.
#[allow(dead_code)]
pub const BRANCH_PROBE_ADDRESS: u64 = 0xffff_ffff_0000_0000;

/// Whether `content[offset..]` starts with a branch of this architecture.
#[allow(dead_code)]
pub fn is_branch<B: BranchCodec>(content: &[u8], offset: usize) -> bool {
    B::decode(content, offset, BRANCH_PROBE_ADDRESS).is_some()
}

/// Write the branch from `source_address` to `target_address` at `offset`.
#[allow(dead_code)]
pub fn write_branch<B: BranchCodec>(
    content: &mut [u8],
    offset: usize,
    source_address: u64,
    target_address: u64,
) -> Result<()> {
    let encoded = B::encode(source_address, target_address)?;
    get_slice_mut(content, offset, B::LENGTH)?.copy_from_slice(&encoded);
    Ok(())
}

/// The async hook call and the strndup_user call shared by every backend.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug)]
pub struct CommonHookSites {
    /// `kernel_init()` call to `async_synchronize_full()`.
    pub async_call: CallMatch,
    /// `load_module()` call to `strndup_user()`.
    pub strndup_call: CallMatch,
}

/// Locate the two hook sites that are common to every architecture:
/// `kernel_init -> ASYNC_HOOK_TARGETS` and `load_module -> strndup_user`.
///
/// C supplies the branch encoding (`BlBranch` on arm64, `CallRel32` on x86-64)
/// so the scan decodes the right instruction on both architectures.
#[allow(dead_code)]
pub fn find_common_hook_sites<C: BranchCodec>(
    layout: &dyn ImageLayout,
    content: &[u8],
    symbols: &SymbolMap,
    required: &RequiredSymbols,
) -> Result<CommonHookSites> {
    let image_base = required.image_base();
    let mut async_targets = symbol_addresses(symbols, ASYNC_HOOK_TARGETS);
    async_targets.insert(required.get("async_synchronize_full").address);
    let mut strndup_targets = symbol_addresses(symbols, STRNDUP_USER_ALIASES);
    strndup_targets.insert(required.get("strndup_user").address);

    let async_call = find_unique_direct_call::<C>(
        layout,
        content,
        symbols,
        image_base,
        required.get("kernel_init"),
        &async_targets,
        "kernel_init async call",
        0x4000,
    )?;
    let strndup_call = find_unique_direct_call::<C>(
        layout,
        content,
        symbols,
        image_base,
        required.get("load_module"),
        &strndup_targets,
        "load_module strndup_user call",
        0x10000,
    )?;
    Ok(CommonHookSites {
        async_call,
        strndup_call,
    })
}

/// Drop the non-loader `load_module` variants, keeping the unique one whose body
/// contains the direct `strndup_user` call the injector patches.
///
/// Linux 6.18 links a second, unrelated static `load_module` in a different
/// translation unit; both appear in kallsyms. C supplies the branch encoding
/// (`BlBranch` on arm64, `CallRel32` on x86-64) so the scan decodes the right
/// instruction.
#[allow(dead_code)]
pub fn refine_load_module_variants<C: BranchCodec>(
    layout: &dyn ImageLayout,
    content: &[u8],
    symbols: SymbolMap,
) -> anyhow::Result<SymbolMap> {
    let variants = symbols.variants("load_module");
    if variants.len() <= 1 {
        return Ok(symbols);
    }
    let Ok(strndup_user) = symbols.resolve("strndup_user") else {
        return Ok(symbols);
    };
    let Ok(image_base) = symbols.resolve("_text") else {
        return Ok(symbols);
    };
    let mut keep = Vec::new();
    for variant in &variants {
        let Some(start) = layout.content_offset_of(variant.address, image_base.address) else {
            continue;
        };
        let end = symbols
            .next_address(variant.address)
            .and_then(|next| layout.content_offset_of(next, image_base.address))
            .unwrap_or(content.len())
            .min(content.len());
        if end <= start {
            continue;
        }
        let mut calls_strndup = false;
        let mut offset = start;
        while offset + C::LENGTH <= end {
            if let Some(instruction_address) = layout.address_of(offset, image_base.address)
                && C::decode(content, offset, instruction_address) == Some(strndup_user.address)
            {
                calls_strndup = true;
                break;
            }
            offset += C::ALIGNMENT;
        }
        if calls_strndup {
            keep.push(variant.address);
        }
    }
    if keep.len() != 1 {
        return Ok(symbols);
    }
    let entries = symbols
        .entries
        .into_iter()
        .filter(|entry| entry.name != "load_module" || keep.contains(&entry.address))
        .collect::<Vec<_>>();
    SymbolMap::new(entries)
}
