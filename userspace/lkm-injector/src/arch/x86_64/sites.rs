#![allow(clippy::too_many_arguments)]

use anyhow::{Context, Result, bail, ensure};

use crate::arch::x86_64::layout::{KernelImageLayout, X86_PAGE_SIZE};
use crate::bytes::{align_up, align_up_u64, read_i32};
use crate::kernel::layout::{BranchCodec, ImageLayout};
use crate::kernel::scan::{
    CallMatch, CommonHookSites, find_common_hook_sites, patch_site_scan_range,
};
#[cfg(test)]
use crate::kernel::symbols::MapSymbol;
use crate::kernel::symbols::{RequiredSymbols, SymbolMap, symbol_addresses};
use crate::payload::capsule::CAPSULE_ALIGNMENT;

use super::boot_patched::{BootPatchedRanges, is_runtime_patched_symbol};
use super::container::TEXT_PADDING_BYTE;
use super::isa::{CallRel32, decode_call_rel32};

#[derive(Clone, Copy, Debug)]
#[allow(clippy::struct_field_names)]
pub struct X86PatchSites {
    /// `kernel_init()` call to `async_synchronize_full()`.
    pub(crate) bootstrap_call: CallMatch,
    /// `load_module()` call to `strndup_user()`.
    pub(crate) strndup_call: CallMatch,
    /// `early_reserve_memory()` (or `setup_arch()`) call to `memblock_reserve()`.
    pub(crate) memblock_reserve_call: CallMatch,
}

/// Locate the `call memblock_reserve` that reserves `[_text, __end_of_kernel_reserve)`
/// inside `early_reserve_memory()` (falling back to `setup_arch()` if LTO inlined
/// `early_reserve_memory`), redirecting it as a `DirectCall` to
/// `ksu_memblock_reserve_wrapper`.
pub fn find_memblock_reserve_call(
    layout: &KernelImageLayout,
    content: &[u8],
    symbols: &SymbolMap,
    required: &RequiredSymbols,
) -> Result<CallMatch> {
    let image_base = required.image_base();
    let (function, is_early_reserve_memory, maximum_scan_size) =
        if let Ok(sym) = symbols.resolve("early_reserve_memory") {
            (sym, true, 0x4000usize)
        } else {
            (
                symbols
                    .resolve("setup_arch")
                    .context("cannot find early_reserve_memory or setup_arch")?,
                false,
                0x10000usize,
            )
        };
    let (start, end) = patch_site_scan_range::<CallRel32>(
        layout,
        content,
        symbols,
        image_base,
        &function,
        maximum_scan_size,
    )?;

    let mut targets = symbol_addresses(symbols, &["memblock_reserve", "__memblock_reserve"]);
    targets.insert(required.get("memblock_reserve").address);

    let mut calls = Vec::new();
    for offset in start..=end.saturating_sub(CallRel32::LENGTH) {
        let Some(address) = layout.address_of(offset, image_base) else {
            continue;
        };
        if let Some(target) = decode_call_rel32(content, offset, address)
            && targets.contains(&target)
        {
            calls.push(CallMatch {
                offset,
                address,
                len: CallRel32::LENGTH,
                target,
            });
        }
    }
    ensure!(
        !calls.is_empty(),
        "cannot find any memblock_reserve() call inside {}",
        function.name
    );
    if calls.len() == 1 {
        return Ok(calls[0]);
    }

    let reserve_end_va = required.get("__end_of_kernel_reserve").address;
    let has_sym_ref = |window_start: usize, window_end: usize, target_va: u64| -> bool {
        let low = (target_va as u32).to_le_bytes();
        (window_start..=window_end.saturating_sub(4)).any(|pos| {
            if &content[pos..pos + 4] == low.as_slice() {
                return true;
            }
            let Some(next_va) = layout.address_of(pos + 4, image_base) else {
                return false;
            };
            let Ok(disp) = read_i32(content, pos) else {
                return false;
            };
            next_va.checked_add_signed(i64::from(disp)) == Some(target_va)
        })
    };
    let mut both_matches = Vec::new();
    let mut end_matches = Vec::new();
    for (index, &call) in calls.iter().enumerate() {
        let prev_end = if index == 0 {
            start
        } else {
            calls[index - 1].offset + calls[index - 1].len
        };
        let window_start = prev_end.max(call.offset.saturating_sub(64));
        let has_end = has_sym_ref(window_start, call.offset, reserve_end_va);
        let has_text = has_sym_ref(window_start, call.offset, image_base);
        if has_end && has_text {
            both_matches.push(call);
        } else if has_end {
            end_matches.push(call);
        }
    }
    if both_matches.len() == 1 {
        return Ok(both_matches[0]);
    }
    if both_matches.is_empty() && end_matches.len() == 1 {
        return Ok(end_matches[0]);
    }
    if is_early_reserve_memory {
        return Ok(calls[0]);
    }

    bail!(
        "cannot uniquely identify kernel-image memblock_reserve() call in {} ({} calls)",
        function.name,
        calls.len()
    )
}

