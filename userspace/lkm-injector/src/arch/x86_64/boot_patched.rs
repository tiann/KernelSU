//!
//! Volatile x86-64 boot-patch knowledge: the code ranges the kernel rewrites
//! during early boot, plus the fallback struct layouts used when BTF does not
//! describe them.  Everything here is x86-64 specific.

use crate::bytes::{read_i32, read_u64};
use crate::kernel::btf::KernelBtf;
use crate::kernel::layout::ImageLayout;
use crate::kernel::symbols::SymbolMap;

use super::layout::{KernelImageLayout, X86_PAGE_SIZE};

/// Names of the symbols whose bodies the kernel rewrites during early boot.
///
/// The SRSO/retbleed/retpoline mitigations *generate* thunks in those areas and
/// fill the remainder with int3, so a cave placed in their padding is gone by
/// the time the kernel calls it. Every other cc run in .text is plain alignment
/// padding that nothing but the bootstrap executes.
pub fn is_runtime_patched_symbol(name: &str) -> bool {
    let name = name.trim_start_matches('_');
    ["srso", "retbleed", "retpoline", "thunk", "altinstr", "ibt"]
        .iter()
        .any(|marker| name.contains(marker))
}

/// alt_instr fallback layout: (entry_size, instr_offset, instrlen,
/// replacementlen) when BTF does not describe the struct (modern x86-64: 14).
pub const ALT_INSTR_FALLBACK: (usize, usize, usize, usize) = (14, 0, 12, 13);

/// jump_entry fallback: (start_sym, end_sym, struct, field, size, len).
pub const JUMP_ENTRY_FALLBACK: (&str, &str, &str, &str, usize, usize) = (
    "__start___jump_table",
    "__stop___jump_table",
    "jump_entry",
    "code",
    16,
    8,
);

/// static_call_site fallback.
pub const STATIC_CALL_SITE_FALLBACK: (&str, &str, &str, &str, usize, usize) = (
    "__start_static_call_sites",
    "__stop_static_call_sites",
    "static_call_site",
    "addr",
    8,
    8,
);

/// paravirt_patch_site fallback: (entry_size, instr_off, instr_size, len_off).
/// instr may be a 64-bit VA pointer or a 32-bit relative offset.
pub const PARAVIRT_PATCH_SITE_FALLBACK: (usize, usize, usize, Option<usize>) = (16, 0, 8, Some(9));

/// Plain s32 arrays of PC-relative offsets the mitigations patch at boot.
pub const PCREL_SITE_ARRAYS: [(&str, &str); 5] = [
    ("__retpoline_sites", "__retpoline_sites_end"),
    ("__return_sites", "__return_sites_end"),
    ("__srso_sites", "__srso_sites_end"),
    ("__start_ibt_endbr_seal", "__stop_ibt_endbr_seal"),
    ("__start_cfi_sites", "__stop_cfi_sites"),
];

/// Code the kernel rewrites during early boot.
///
/// `int3` padding looks free in the image, but the kernel copies real code into
/// parts of it: `apply_alternatives` writes replacement bodies over the recorded
/// sites, the retpoline/return/SRSO mitigations patch the addresses listed in
/// their site arrays, and kCFI builds indirect-call thunks.  A cave inside any
/// of those ranges is overwritten before the bootstrap is ever called.
pub struct BootPatchedRanges {
    ranges: Vec<(usize, usize)>,
}

