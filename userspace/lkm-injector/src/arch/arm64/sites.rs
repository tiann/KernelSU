#![allow(clippy::similar_names)]

use std::collections::{BTreeSet, HashSet};

use anyhow::{Context, Result, bail, ensure};

use crate::bytes::{align_up, read_u32};
use crate::kernel::layout::BranchCodec;
use crate::kernel::scan::{
    CallMatch, CommonHookSites, find_common_hook_sites, patch_site_scan_range,
};
use crate::kernel::symbols::{
    MapSymbol, RequiredSymbols, SymbolMap, is_text_boundary_symbol, symbol_addresses,
};

use super::isa::{
    BlBranch, decode_bl_target, decode_orr_immediate, decode_sub_shifted_register,
    is_control_flow_boundary,
};
use super::layout::IdentityLayout;

#[cfg(test)]
use super::container::parse_arm64_image_size;
#[cfg(test)]
use super::isa::is_arm64_kernel_address;
#[cfg(test)]
use crate::arch::ARM64_DESCRIPTOR;
#[cfg(test)]
use crate::arch::arm64::ARM64_BACKEND;
#[cfg(test)]
use crate::kernel::symbols::{ImageSpanPolicy, RecoveredKernelMetadata, recover_kernel_metadata};

/// `int3`-style padding the compiler leaves between functions; the arm64 `.text`
/// tail is zero filled.
pub const TEXT_PADDING_BYTE: u8 = 0;

pub const TEXT_CAVE_ALIGNMENT: usize = 16;
pub const TEXT_CAVE_PREFERRED_ALIGNMENT: usize = 4096;
pub const INIT_CAVE_GUARD: usize = 64;

#[derive(Clone, Copy, Debug)]
pub struct PatchSites {
    pub async_call: CallMatch,
    pub strndup_call: CallMatch,
    pub memblock_reserve_call: CallMatch,
    pub page_offset: u64,
}

#[cfg(test)]
pub fn recover_arm64_kernel_metadata(image: &[u8]) -> Result<RecoveredKernelMetadata> {
    let image_size = parse_arm64_image_size(image)?;
    recover_kernel_metadata(
        &IdentityLayout::new(image.len().min(image_size)),
        image,
        image_size,
        ARM64_DESCRIPTOR.container_name,
        u64::from(ARM64_DESCRIPTOR.pointer_size),
        is_arm64_kernel_address,
        ImageSpanPolicy::Exact,
        &crate::arch::all_arities(&ARM64_BACKEND),
    )
}

/// How many instructions before the `bl` the x0/x1 construction may live.
///
/// Older kernels emit the two `sub` instructions tightly (`offset-8` /
/// `offset-4`), but Linux 6.18's 4-arg `__memblock_reserve` call site spreads
/// them out with argument setup (`movn w2, #0; mov w3, wzr`) in between, so the
/// scan has to look through a small straight-line window.
const MEMBLOCK_ARG_WINDOW_INSTRUCTIONS: usize = 8;

pub fn find_kernel_image_memblock_reserve_call(
    image: &[u8],
    symbols: &SymbolMap,
    image_base: u64,
    caller: &MapSymbol,
    accepted_targets: &HashSet<u64>,
    maximum_scan_size: usize,
) -> Result<CallMatch> {
    let (start, end) = patch_site_scan_range::<BlBranch>(
        &IdentityLayout::new(image.len()),
        image,
        symbols,
        image_base,
        caller,
        maximum_scan_size,
    )?;
    let mut direct_calls = Vec::new();
    let mut semantic_matches = Vec::new();
    for offset in (start..end.saturating_sub(3)).step_by(4) {
        let instruction = read_u32(image, offset)?;
        let address = image_base + offset as u64;
        let Some(target) = decode_bl_target(instruction, address) else {
            continue;
        };
        if !accepted_targets.contains(&target) {
            continue;
        }
        let call = CallMatch {
            offset,
            address,
            len: BlBranch::LENGTH,
            target,
        };
        direct_calls.push(call);

        // Look back over a short straight-line window for the
        // `sub x1, A, B` / `sub x0, B, C` pair that builds the call arguments,
        // ignoring intervening setup (`movn w2, #0; mov w3, wzr`, ...) and
        // stopping at any branch/call/return boundary.
        let mut size_sub: Option<(u32, u32)> = None; // (A, B) from sub x1, A, B
        let mut start_sub: Option<(u32, u32)> = None; // (B, C) from sub x0, B, C
        let mut cursor = offset;
        for _ in 0..MEMBLOCK_ARG_WINDOW_INSTRUCTIONS {
            let Some(previous) = cursor.checked_sub(4) else {
                break;
            };
            if previous < start {
                break;
            }
            let instruction = read_u32(image, previous)?;
            if is_control_flow_boundary(instruction) {
                break;
            }
            if let Some((destination, left, right)) = decode_sub_shifted_register(instruction) {
                if destination == 1 && size_sub.is_none() {
                    size_sub = Some((left, right));
                } else if destination == 0 && start_sub.is_none() {
                    start_sub = Some((left, right));
                }
            }
            cursor = previous;
        }
        if let (Some((_, kernel_start)), Some((start_left, _))) = (size_sub, start_sub)
            && kernel_start == start_left
            && kernel_start != 31
        {
            semantic_matches.push(call);
        }
    }

    let calls = direct_calls
        .iter()
        .map(|call| format!("0x{:x}", call.offset))
        .collect::<Vec<_>>()
        .join(", ");
    let matches = semantic_matches
        .iter()
        .map(|call| format!("0x{:x}", call.offset))
        .collect::<Vec<_>>()
        .join(", ");
    ensure!(
        semantic_matches.len() == 1,
        "cannot uniquely identify the kernel-image memblock_reserve() call from x0/x1 construction ({} matches){}{}",
        semantic_matches.len(),
        if calls.is_empty() {
            String::new()
        } else {
            format!("; direct calls: {calls}")
        },
        if matches.is_empty() {
            String::new()
        } else {
            format!("; semantic matches: {matches}")
        }
    );
    Ok(semantic_matches[0])
}