pub fn analyze_patch_sites(
    layout: &KernelImageLayout,
    content: &[u8],
    symbols: &SymbolMap,
    required: &RequiredSymbols,
) -> Result<X86PatchSites> {
    let CommonHookSites {
        async_call: bootstrap_call,
        strndup_call,
    } = find_common_hook_sites::<CallRel32>(layout, content, symbols, required)?;
    let memblock_reserve_call = find_memblock_reserve_call(layout, content, symbols, required)?;

    Ok(X86PatchSites {
        bootstrap_call,
        strndup_call,
        memblock_reserve_call,
    })
}

/// The capsule goes strictly after `_end`, file-backed content, and before
/// the kernel relocation table, aligned to `CAPSULE_ALIGNMENT` (4096 bytes).
pub fn capsule_offset(
    layout: &KernelImageLayout,
    required: &RequiredSymbols,
    relocation_start: usize,
) -> Result<usize> {
    let image_base = required.image_base();
    let image_end = usize::try_from(
        required
            .image_end()
            .checked_sub(image_base)
            .context("_end is below _text")?,
    )
    .context("kernel image size does not fit this host")?;
    // The ELF's PT_LOAD.p_memsz (kernel_total_size) may round up over trailing
    // metadata that lives after _end (e.g. .eh_frame), so _end only has to fit
    // inside the declared size, not equal it.
    ensure!(
        image_end <= usize::try_from(layout.kernel_total_size)?,
        "kernel image size does not match the ELF layout"
    );
    Ok(align_up(
        relocation_start.max(layout.content_end()).max(image_end),
        CAPSULE_ALIGNMENT,
    ))
}

/// Extra bytes the kernel image reservation has to cover so that the capsule
/// survives until the bootstrap runs.
pub fn reservation_extension(required: &RequiredSymbols, capsule_end: usize) -> Result<usize> {
    let reserve_end = usize::try_from(
        required
            .get("__end_of_kernel_reserve")
            .address
            .checked_sub(required.image_base())
            .context("__end_of_kernel_reserve is below _text")?,
    )
    .context("kernel reservation size does not fit this host")?;
    let extension = capsule_end
        .checked_sub(reserve_end)
        .context("capsule is below the reserved kernel region")?;
    ensure!(
        i32::try_from(extension).is_ok(),
        "kernel reservation extension does not fit an immediate"
    );
    Ok(extension)
}