impl BootPatchedRanges {
    /// Every recorded patch site, as content offsets.
    pub(crate) fn collect(
        layout: &KernelImageLayout,
        content: &[u8],
        symbols: &SymbolMap,
        image_base: u64,
        kernel_btf: Option<&KernelBtf>,
    ) -> Self {
        let mut ranges = Vec::new();
        let offset = |name: &str| -> Option<usize> {
            let symbol = symbols.resolve(name).ok()?;
            layout.content_offset_of(symbol.address, image_base)
        };
        let push_range = |ranges: &mut Vec<(usize, usize)>, site: usize, length: usize| {
            ranges.push((
                site.saturating_sub(1),
                site.saturating_add(length).saturating_add(1),
            ));
        };
        // Relative-offset tables store the patched instruction as a 32-bit
        // signed displacement from the field's own address.
        let record_rel = |ranges: &mut Vec<(usize, usize)>,
                          field_offset: usize,
                          displacement: i32,
                          length: usize| {
            let Some(field_address) = layout.address_of(field_offset, image_base) else {
                return;
            };
            let Some(site_address) = field_address.checked_add_signed(i64::from(displacement))
            else {
                return;
            };
            let Some(site) = layout.content_offset_of(site_address, image_base) else {
                return;
            };
            push_range(ranges, site, length);
        };

        // `struct alt_instr` layout queried via BTF (modern x86-64 kernels use 14 bytes).
        if let (Some(start), Some(end)) = (
            offset("__alt_instructions"),
            offset("__alt_instructions_end"),
        ) {
            let btf_alt = kernel_btf.and_then(|btf| {
                let info = btf
                    .struct_layout("alt_instr", &["instr_offset", "instrlen", "replacementlen"])?;
                let size = usize::try_from(info.size).ok()?;
                let instr_off = usize::try_from(info.fields.get("instr_offset")?.offset).ok()?;
                let instrlen_off = usize::try_from(info.fields.get("instrlen")?.offset).ok()?;
                let replen_off = usize::try_from(info.fields.get("replacementlen")?.offset).ok()?;
                (size > 0 && instr_off + 4 <= size && instrlen_off < size && replen_off < size)
                    .then_some((size, instr_off, instrlen_off, replen_off))
            });
            let (entry_size, instr_off, instrlen_off, replen_off) =
                btf_alt.unwrap_or(ALT_INSTR_FALLBACK);
            let mut entry = start;
            while entry + entry_size <= end && entry + entry_size <= content.len() {
                if let Ok(disp) = read_i32(content, entry + instr_off) {
                    let length = usize::from(content[entry + instrlen_off])
                        .max(usize::from(content[entry + replen_off]));
                    record_rel(&mut ranges, entry + instr_off, disp, length);
                }
                entry += entry_size;
            }
        }

        // `struct jump_entry` and `struct static_call_site` use BTF when present.
        for (first, last, struct_name, field_name, default_size, site_len) in
            [JUMP_ENTRY_FALLBACK, STATIC_CALL_SITE_FALLBACK]
        {
            let (Some(start), Some(end)) = (offset(first), offset(last)) else {
                continue;
            };
            let btf_entry = kernel_btf.and_then(|btf| {
                let info = btf.struct_layout(struct_name, &[field_name])?;
                let size = usize::try_from(info.size).ok()?;
                let field_off = usize::try_from(info.fields.get(field_name)?.offset).ok()?;
                (size > 0 && field_off + 4 <= size).then_some((size, field_off))
            });
            let (entry_size, field_off) = btf_entry.unwrap_or((default_size, 0));
            let mut entry = start;
            while entry + entry_size <= end && entry + entry_size <= content.len() {
                if let Ok(disp) = read_i32(content, entry + field_off) {
                    record_rel(&mut ranges, entry + field_off, disp, site_len);
                }
                entry += entry_size;
            }
        }

        // `struct paravirt_patch_site`: `instr` may be a 64-bit VA pointer or a 32-bit relative offset.
        if let (Some(start), Some(end)) = (
            offset("__start_parainstructions"),
            offset("__stop_parainstructions"),
        ) {
            let btf_pv = kernel_btf.and_then(|btf| {
                let info = btf.struct_layout("paravirt_patch_site", &["instr", "len"])?;
                let size = usize::try_from(info.size).ok()?;
                let instr = info.fields.get("instr")?;
                let instr_off = usize::try_from(instr.offset).ok()?;
                let instr_size = usize::try_from(instr.size?).ok()?;
                let len_off = usize::try_from(info.fields.get("len")?.offset).ok()?;
                (size > 0
                    && matches!(instr_size, 4 | 8)
                    && instr_off + instr_size <= size
                    && len_off < size)
                    .then_some((size, instr_off, instr_size, Some(len_off)))
            });
            let (entry_size, instr_off, instr_size, len_off) =
                btf_pv.unwrap_or(PARAVIRT_PATCH_SITE_FALLBACK);
            let mut entry = start;
            while entry + entry_size <= end && entry + entry_size <= content.len() {
                let length = len_off
                    .and_then(|off| content.get(entry + off).copied())
                    .map_or(8usize, |v| usize::from(v).max(8));
                if instr_size == 8 {
                    if let Ok(va) = read_u64(content, entry + instr_off)
                        && let Some(site) = layout.content_offset_of(va, image_base)
                    {
                        push_range(&mut ranges, site, length);
                    }
                } else if let Ok(disp) = read_i32(content, entry + instr_off) {
                    record_rel(&mut ranges, entry + instr_off, disp, length);
                }
                entry += entry_size;
            }
        }

        // Plain `s32` arrays of PC-relative offsets.
        for (start_name, end_name) in PCREL_SITE_ARRAYS {
            let (Some(start), Some(end)) = (offset(start_name), offset(end_name)) else {
                continue;
            };
            let mut entry = start;
            while entry + 4 <= end && entry + 4 <= content.len() {
                if let Ok(site) = read_i32(content, entry) {
                    record_rel(&mut ranges, entry, site, 8);
                }
                entry += 4;
            }
        }

        // `hypercall_page` is overwritten with hypervisor stubs at boot (one 4 KiB page).
        if let Some(hp) = offset("hypercall_page") {
            let hp_end = hp.saturating_add(X86_PAGE_SIZE as usize).min(content.len());
            ranges.push((hp, hp_end));
        }

        Self::from_ranges(ranges)
    }

    pub(crate) fn from_ranges(mut ranges: Vec<(usize, usize)>) -> Self {
        ranges.retain(|&(low, high)| low < high);
        ranges.sort_unstable();
        let mut merged: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
        for (low, high) in ranges {
            if let Some(last) = merged.last_mut()
                && low <= last.1
            {
                last.1 = last.1.max(high);
            } else {
                merged.push((low, high));
            }
        }
        Self { ranges: merged }
    }

    #[cfg(test)]
    pub(crate) fn ranges(&self) -> &[(usize, usize)] {
        &self.ranges
    }

    pub(crate) fn overlaps(&self, start: usize, end: usize) -> bool {
        if start >= end {
            return false;
        }
        let idx = self.ranges.partition_point(|&(_, high)| high <= start);
        self.ranges.get(idx).is_some_and(|&(low, _)| low < end)
    }
}