pub fn infer_page_offset(
    image: &[u8],
    symbols: &SymbolMap,
    image_base: u64,
    function: &MapSymbol,
    maximum_scan_size: usize,
) -> Result<u64> {
    let (start, end) = patch_site_scan_range::<BlBranch>(
        &IdentityLayout::new(image.len()),
        image,
        symbols,
        image_base,
        function,
        maximum_scan_size,
    )?;
    let mut candidates = BTreeSet::<u64>::new();
    for offset in (start..end.saturating_sub(3)).step_by(4) {
        let Some((immediate, source, destination)) = decode_orr_immediate(read_u32(image, offset)?)
        else {
            continue;
        };
        let magnitude = 0u64.wrapping_sub(immediate);
        if source == destination
            && immediate >> 63 == 1
            && magnitude.is_power_of_two()
            && (36..=52).contains(&magnitude.trailing_zeros())
            && image_base & immediate == immediate
        {
            candidates.insert(immediate);
        }
    }
    ensure!(
        candidates.len() == 1,
        "cannot uniquely recover PAGE_OFFSET from {} ({} candidates){}",
        function.name,
        candidates.len(),
        if candidates.is_empty() {
            String::new()
        } else {
            format!(
                ": {}",
                candidates
                    .iter()
                    .map(|value| format!("0x{value:x}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        }
    );
    Ok(*candidates.iter().next().expect("one PAGE_OFFSET"))
}

pub fn analyze_patch_sites(
    image: &[u8],
    symbols: &SymbolMap,
    required: &RequiredSymbols,
) -> Result<PatchSites> {
    let image_base = required.image_base();
    let layout = IdentityLayout::new(image.len());
    let CommonHookSites {
        async_call,
        strndup_call,
    } = find_common_hook_sites::<BlBranch>(&layout, image, symbols, required)?;
    let mut memblock_targets =
        symbol_addresses(symbols, &["memblock_reserve", "__memblock_reserve"]);
    memblock_targets.insert(required.get("memblock_reserve").address);

    let memblock_reserve_call = find_kernel_image_memblock_reserve_call(
        image,
        symbols,
        image_base,
        required.get("arm64_memblock_init"),
        &memblock_targets,
        0x8000,
    )?;
    let page_offset = infer_page_offset(
        image,
        symbols,
        image_base,
        required.get("arm64_memblock_init"),
        0x8000,
    )?;
    ensure!(
        page_offset >= 1 << 63 && page_offset.is_multiple_of(4096),
        "recovered page_offset is not a page-aligned high-half u64"
    );

    Ok(PatchSites {
        async_call,
        strndup_call,
        memblock_reserve_call,
        page_offset,
    })
}

#[allow(clippy::too_many_arguments)]
fn find_tail_cave_in_range(
    image: &[u8],
    image_size: usize,
    symbols: &SymbolMap,
    image_base: u64,
    range_start: &MapSymbol,
    range_end: &MapSymbol,
    required_size: usize,
    padding_byte: u8,
    guard: usize,
    range_label: &str,
    mut validate_candidate: impl FnMut(usize, usize) -> Result<()>,
) -> Result<(usize, usize)> {
    let start = range_start
        .address
        .checked_sub(image_base)
        .and_then(|value| usize::try_from(value).ok())
        .with_context(|| format!("{} is below the Image base", range_start.name))?;
    let end = range_end
        .address
        .checked_sub(image_base)
        .and_then(|value| usize::try_from(value).ok())
        .with_context(|| format!("{} is below the Image base", range_end.name))?;
    ensure!(
        end > start && end <= image_size && end <= image.len() && required_size > 0,
        "cannot establish a file-backed {range_label} range"
    );

    let mut zero_start = end;
    while zero_start > start && image[zero_start - 1] == padding_byte {
        zero_start -= 1;
    }
    let guarded_start = zero_start.saturating_add(guard);
    let aligned_start = align_up(guarded_start, TEXT_CAVE_ALIGNMENT);
    let preferred_start = align_up(guarded_start, TEXT_CAVE_PREFERRED_ALIGNMENT);
    let mut starts = Vec::with_capacity(2);
    if preferred_start < end {
        starts.push(preferred_start);
    }
    if !starts.contains(&aligned_start) {
        starts.push(aligned_start);
    }

    let mut rejected_symbols = Vec::new();
    let mut rejected_reason: Option<String> = None;
    for candidate_start in starts {
        if candidate_start.saturating_add(required_size) > end {
            continue;
        }
        let occupants = symbols
            .entries
            .iter()
            .filter(|entry| {
                entry
                    .address
                    .checked_sub(image_base)
                    .and_then(|value| usize::try_from(value).ok())
                    .is_some_and(|offset| {
                        candidate_start <= offset
                            && offset < end
                            && !is_text_boundary_symbol(&entry.name)
                    })
            })
            .take(8)
            .collect::<Vec<_>>();
        if !occupants.is_empty() {
            rejected_symbols.extend(occupants.into_iter().map(|entry| entry.name.clone()));
            continue;
        }
        if image[candidate_start..end]
            .iter()
            .any(|byte| *byte != padding_byte)
        {
            continue;
        }
        if let Err(err) = validate_candidate(candidate_start, end) {
            rejected_reason = Some(format!("{err:#}"));
            continue;
        }
        return Ok((candidate_start, end - candidate_start));
    }

    rejected_symbols.sort();
    rejected_symbols.dedup();
    bail!(
        "cannot find 0x{required_size:x} bytes of proven 0x{padding_byte:02x} padding before {}{}{}",
        range_end.name,
        if rejected_symbols.is_empty() {
            String::new()
        } else {
            format!("; symbols in padding: {}", rejected_symbols.join(", "))
        },
        rejected_reason.map_or_else(String::new, |reason| format!("; {reason}"))
    )
}

#[allow(clippy::too_many_arguments)]
pub fn find_text_tail_cave(
    image: &[u8],
    image_size: usize,
    symbols: &SymbolMap,
    image_base: u64,
    text_start: &MapSymbol,
    text_end: &MapSymbol,
    required_size: usize,
    padding_byte: u8,
) -> Result<(usize, usize)> {
    find_tail_cave_in_range(
        image,
        image_size,
        symbols,
        image_base,
        text_start,
        text_end,
        required_size,
        padding_byte,
        0,
        "permanent-text",
        |_, _| Ok(()),
    )
}

/// Locate an executable padding cave at the tail of `.init.text`
/// (`[_sinittext, __inittext_end)`) so `free_initmem()` reclaims the bootstrap
/// after `kernel_init()` finishes, leaving zero resident `.text` footprint.
///
/// Strictly bounded by `__inittext_end` so it never crosses into NX
/// `__initdata_begin..__init_end`, and verifies ARM64 `±128 MiB` `BL` range
/// from every patched call site.
pub fn find_init_tail_cave(
    image: &[u8],
    image_size: usize,
    symbols: &SymbolMap,
    image_base: u64,
    sites: &PatchSites,
    required_size: usize,
    padding_byte: u8,
) -> Result<(usize, usize)> {
    let init_start = symbols
        .resolve("_sinittext")
        .or_else(|_| symbols.resolve("__init_begin"))
        .context("neither _sinittext nor __init_begin found")?;
    let init_end = symbols
        .resolve("__inittext_end")
        .context("__inittext_end not found")?;

    find_tail_cave_in_range(
        image,
        image_size,
        symbols,
        image_base,
        &init_start,
        &init_end,
        required_size,
        padding_byte,
        INIT_CAVE_GUARD,
        "init-text",
        |candidate_start, end| {
            let cave_address = image_base
                .checked_add(candidate_start as u64)
                .context("init cave address overflow")?;
            let cave_end_offset = (end & !3).max(candidate_start);
            let cave_end_address = image_base
                .checked_add(cave_end_offset as u64)
                .context("init cave end address overflow")?;
            BlBranch::encode(sites.async_call.address, cave_address)
                .context("kernel_init async call is outside init cave BL range")?;
            for (label, source) in [
                ("memblock_reserve", sites.memblock_reserve_call.address),
                ("strndup_user", sites.strndup_call.address),
            ] {
                BlBranch::encode(source, cave_address)
                    .with_context(|| format!("{label} call is outside init cave start BL range"))?;
                BlBranch::encode(source, cave_end_address)
                    .with_context(|| format!("{label} call is outside init cave end BL range"))?;
            }
            Ok(())
        },
    )
}