/// Find an executable `int3` padding cave inside `[start, end)` avoiding symbols,
/// runtime-patched regions, boot-patched ranges, and an optional exclusion window.
#[allow(clippy::too_many_arguments)]
pub(crate) fn find_x86_padding_cave(
    layout: &KernelImageLayout,
    content: &[u8],
    symbols: &SymbolMap,
    boot_patched: &BootPatchedRanges,
    image_base: u64,
    start: usize,
    end: usize,
    required_size: usize,
    prefer_tail: bool,
    avoid_range: Option<(usize, usize)>,
) -> Option<(usize, usize)> {
    const GUARD: usize = 64;
    if start >= end || end > content.len() || required_size == 0 {
        return None;
    }

    let mut starts: Vec<usize> = Vec::new();
    let mut patched: Vec<(usize, usize)> = Vec::new();
    for entry in &symbols.entries {
        let Some(offset) = layout.content_offset_of(entry.address, image_base) else {
            continue;
        };
        if offset < start || offset >= end {
            continue;
        }
        starts.push(offset);
        if !is_runtime_patched_symbol(&entry.name) {
            continue;
        }
        // Skip same-address alias symbols so the protected interval runs to the
        // first symbol strictly past `entry.address`.
        let next = symbols
            .next_address(entry.address)
            .and_then(|addr| layout.content_offset_of(addr, image_base))
            .map_or(end, |off| off.min(end));
        if next > offset {
            patched.push((offset, next));
        }
    }
    starts.sort_unstable();
    starts.dedup();
    patched.sort_unstable();

    let overlaps_avoid = |cand_start: usize, cand_end: usize| -> bool {
        avoid_range.is_some_and(|(a_start, a_end)| a_start < cand_end && cand_start < a_end)
    };

    let mut candidates: Vec<(usize, usize)> = Vec::new();
    let mut patched_cursor = 0usize;
    let mut index = start;
    while index < end {
        if content[index] != TEXT_PADDING_BYTE {
            index += 1;
            continue;
        }
        let run_start = index;
        while index < end && content[index] == TEXT_PADDING_BYTE {
            index += 1;
        }
        let run_end = index;

        // A candidate needs `required_size + GUARD` bytes inside a single gap,
        // and every gap is bounded by the run, so a shorter run can never hold
        // one.  Skipping it here avoids scanning `starts` for the thousands of
        // tiny alignment `int3` runs that the compiler emits between functions
        // (this used to be an O(#runs * #symbols) hang on 5.10/6.1).
        if run_end - run_start < required_size.saturating_add(GUARD) {
            continue;
        }

        // `starts` is sorted, so the symbols strictly inside this run are a
        // contiguous slice.  Binary searching replaces the old linear filter.
        let inside_start = starts.partition_point(|offset| *offset <= run_start);
        let inside_end = starts.partition_point(|offset| *offset < run_end);
        let mut bounds = Vec::with_capacity(inside_end - inside_start + 2);
        bounds.push(run_start);
        bounds.extend_from_slice(&starts[inside_start..inside_end]);
        bounds.push(run_end);

        for pair in bounds.windows(2) {
            let (gap_start, gap_end) = (pair[0], pair[1]);
            while patched_cursor < patched.len() && patched[patched_cursor].1 <= gap_start {
                patched_cursor += 1;
            }
            let mut floor = gap_start;
            for &(symbol_start, symbol_end) in &patched[patched_cursor..] {
                if symbol_end <= gap_start {
                    continue;
                }
                if symbol_start >= gap_end {
                    break;
                }
                floor = floor.max(symbol_end + GUARD);
            }
            let min_candidate = align_up(floor, 16);
            if min_candidate + required_size + GUARD > gap_end {
                continue;
            }

            if prefer_tail {
                let tail_candidate = (gap_end - GUARD - required_size) & !15;
                if tail_candidate >= min_candidate
                    && !boot_patched.overlaps(tail_candidate, tail_candidate + required_size)
                    && !overlaps_avoid(tail_candidate, tail_candidate + required_size)
                {
                    candidates.push((tail_candidate, gap_end - tail_candidate));
                    continue;
                }
            }

            let mut candidate = min_candidate;
            let page_aligned = align_up(candidate, 4096);
            if page_aligned + required_size + GUARD <= gap_end {
                candidate = page_aligned;
            }
            if !boot_patched.overlaps(candidate, candidate + required_size)
                && !overlaps_avoid(candidate, candidate + required_size)
            {
                if !prefer_tail {
                    return Some((candidate, gap_end - candidate));
                }
                candidates.push((candidate, gap_end - candidate));
            }
        }
    }

    candidates.pop()
}

/// Find an executable cave in the trailing padding of `.init.text` between
/// `_einittext` and the next higher-address symbol (such as `early_top_pgt`,
/// `kthreadd_done`, or `__initdata_begin`).
///
/// The padding is uniformly `0x00` on 5.10–6.12 GKI kernels or `0xcc` (`int3`) on
/// 6.18.  Placing the self-restoring bootstrap here uses zero permanent `.text`
/// after `free_initmem()`.
pub(crate) fn find_x86_init_tail_cave(
    layout: &KernelImageLayout,
    content: &[u8],
    symbols: &SymbolMap,
    boot_patched: &BootPatchedRanges,
    image_base: u64,
    required_size: usize,
    call_sites: &[u64],
) -> Option<(usize, usize, u8)> {
    const GUARD: usize = 64;
    if required_size == 0 {
        return None;
    }
    let einittext = symbols.resolve("_einittext").ok()?;
    let next_address = symbols.next_address(einittext.address)?;
    let einittext_mem = einittext.address.checked_sub(image_base)?;
    let next_mem = next_address.checked_sub(image_base)?;

    // Ensure `_einittext..next_sym` lies inside one readable+executable file-backed
    // PT_LOAD segment so the entire cave is executable before `free_initmem()`.
    let segment = layout.segments.iter().find(|seg| {
        seg.is_readable_executable()
            && einittext_mem >= seg.memory_offset
            && seg
                .memory_offset
                .checked_add(seg.file_size)
                .is_some_and(|mem_end| next_mem <= mem_end)
    })?;

    let einittext_offset = usize::try_from(
        einittext_mem
            .checked_sub(segment.memory_offset)?
            .checked_add(segment.file_offset)?,
    )
    .ok()?;
    let next_offset = usize::try_from(
        next_mem
            .checked_sub(segment.memory_offset)?
            .checked_add(segment.file_offset)?,
    )
    .ok()?;
    if einittext_offset >= next_offset || next_offset > content.len() {
        return None;
    }

    // Scan backwards from `next_sym` across a uniform `0x00` or `0xcc` tail run.
    let fill_byte = *content.get(next_offset.checked_sub(1)?)?;
    if fill_byte != 0x00 && fill_byte != TEXT_PADDING_BYTE {
        return None;
    }
    let mut fill_start = next_offset;
    while fill_start > einittext_offset && content[fill_start - 1] == fill_byte {
        fill_start -= 1;
    }

    let cave_offset = align_up(fill_start.checked_add(GUARD)?, 16);
    let cave_size = next_offset.checked_sub(cave_offset)?;
    if cave_size < required_size {
        return None;
    }
    if boot_patched.overlaps(cave_offset, next_offset) {
        return None;
    }
    let has_symbol_inside = symbols.entries.iter().any(|entry| {
        layout
            .content_offset_of(entry.address, image_base)
            .is_some_and(|offset| offset >= cave_offset && offset < next_offset)
    });
    if has_symbol_inside {
        return None;
    }

    let cave_address = layout.address_of(cave_offset, image_base)?;
    let cave_end_address = cave_address.checked_add(u64::try_from(required_size - 1).ok()?)?;
    if call_sites.iter().any(|&site| {
        <CallRel32 as BranchCodec>::encode(site, cave_address).is_err()
            || <CallRel32 as BranchCodec>::encode(site, cave_end_address).is_err()
    }) {
        return None;
    }

    Some((cave_offset, cave_size, fill_byte))
}

/// Find a permanent executable cave in the zero-filled tail of the last text
/// page, i.e. `[_etext, align_up(_etext, 4096))`.
///
/// `_etext` is not page aligned on several GKI kernels (android12-5.10 has
/// 3296 B, android13-5.10 1760 B, android14-5.15 3982 B and android14-6.1
/// 3150 B of padding before the next page), and `mark_rodata_ro()` keeps that
/// final text page read-only+executable.  Placing the bootstrap there is safe
/// once every byte is verified zero, the page is still inside `PT_LOAD[0]`
/// (PF_R | PF_X), and it does not run past `__start_rodata`.
pub(crate) fn find_x86_etext_zero_tail_cave(
    layout: &KernelImageLayout,
    content: &[u8],
    symbols: &SymbolMap,
    image_base: u64,
    required_size: usize,
) -> Option<(usize, usize)> {
    // Keep a little distance from `_etext` itself so the last real instruction
    // is never clobbered, aligned to 16 bytes like the regular padding cave.
    const GUARD: usize = 16;
    if required_size == 0 {
        return None;
    }
    let etext = symbols.resolve("_etext").ok()?;
    let page_end = align_up_u64(etext.address, X86_PAGE_SIZE)?;
    if page_end <= etext.address {
        // _etext already sits on a page boundary: there is no tail.
        return None;
    }
    // The tail page has to stay inside the first (readable+executable) text
    // segment, which is the one the kernel maps as permanent .text.
    let first = layout.segments.first()?;
    if !first.is_readable_executable() {
        return None;
    }
    let page_end_memory = page_end.checked_sub(image_base)?;
    if page_end_memory < first.memory_offset
        || page_end_memory > first.memory_offset.checked_add(first.memory_size)?
    {
        return None;
    }
    // If the kernel exposes rodata right after text, never cross into it.
    if let Ok(rodata) = symbols.resolve("__start_rodata")
        && page_end > rodata.address
    {
        return None;
    }
    let etext_offset = layout.content_offset_of(etext.address, image_base)?;
    let page_end_offset = layout
        .content_offset_of(page_end.checked_sub(1)?, image_base)?
        .checked_add(1)?;
    if page_end_offset > content.len() || page_end_offset <= etext_offset {
        return None;
    }
    let cave_start = align_up(etext_offset.checked_add(GUARD)?, 16);
    let cave_end = cave_start.checked_add(required_size)?;
    if cave_end > page_end_offset {
        return None;
    }
    if content
        .get(cave_start..cave_end)?
        .iter()
        .any(|byte| *byte != 0)
    {
        return None;
    }
    // Deliberately not filtered through BootPatchedRanges: that analysis is a
    // heuristic bounded by in-text symbols and, without BTF (e.g. android12-5.10),
    // falls back to guessed alt_instr layouts that can spuriously extend past
    // _etext.  The verified-zero bytes here live strictly *after* the end of
    // executable text, so no real patch site can occupy them.
    Some((cave_start, page_end_offset - cave_start))
}

/// Find executable padding inside `.text` for the bootstrap.
///
/// `content` is the decompressed image, so the returned offset is a *content*
/// offset; `build_bootstrap` turns it back into a linked address.  Everything
/// in here therefore has to be converted with `KernelImageLayout`, which is the
/// only thing that knows how the image's segments are stored.
#[cfg(test)]
pub fn find_x86_text_cave(
    layout: &KernelImageLayout,
    content: &[u8],
    symbols: &SymbolMap,
    image_base: u64,
    text_start: &MapSymbol,
    text_end: &MapSymbol,
    required_size: usize,
) -> Result<(usize, usize)> {
    let start = layout.offset_of(text_start.address, image_base, 0, "_stext")?;
    let end = layout.offset_of(text_end.address, image_base, 0, "_etext")?;
    ensure!(
        start < end && end <= content.len() && required_size > 0,
        "cannot establish a permanent text range"
    );
    let boot_patched = BootPatchedRanges::collect(layout, content, symbols, image_base, None);
    find_x86_padding_cave(
        layout,
        content,
        symbols,
        &boot_patched,
        image_base,
        start,
        end,
        required_size,
        false,
        None,
    )
    .with_context(|| {
        format!("cannot find 0x{required_size:x} bytes of .text padding that no symbol occupies")
    })
}
