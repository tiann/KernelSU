//!
//! AArch64 (`Image`) LKM injection: kallsyms/BTF recovery, patch site
//! discovery, text tail cave selection and capsule placement.

#![allow(clippy::similar_names)]

#[cfg(test)]
use std::collections::BTreeMap;
use std::collections::{BTreeSet, HashSet};

use anyhow::{Context, Result, bail, ensure};

use crate::Error;

use super::backend::{
    ARM64_DESCRIPTOR, ArchBackend, ArchDescriptor, ContainerOutput, ContainerSession,
    InjectionTarget, PatchPlan, PreparedImage, ReportDetails, UnpackedContainer,
};
use super::bootstrap::{
    BootstrapLayoutSpec, BootstrapRelocator, LinkedBootstrap, RelocationContext,
};
#[cfg(test)]
use super::bootstrap::{BootstrapObject, CommonBootstrapParams, common_bootstrap_definitions};
use super::btf::KernelBtf;
use super::bytes::{align_up, get_slice, get_slice_mut, read_u32, read_u64, write_u32, write_u64};
use super::capsule::Capsule;
use super::elf::{
    R_AARCH64_ABS32, R_AARCH64_ABS64, R_AARCH64_ADD_ABS_LO12_NC, R_AARCH64_ADR_PREL_PG_HI21,
    R_AARCH64_CALL26, R_AARCH64_JUMP26,
};
use super::image::{
    BranchCodec, CallMatch, IdentityLayout, check_non_overlapping, find_unique_direct_call,
    is_branch, patch_site_scan_range, write_branch,
};
use super::restore::{PatchedImage, RestoreCave, RestoreRecord, RestoreSite, RestoreSiteKind};
use super::symbols::{
    GkiAbi, MapSymbol, RequiredSymbolSpec, RequiredSymbols, SymbolMap, is_arm64_kernel_address,
    is_text_boundary_symbol, symbol_addresses,
};
#[cfg(test)]
use super::symbols::{RecoveredKernelMetadata, recover_kernel_metadata};

/// Everything the arm64 bootstrap resolves from the kernel symbol map.
pub const REQUIRED_SYMBOLS: &[RequiredSymbolSpec] = &[
    RequiredSymbolSpec::new("_text"),
    RequiredSymbolSpec::new("_end").allow_end(),
    RequiredSymbolSpec::new("_stext"),
    RequiredSymbolSpec::new("_etext"),
    RequiredSymbolSpec::new("linux_banner"),
    RequiredSymbolSpec::new("arm64_memblock_init"),
    RequiredSymbolSpec::new("memblock_reserve"),
    RequiredSymbolSpec::new("memstart_addr"),
    RequiredSymbolSpec::new("kimage_voffset"),
    RequiredSymbolSpec::new("kernel_init"),
    RequiredSymbolSpec::new("async_synchronize_full"),
    RequiredSymbolSpec::new("load_module"),
    RequiredSymbolSpec::new("strndup_user"),
    RequiredSymbolSpec::new("vmalloc").or("vmalloc_noprof"),
    RequiredSymbolSpec::new("memcpy"),
    RequiredSymbolSpec::new("kstrdup"),
    // The bootstrap logs through the kernel's printk; `_printk` is the symbol
    // since 5.15 (older kernels keep a real `printk`).  Missing means the
    // injection still succeeds, only without its boot messages.
    RequiredSymbolSpec::new("_printk").or("printk").optional(),
];

// Image, capsule, ELF, and kallsyms wire constants.
pub const ARM64_IMAGE_MAGIC_OFFSET: usize = 0x38;
pub const ARM64_IMAGE_MAGIC: &[u8; 4] = b"ARM\x64";
pub const ARM64_IMAGE_SIZE_OFFSET: usize = 0x10;

/// `int3`-style padding the compiler leaves between functions; the arm64 `.text`
/// tail is zero filled.
pub const TEXT_PADDING_BYTE: u8 = 0;

pub const TEXT_CAVE_ALIGNMENT: usize = 16;
pub const TEXT_CAVE_PREFERRED_ALIGNMENT: usize = 4096;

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
        &IdentityLayout::new(image.len()),
        image,
        image_size,
        ARM64_DESCRIPTOR.container_name,
        u64::from(ARM64_DESCRIPTOR.pointer_size),
        is_arm64_kernel_address,
    )
}

/// Whether `data` carries the ARM64 `Image` header, i.e. whether it is an
/// uncompressed arm64 kernel rather than an Android boot image.
pub fn is_arm64_image(data: &[u8]) -> bool {
    data.len() >= ARM64_IMAGE_MAGIC_OFFSET + ARM64_IMAGE_MAGIC.len()
        && &data[ARM64_IMAGE_MAGIC_OFFSET..ARM64_IMAGE_MAGIC_OFFSET + ARM64_IMAGE_MAGIC.len()]
            == ARM64_IMAGE_MAGIC
}

pub fn parse_arm64_image_size(image: &[u8]) -> Result<usize> {
    ensure!(
        image.len() >= 64,
        "kernel Image is smaller than the ARM64 header"
    );
    ensure!(
        is_arm64_image(image),
        "kernel input is not an uncompressed ARM64 Image"
    );
    let image_size = read_u64(image, ARM64_IMAGE_SIZE_OFFSET)?;
    ensure!(
        image_size != 0,
        "ARM64 Image header has image_size=0; unsupported input"
    );
    usize::try_from(image_size).context("ARM64 Image image_size does not fit this host")
}

pub fn decode_bl_target(instruction: u32, source_address: u64) -> Option<u64> {
    if instruction & 0xfc00_0000 != 0x9400_0000 {
        return None;
    }
    let immediate = i64::from((instruction << 6) as i32) >> 4;
    source_address.checked_add_signed(immediate)
}

pub fn encode_bl(source_address: u64, target_address: u64) -> Result<u32> {
    let displacement = i128::from(target_address) - i128::from(source_address);
    ensure!(
        displacement % 4 == 0,
        "ARM64 BL target is not 4-byte aligned"
    );
    let immediate = displacement >> 2;
    ensure!(
        (-(1i128 << 25)..(1i128 << 25)).contains(&immediate),
        "ARM64 BL from 0x{source_address:x} to 0x{target_address:x} is out of range"
    );
    Ok(0x9400_0000 | (u32::try_from(immediate & 0x03ff_ffff)?))
}

/// `BL` is a 26 bit signed word offset in a 4 byte instruction, so the scan
/// only ever looks at 4 byte aligned words.
pub struct BlBranch;

impl BranchCodec for BlBranch {
    const LENGTH: usize = 4;
    const ALIGNMENT: usize = 4;
    const NAME: &'static str = "BL";

    fn decode(content: &[u8], offset: usize, address: u64) -> Option<u64> {
        decode_bl_target(read_u32(content, offset).ok()?, address)
    }

    fn encode(source_address: u64, target_address: u64) -> Result<Vec<u8>> {
        Ok(encode_bl(source_address, target_address)?
            .to_le_bytes()
            .to_vec())
    }
}

pub fn decode_sub_shifted_register(instruction: u32) -> Option<(u32, u32, u32)> {
    (instruction & 0xffe0_fc00 == 0xcb00_0000).then_some((
        instruction & 31,
        (instruction >> 5) & 31,
        (instruction >> 16) & 31,
    ))
}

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
        if offset < start + 8 {
            continue;
        }
        let Some((size_destination, _, kernel_start)) =
            decode_sub_shifted_register(read_u32(image, offset - 8)?)
        else {
            continue;
        };
        let Some((start_destination, start_left, _)) =
            decode_sub_shifted_register(read_u32(image, offset - 4)?)
        else {
            continue;
        };
        if size_destination == 1
            && start_destination == 0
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

pub const fn rotate_right_width(value: u64, shift: u32, width: u32) -> u64 {
    let mask = if width == 64 {
        u64::MAX
    } else {
        (1u64 << width) - 1
    };
    let shift = shift % width;
    if shift == 0 {
        value & mask
    } else {
        ((value >> shift) | (value << (width - shift))) & mask
    }
}

pub fn decode_orr_immediate(instruction: u32) -> Option<(u64, u32, u32)> {
    if instruction >> 31 != 1 || instruction & 0x7f80_0000 != 0x3200_0000 {
        return None;
    }
    let n = (instruction >> 22) & 1;
    let immr = (instruction >> 16) & 0x3f;
    let imms = (instruction >> 10) & 0x3f;
    let length_source = (n << 6) | ((!imms) & 0x3f);
    if length_source == 0 {
        return None;
    }
    let length = length_source.ilog2();
    if length < 1 {
        return None;
    }
    let levels = (1u32 << length) - 1;
    let size = imms & levels;
    let rotate = immr & levels;
    if size == levels {
        return None;
    }
    let element_width = 1u32 << length;
    let element = rotate_right_width((1u64 << (size + 1)) - 1, rotate, element_width);
    let mut immediate = 0u64;
    for bit in (0..64).step_by(element_width as usize) {
        immediate |= element << bit;
    }
    Some((immediate, (instruction >> 5) & 31, instruction & 31))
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
    let mut async_targets = symbol_addresses(
        symbols,
        &["async_synchronize_full", "async_synchronize_cookie_domain"],
    );
    async_targets.insert(required.get("async_synchronize_full").address);
    let mut strndup_targets = symbol_addresses(symbols, &["strndup_user"]);
    strndup_targets.insert(required.get("strndup_user").address);
    let mut memblock_targets = symbol_addresses(symbols, &["memblock_reserve"]);
    memblock_targets.insert(required.get("memblock_reserve").address);

    let async_call = find_unique_direct_call::<BlBranch>(
        &IdentityLayout::new(image.len()),
        image,
        symbols,
        image_base,
        required.get("kernel_init"),
        &async_targets,
        "kernel_init async call",
        0x4000,
    )?;
    let strndup_call = find_unique_direct_call::<BlBranch>(
        &IdentityLayout::new(image.len()),
        image,
        symbols,
        image_base,
        required.get("load_module"),
        &strndup_targets,
        "load_module strndup_user call",
        0x10000,
    )?;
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
    let start = text_start
        .address
        .checked_sub(image_base)
        .and_then(|value| usize::try_from(value).ok())
        .context("_stext is below the Image base")?;
    let end = text_end
        .address
        .checked_sub(image_base)
        .and_then(|value| usize::try_from(value).ok())
        .context("_etext is below the Image base")?;
    ensure!(
        end > start && end <= image_size && end <= image.len() && required_size > 0,
        "cannot establish a file-backed permanent-text range"
    );

    let mut zero_start = end;
    while zero_start > start && image[zero_start - 1] == padding_byte {
        zero_start -= 1;
    }
    let aligned_start = align_up(zero_start, TEXT_CAVE_ALIGNMENT);
    let preferred_start = align_up(zero_start, TEXT_CAVE_PREFERRED_ALIGNMENT);
    let mut starts = Vec::with_capacity(2);
    if preferred_start < end {
        starts.push(preferred_start);
    }
    if !starts.contains(&aligned_start) {
        starts.push(aligned_start);
    }

    let mut rejected_symbols = Vec::new();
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
        return Ok((candidate_start, end - candidate_start));
    }

    rejected_symbols.sort();
    rejected_symbols.dedup();
    bail!(
        "cannot find 0x{required_size:x} bytes of proven 0x{padding_byte:02x} padding before {}{}",
        text_end.name,
        if rejected_symbols.is_empty() {
            String::new()
        } else {
            format!("; symbols in padding: {}", rejected_symbols.join(", "))
        }
    )
}

pub struct Arm64Relocator;
pub static ARM64_RELOCATOR: Arm64Relocator = Arm64Relocator;

impl BootstrapRelocator for Arm64Relocator {
    fn relocation_width(&self, relocation_type: u32) -> Result<usize> {
        match relocation_type {
            R_AARCH64_ABS64 => Ok(8),
            R_AARCH64_ABS32
            | R_AARCH64_CALL26
            | R_AARCH64_JUMP26
            | R_AARCH64_ADR_PREL_PG_HI21
            | R_AARCH64_ADD_ABS_LO12_NC => Ok(4),
            _ => bail!("unsupported AArch64 bootstrap relocation {relocation_type}"),
        }
    }

    fn apply_relocation(&self, ctx: &mut RelocationContext<'_>) -> Result<()> {
        let value = i128::from(ctx.symbol_value) + i128::from(ctx.addend);
        let output_offset = ctx.output_offset;
        let place_address = ctx.place_address;
        let relocation_type = ctx.relocations[ctx.relocation_index].relocation_type;
        match relocation_type {
            R_AARCH64_ABS64 => {
                ensure!(
                    output_offset.is_multiple_of(8),
                    "unaligned ABS64 relocation"
                );
                write_u64(
                    ctx.output,
                    output_offset,
                    u64::try_from(value).context("ABS64 relocation overflow")?,
                )
            }
            R_AARCH64_ABS32 => {
                ensure!(
                    output_offset.is_multiple_of(4),
                    "unaligned ABS32 relocation"
                );
                write_u32(
                    ctx.output,
                    output_offset,
                    u32::try_from(value).context("ABS32 relocation overflow")?,
                )
            }
            R_AARCH64_CALL26 | R_AARCH64_JUMP26 => {
                let delta = value - i128::from(place_address);
                ensure!(delta % 4 == 0, "branch target is not instruction-aligned");
                let immediate = delta / 4;
                ensure!(
                    (-(1i128 << 25)..(1i128 << 25)).contains(&immediate),
                    "branch target is outside the AArch64 26-bit range"
                );
                let instruction = read_u32(ctx.output, output_offset)?;
                let opcode = if relocation_type == R_AARCH64_CALL26 {
                    0x9400_0000
                } else {
                    0x1400_0000
                };
                ensure!(
                    instruction & 0xfc00_0000 == opcode,
                    "branch relocation does not target the expected instruction"
                );
                let encoded = u32::try_from((immediate as i64 as u64) & 0x03ff_ffff)?;
                write_u32(ctx.output, output_offset, opcode | encoded)
            }
            R_AARCH64_ADR_PREL_PG_HI21 => {
                let target = u64::try_from(value).context("ADRP relocation overflow")?;
                let page_delta =
                    (i128::from(target & !0xfff) - i128::from(place_address & !0xfff)) / 4096;
                ensure!(
                    (-(1i128 << 20)..(1i128 << 20)).contains(&page_delta),
                    "ADRP target is outside the AArch64 21-bit page range"
                );
                let instruction = read_u32(ctx.output, output_offset)?;
                ensure!(
                    instruction & 0x9f00_0000 == 0x9000_0000,
                    "ADRP relocation does not target an ADRP instruction"
                );
                let immediate = (page_delta as i64 as u64) & 0x1f_ffff;
                let immlo = u32::try_from((immediate & 0x3) << 29)?;
                let immhi = u32::try_from(((immediate >> 2) & 0x7_ffff) << 5)?;
                write_u32(
                    ctx.output,
                    output_offset,
                    (instruction & !0x60ff_ffe0) | immlo | immhi,
                )
            }
            R_AARCH64_ADD_ABS_LO12_NC => {
                let target = u64::try_from(value).context("ADD relocation overflow")?;
                let instruction = read_u32(ctx.output, output_offset)?;
                ensure!(
                    instruction & 0x7f40_0000 == 0x1100_0000,
                    "ADD relocation does not target an unshifted ADD-immediate instruction"
                );
                let immediate = u32::try_from((target & 0xfff) << 10)?;
                write_u32(
                    ctx.output,
                    output_offset,
                    (instruction & !0x003f_fc00) | immediate,
                )
            }
            _ => bail!("unsupported AArch64 bootstrap relocation {relocation_type}"),
        }
    }
}

fn encode_arm64_container_state(image_size: usize) -> Result<Vec<u8>> {
    Ok(u64::try_from(image_size)?.to_le_bytes().to_vec())
}

fn decode_arm64_container_state(state: &[u8]) -> Result<u64> {
    ensure!(
        state.len() == 8,
        "restore record is not an arm64 container state ({} bytes)",
        state.len()
    );
    read_u64(state, 0)
}

pub struct Arm64Backend;
pub static ARM64_BACKEND: Arm64Backend = Arm64Backend;

struct Arm64Session {
    image_size: usize,
}

struct Arm64Target {
    image_size: usize,
}

impl ArchBackend for Arm64Backend {
    fn descriptor(&self) -> &'static ArchDescriptor {
        &ARM64_DESCRIPTOR
    }

    fn probe_raw_kernel(&self, data: &[u8]) -> bool {
        is_arm64_image(data)
    }

    fn relocator(&self) -> &'static dyn BootstrapRelocator {
        &ARM64_RELOCATOR
    }

    fn required_symbols(&self) -> &'static [RequiredSymbolSpec] {
        REQUIRED_SYMBOLS
    }

    fn kernel_address_validator(&self) -> fn(u64) -> bool {
        is_arm64_kernel_address
    }

    fn unpack(&self, raw_kernel: &[u8]) -> Result<UnpackedContainer> {
        let image_size = parse_arm64_image_size(raw_kernel)?;
        ensure!(
            raw_kernel.len() <= image_size,
            "input has bytes beyond ARM64 image_size; appended DTB/metadata is unsupported"
        );
        Ok(UnpackedContainer {
            content: raw_kernel.to_vec(),
            session: Box::new(Arm64Session { image_size }),
        })
    }

    fn verify_patched_site(&self, content: &[u8], site: &RestoreSite) -> Result<()> {
        let range = site.range()?;
        match site.kind {
            RestoreSiteKind::DirectCall => {
                if !is_branch::<BlBranch>(content, range.start) {
                    return Err(Error::NotPatched.into());
                }
            }
            RestoreSiteKind::Immediate | RestoreSiteKind::Custom => {
                if site.is_intact(content)? {
                    return Err(Error::AlreadyPatched.into());
                }
            }
        }
        Ok(())
    }

    fn undo_capsule_from_content(&self, image: &[u8], patched: &PatchedImage) -> Result<Vec<u8>> {
        let record = &patched.record;
        let original_len = usize::try_from(record.original_content_len)?;
        ensure!(
            patched.capsule_offset >= original_len,
            "the capsule starts inside the original image"
        );
        ensure!(
            original_len <= image.len(),
            "the recorded image is 0x{original_len:x} bytes, the input only has 0x{:x}",
            image.len()
        );

        let mut content = image[..original_len].to_vec();
        for site in &record.sites {
            self.verify_patched_site(&content, site)?;
        }
        record.apply(&mut content)?;

        let image_size = decode_arm64_container_state(&record.container_state)?;
        ensure!(
            image_size == record.original_content_len,
            "restore record disagrees about the original image size"
        );
        write_u64(&mut content, ARM64_IMAGE_SIZE_OFFSET, image_size)?;
        record.verify(&content)?;
        Ok(content)
    }
}

impl ContainerSession for Arm64Session {
    fn default_container_state(&self) -> Result<Vec<u8>> {
        encode_arm64_container_state(self.image_size)
    }

    fn prepare_image(
        &self,
        content: &[u8],
        _original_container_state: Option<&[u8]>,
    ) -> Result<PreparedImage> {
        let image_size = parse_arm64_image_size(content)?;
        ensure!(
            content.len() <= image_size,
            "input has bytes beyond ARM64 image_size; appended DTB/metadata is unsupported"
        );
        Ok(PreparedImage {
            layout: Box::new(IdentityLayout::new(content.len())),
            kernel_total_size: image_size,
            fixup_bounds_size: image_size,
            target: Box::new(Arm64Target { image_size }),
        })
    }

    fn repack_restored(
        &self,
        restored_content: Vec<u8>,
        record: &RestoreRecord,
    ) -> Result<ContainerOutput> {
        let image_size = decode_arm64_container_state(&record.container_state)?;
        Ok((
            restored_content,
            vec![("Image size field restored", format!("0x{image_size:x}"))],
        ))
    }
}

impl InjectionTarget for Arm64Target {
    fn validate_symbols(&self, required: &RequiredSymbols) -> Result<()> {
        required.validate_image_bounds(self.image_size)
    }

    fn analyze_and_plan(
        &self,
        content: &[u8],
        symbols: &SymbolMap,
        required: &RequiredSymbols,
        bootstrap_spec: BootstrapLayoutSpec,
        _kernel_btf: Option<&KernelBtf>,
    ) -> Result<PatchPlan> {
        let image_base = required.image_base();
        let sites = analyze_patch_sites(content, symbols, required)?;
        let (code_offset, code_cave_size) = find_text_tail_cave(
            content,
            self.image_size,
            symbols,
            image_base,
            required.get("_stext"),
            required.get("_etext"),
            bootstrap_spec.total_size,
            TEXT_PADDING_BYTE,
        )?;
        let code_address = image_base
            .checked_add(code_offset as u64)
            .context("bootstrap address overflow")?;
        let capsule_offset = align_up(self.image_size, 16);
        let mut original_content = content.to_vec();
        original_content.resize(self.image_size, 0);

        let mut patched_sites = Vec::with_capacity(3);
        for site in [
            sites.async_call,
            sites.strndup_call,
            sites.memblock_reserve_call,
        ] {
            patched_sites.push(RestoreSite::new(
                RestoreSiteKind::DirectCall,
                site.offset,
                get_slice(&original_content, site.offset, site.len)?,
            )?);
        }

        Ok(PatchPlan {
            capsule_offset,
            original_content,
            sites: patched_sites,
            caves: vec![RestoreCave::single_byte(
                code_offset,
                code_cave_size,
                TEXT_PADDING_BYTE,
            )?],
            code_offset,
            code_cave_size,
            code_address,
            init_code_offset: None,
            init_code_cave_size: None,
            init_code_address: None,
            async_synchronize_full_address: sites.async_call.target,
            strndup_user_address: sites.strndup_call.target,
            memblock_reserve_address: sites.memblock_reserve_call.target,
            extra_definitions: vec![
                (
                    "ksu_ext_memstart_addr",
                    required.get("memstart_addr").address,
                ),
                (
                    "ksu_ext_kimage_voffset",
                    required.get("kimage_voffset").address,
                ),
                ("ksu_page_offset", sites.page_offset),
            ],
        })
    }

    fn reserve_extension(&self, _required: &RequiredSymbols, capsule_end: usize) -> Result<usize> {
        capsule_end
            .checked_sub(self.image_size)
            .context("capsule did not extend the Image")
    }

    fn apply_and_repack(
        &self,
        mut image: Vec<u8>,
        plan: &PatchPlan,
        bootstrap: &LinkedBootstrap,
        capsule: &Capsule,
        abi: &GkiAbi,
        _reserve_extension: usize,
    ) -> Result<ContainerOutput> {
        let mut ranges = vec![(
            plan.code_offset,
            plan.code_offset + plan.code_cave_size,
            "code cave",
        )];
        for site in &plan.sites {
            let range = site.range()?;
            ranges.push((range.start, range.end, "patch site"));
        }
        check_non_overlapping(&ranges)?;

        get_slice_mut(&mut image, plan.code_offset, bootstrap.data.len())?
            .copy_from_slice(&bootstrap.data);
        let site_targets = [
            bootstrap.entry_address,
            bootstrap.strndup_adapter_address,
            bootstrap.reserve_wrapper_address,
        ];
        let image_base = plan.code_address - plan.code_offset as u64;
        for (site, target_address) in plan.sites.iter().zip(site_targets) {
            let offset = usize::try_from(site.offset)?;
            write_branch::<BlBranch>(&mut image, offset, image_base + site.offset, target_address)?;
        }

        image.resize(self.image_size, 0);
        image.resize(capsule.file_offset, 0);
        image.extend_from_slice(&capsule.data);
        ensure!(
            image.len() == capsule.image_size,
            "internal error: capsule length does not match new image_size"
        );
        write_u64(
            &mut image,
            ARM64_IMAGE_SIZE_OFFSET,
            capsule.image_size as u64,
        )?;

        let memblock_reserve_call = plan.sites[2].offset;
        let page_offset = plan
            .extra_definitions
            .iter()
            .find(|(key, _)| *key == "ksu_page_offset")
            .map_or(0, |(_, value)| *value);
        let details: ReportDetails = vec![
            (
                "Load ABI",
                format!(
                    "load_info={}{} storage={} hdr={} len={}",
                    abi.load_info_structure_size
                        .map_or_else(|| "unknown".to_owned(), |size| size.to_string()),
                    if abi.load_info_structure_size.is_some() {
                        " (BTF)"
                    } else {
                        " (built-in)"
                    },
                    abi.load_info_storage_size,
                    abi.load_info_hdr_offset,
                    abi.load_info_len_offset,
                ),
            ),
            (
                "Memblock patch",
                format!("offset 0x{memblock_reserve_call:x}"),
            ),
            ("PAGE_OFFSET", format!("0x{page_offset:x}")),
            ("Patched Image size", format!("0x{:x}", capsule.image_size)),
        ];
        Ok((image, details))
    }
}

/// Everything the arm64 link definitions are derived from.
#[cfg(test)]
pub struct BootstrapDefinitions<'a> {
    pub required: &'a RequiredSymbols,
    pub sites: &'a PatchSites,
    pub abi: &'a GkiAbi,
    pub capsule_file_offset: usize,
    pub capsule_data_len: usize,
    pub module_count: usize,
    pub capsule_args_offset: usize,
    pub capsule_args_size: usize,
    pub reserve_extension: usize,
    pub printk_address: u64,
}

/// The definitions the embedded arm64 bootstrap object is linked against.
#[cfg(test)]
pub fn bootstrap_definitions(context: &BootstrapDefinitions<'_>) -> BTreeMap<&'static str, u64> {
    let mut definitions = common_bootstrap_definitions(&CommonBootstrapParams {
        required: context.required,
        abi: context.abi,
        async_synchronize_full_address: context.sites.async_call.target,
        strndup_user_address: context.sites.strndup_call.target,
        memblock_reserve_address: context.sites.memblock_reserve_call.target,
        printk_address: context.printk_address,
        capsule_file_offset: context.capsule_file_offset,
        capsule_size: context.capsule_data_len,
        module_count: context.module_count,
        capsule_args_offset: context.capsule_args_offset,
        capsule_args_size: context.capsule_args_size,
        reserve_extension: context.reserve_extension,
    });
    definitions.insert(
        "ksu_ext_memstart_addr",
        context.required.get("memstart_addr").address,
    );
    definitions.insert(
        "ksu_ext_kimage_voffset",
        context.required.get("kimage_voffset").address,
    );
    definitions.insert("ksu_page_offset", context.sites.page_offset);
    definitions
}

// boot-patch-v2 orchestration.
// boot-patch-v2 orchestration.
// Focused format and analysis tests.

#[cfg(test)]
pub mod tests {
    use super::*;

    use crate::bootstrap::{
        BOOTSTRAP_ARM64_OBJECT, assert_definition_contract, bootstrap_printk_address,
    };
    use crate::btf::{KernelBtf, LoadInfoLayout, find_btf_candidates};
    use crate::elf::{EM_AARCH64, SHN_UNDEF, SHT_RELA};
    use crate::symbols::GKI_ABI;
    use crate::symbols::{
        KALLSYMS_ALIGNMENT, KALLSYMS_TOKEN_INDEX_SIZE, find_kallsyms_token_tables,
        validate_kallsyms_btf_boundaries,
    };

    fn bootstrap_test_definitions<'a>(
        object: &'a BootstrapObject<'a>,
        image_base: u64,
    ) -> BTreeMap<&'a str, u64> {
        let mut definitions = BTreeMap::new();
        for (index, symbol) in object
            .symbols
            .iter()
            .filter(|symbol| symbol.section_index == SHN_UNDEF && !symbol.name.is_empty())
            .enumerate()
        {
            let value = if symbol.name.starts_with("ksu_ext_") || symbol.name == "ksu_image_base" {
                image_base + 0x10_000 + index as u64 * 0x100
            } else {
                index as u64 + 1
            };
            definitions.insert(symbol.name.as_str(), value);
        }
        definitions
    }

    fn append_aligned(image: &mut [u8], position: &mut usize, data: &[u8]) -> usize {
        *position = align_up(*position, KALLSYMS_ALIGNMENT);
        let offset = *position;
        image[offset..offset + data.len()].copy_from_slice(data);
        *position += data.len();
        offset
    }

    fn build_test_btf(types: &[u8], strings: &[u8]) -> Vec<u8> {
        assert_ne!(strings, b"");
        let mut output = Vec::new();
        output.extend_from_slice(&0xeb9fu16.to_le_bytes());
        output.extend_from_slice(&[1, 0]);
        for value in [
            24u32,
            0,
            u32::try_from(types.len()).unwrap(),
            u32::try_from(types.len()).unwrap(),
            u32::try_from(strings.len()).unwrap(),
        ] {
            output.extend_from_slice(&value.to_le_bytes());
        }
        output.extend_from_slice(types);
        output.extend_from_slice(strings);
        output
    }

    fn minimal_test_btf() -> Vec<u8> {
        build_test_btf(&[], &[0])
    }

    fn unusable_load_info_test_btf() -> Vec<u8> {
        let mut types = Vec::new();
        types.extend_from_slice(&1u32.to_le_bytes());
        types.extend_from_slice(&(4u32 << 24).to_le_bytes());
        types.extend_from_slice(&8u32.to_le_bytes());
        build_test_btf(&types, b"\0load_info\0")
    }

    fn build_kallsyms_fixture_with_btf(
        layout: &str,
        btf_range: Option<(usize, usize)>,
    ) -> (Vec<u8>, u64) {
        build_kallsyms_fixture_with_btf_and_token(layout, btf_range, None)
    }

    fn build_kallsyms_fixture_with_btf_and_token(
        layout: &str,
        btf_range: Option<(usize, usize)>,
        first_token: Option<&[u8]>,
    ) -> (Vec<u8>, u64) {
        let base = 0xffff_ffc0_0800_0000;
        let image_size = 0x20_0000usize;
        let count = 2049usize;
        let mut entries = vec![
            (base, b'T', "_text".to_owned()),
            (base + 0x1000, b't', "load_module".to_owned()),
        ];
        let boundary_symbol_count = usize::from(btf_range.is_some()) * 2;
        for index in 0..count - 3 - boundary_symbol_count {
            entries.push((
                base + 0x2000 + index as u64 * 0x20,
                b't',
                format!("fixture_symbol_{index:04}"),
            ));
        }
        if let Some((btf_offset, btf_size)) = btf_range {
            let btf_end = btf_offset.checked_add(btf_size).unwrap();
            assert!(btf_end < image_size);
            assert!(base + btf_offset as u64 > entries.last().unwrap().0);
            entries.push((base + btf_offset as u64, b'R', "__start_BTF".to_owned()));
            entries.push((base + btf_end as u64, b'R', "__stop_BTF".to_owned()));
        }
        entries.push((base + image_size as u64, b'B', "_end".to_owned()));

        let mut token_table = Vec::new();
        let mut token_offsets = Vec::with_capacity(256);
        for value in 0u8..=u8::MAX {
            token_offsets.push(u16::try_from(token_table.len()).unwrap());
            if value == 0
                && let Some(token) = first_token
            {
                token_table.extend_from_slice(token);
            } else {
                token_table.push(if (0x20..=0x7e).contains(&value) {
                    value
                } else {
                    b'x'
                });
            }
            token_table.push(0);
        }
        let mut token_index = Vec::with_capacity(KALLSYMS_TOKEN_INDEX_SIZE);
        for offset in token_offsets {
            token_index.extend_from_slice(&offset.to_le_bytes());
        }

        let mut names = Vec::new();
        let mut markers = Vec::new();
        for (index, (_, kind, name)) in entries.iter().enumerate() {
            if index.is_multiple_of(256) {
                markers.push(u32::try_from(names.len()).unwrap());
            }
            let mut expanded = Vec::with_capacity(name.len() + 1);
            expanded.push(*kind);
            expanded.extend_from_slice(name.as_bytes());
            names.push(u8::try_from(expanded.len()).unwrap());
            names.extend_from_slice(&expanded);
        }
        let mut marker_bytes = Vec::new();
        for marker in markers {
            marker_bytes.extend_from_slice(&marker.to_le_bytes());
        }
        let mut offsets = Vec::new();
        for (address, _, _) in &entries {
            offsets.extend_from_slice(&u32::try_from(address - base).unwrap().to_le_bytes());
        }
        let sequences = (0..count * 3)
            .map(|index| u8::try_from(index % 251 + 1).unwrap())
            .collect::<Vec<_>>();

        let mut image = vec![0u8; image_size];
        write_u64(&mut image, ARM64_IMAGE_SIZE_OFFSET, image_size as u64).unwrap();
        image[ARM64_IMAGE_MAGIC_OFFSET..ARM64_IMAGE_MAGIC_OFFSET + 4]
            .copy_from_slice(ARM64_IMAGE_MAGIC);
        let mut position = 0x10000;
        match layout {
            "pre-6.4" => {
                append_aligned(&mut image, &mut position, &offsets);
                append_aligned(&mut image, &mut position, &base.to_le_bytes());
                append_aligned(
                    &mut image,
                    &mut position,
                    &u32::try_from(count).unwrap().to_le_bytes(),
                );
                append_aligned(&mut image, &mut position, &names);
                append_aligned(&mut image, &mut position, &marker_bytes);
                append_aligned(&mut image, &mut position, &sequences);
                append_aligned(&mut image, &mut position, &token_table);
                append_aligned(&mut image, &mut position, &token_index);
            }
            "6.4+" => {
                append_aligned(
                    &mut image,
                    &mut position,
                    &u32::try_from(count).unwrap().to_le_bytes(),
                );
                append_aligned(&mut image, &mut position, &names);
                append_aligned(&mut image, &mut position, &marker_bytes);
                append_aligned(&mut image, &mut position, &token_table);
                append_aligned(&mut image, &mut position, &token_index);
                append_aligned(&mut image, &mut position, &offsets);
                append_aligned(&mut image, &mut position, &base.to_le_bytes());
                append_aligned(&mut image, &mut position, &sequences);
            }
            _ => panic!("unknown fixture layout"),
        }
        (image, base)
    }

    fn build_kallsyms_fixture(layout: &str) -> (Vec<u8>, u64) {
        build_kallsyms_fixture_with_btf(layout, None)
    }

    #[test]
    fn arm64_image_size_uses_header_offset_0x10() {
        let mut image = vec![0u8; 64];
        image[ARM64_IMAGE_MAGIC_OFFSET..ARM64_IMAGE_MAGIC_OFFSET + 4]
            .copy_from_slice(ARM64_IMAGE_MAGIC);
        write_u64(&mut image, ARM64_IMAGE_SIZE_OFFSET, 0x20_0000).unwrap();
        write_u64(&mut image, 0x18, 0xa).unwrap();
        assert_eq!(parse_arm64_image_size(&image).unwrap(), 0x20_0000);
    }

    #[test]
    fn bl_round_trip_in_both_directions() {
        for (source, target) in [(0x1000, 0x2000), (0x4000, 0x1000)] {
            let instruction = encode_bl(source, target).unwrap();
            assert_eq!(decode_bl_target(instruction, source), Some(target));
        }
        assert!(encode_bl(0, 1 << 27).is_err());
    }

    #[test]
    fn page_offset_logical_immediate_decode() {
        assert_eq!(
            decode_orr_immediate(0xb259_6129),
            Some((0xffff_ff80_0000_0000, 9, 9))
        );
    }

    /// The embedded object and the definition table have to agree in both
    /// directions: a definition the assembly stopped using, or a symbol it
    /// started referencing without one, used to fail silently at boot.
    #[test]
    fn bootstrap_definitions_match_the_object() {
        let object = BootstrapObject::parse(BOOTSTRAP_ARM64_OBJECT, EM_AARCH64).unwrap();
        let required = RequiredSymbols::synthetic(REQUIRED_SYMBOLS);
        let call_site = |offset: usize, address: u64, target: u64| CallMatch {
            offset,
            address,
            len: BlBranch::LENGTH,
            target,
        };
        let sites = PatchSites {
            async_call: call_site(0x1000, 0xffff_ff80_0000_1000, 0xffff_ff80_0000_2000),
            strndup_call: call_site(0x1100, 0xffff_ff80_0000_1100, 0xffff_ff80_0000_2100),
            memblock_reserve_call: call_site(0x1200, 0xffff_ff80_0000_1200, 0xffff_ff80_0000_2200),
            page_offset: 0xffff_ff80_0000_0000,
        };
        let definitions = bootstrap_definitions(&BootstrapDefinitions {
            required: &required,
            sites: &sites,
            abi: &GKI_ABI,
            capsule_file_offset: 0x20_0000,
            capsule_data_len: 0x1000,
            module_count: 2,
            capsule_args_offset: 0x100,
            capsule_args_size: 0x20,
            reserve_extension: 0x1000,
            printk_address: required.optional("_printk").expect("synthetic").address,
        });
        assert_definition_contract("aarch64", &object, &definitions);
        assert_ne!(definitions["ksu_ext_printk"], 0);

        // `printk` is the one dependency the stub can live without: a kernel
        // that does not export it still has to link, because the logger branch
        // goes to a `ret` inside the cave instead.
        let required = RequiredSymbols::synthetic_without_optionals(REQUIRED_SYMBOLS);
        let code_address = 0xffff_ff80_0000_0000;
        let printk_address =
            bootstrap_printk_address(&required, &object, code_address, None).unwrap();
        let definitions = bootstrap_definitions(&BootstrapDefinitions {
            required: &required,
            sites: &sites,
            abi: &GKI_ABI,
            capsule_file_offset: 0x20_0000,
            capsule_data_len: 0x1000,
            module_count: 2,
            capsule_args_offset: 0x100,
            capsule_args_size: 0x20,
            reserve_extension: 0x1000,
            printk_address,
        });
        assert!(required.optional("_printk").is_none());
        assert_definition_contract("aarch64 without printk", &object, &definitions);
        // The synthetic definitions in this test all live just above
        // 0xffff_ff80_0000_0000, so the link has to happen there for the
        // branch ranges to be meaningful.
        object
            .link(code_address, &definitions, &ARM64_RELOCATOR)
            .expect("a kernel without printk has to stay injectable");
    }

    #[test]
    fn embedded_bootstrap_links_with_rust_relocator() {
        let image_base = 0xffff_ffc0_0800_0000;
        let object = BootstrapObject::parse(BOOTSTRAP_ARM64_OBJECT, EM_AARCH64).unwrap();
        let definitions = bootstrap_test_definitions(&object, image_base);
        let linked = object
            .link(image_base, &definitions, &ARM64_RELOCATOR)
            .unwrap();
        assert_eq!(linked.data.len(), object.image_size());
        assert_eq!(linked.entry_address, image_base);
        assert!(
            (image_base..image_base + linked.data.len() as u64)
                .contains(&linked.reserve_wrapper_address)
        );
        assert!(
            (image_base..image_base + linked.data.len() as u64)
                .contains(&linked.strndup_adapter_address)
        );
        assert_eq!(read_u32(&linked.data, 0).unwrap(), 0xd503_245f);
    }

    #[test]
    fn embedded_bootstrap_rejects_unknown_relocation() {
        let mut data = BOOTSTRAP_ARM64_OBJECT.to_vec();
        let relocation_info_offset = {
            let object = BootstrapObject::parse(&data, EM_AARCH64).unwrap();
            object
                .sections
                .iter()
                .find(|section| section.section_type == SHT_RELA)
                .unwrap()
                .offset
                + 8
        };
        let info = read_u64(&data, relocation_info_offset).unwrap();
        write_u64(
            &mut data,
            relocation_info_offset,
            (info & !u64::from(u32::MAX)) | 0xffff,
        )
        .unwrap();
        let object = BootstrapObject::parse(&data, EM_AARCH64).unwrap();
        let image_base = 0xffff_ffc0_0800_0000;
        let definitions = bootstrap_test_definitions(&object, image_base);
        let error = object
            .link(image_base, &definitions, &ARM64_RELOCATOR)
            .unwrap_err();
        assert!(error.to_string().contains("unsupported AArch64"));
    }

    #[test]
    fn memblock_kernel_reservation_semantic_match() {
        let base = 0xffff_ffc0_0800_0000;
        let caller = MapSymbol {
            address: base + 0x20,
            name: "arm64_memblock_init".to_owned(),
        };
        let target = MapSymbol {
            address: base + 0x180,
            name: "memblock_reserve".to_owned(),
        };
        let symbols = SymbolMap::new(vec![caller.clone(), target.clone()]).unwrap();
        let mut image = vec![0u8; 0x200];
        let call_offset = 0x60;
        write_u32(
            &mut image,
            call_offset - 8,
            0xcb00_0000 | (3 << 16) | (2 << 5) | 1,
        )
        .unwrap();
        write_u32(
            &mut image,
            call_offset - 4,
            0xcb00_0000 | (4 << 16) | (3 << 5),
        )
        .unwrap();
        write_u32(
            &mut image,
            call_offset,
            encode_bl(base + call_offset as u64, target.address).unwrap(),
        )
        .unwrap();
        let call = find_kernel_image_memblock_reserve_call(
            &image,
            &symbols,
            base,
            &caller,
            &HashSet::from([target.address]),
            0x100,
        )
        .unwrap();
        assert_eq!(call.offset, call_offset);
    }

    #[test]
    fn recovers_pre_6_4_kallsyms() {
        let (image, base) = build_kallsyms_fixture("pre-6.4");
        let recovered = recover_arm64_kernel_metadata(&image).unwrap();
        assert!(recovered.btf.is_none());
        let recovered = recovered.kallsyms;
        assert_eq!(recovered.layout, "pre-6.4");
        assert_eq!(recovered.count, 2049);
        assert_eq!(recovered.symbols.resolve("_text").unwrap().address, base);
        assert_eq!(
            recovered
                .symbols
                .resolve("fixture_symbol_1024")
                .unwrap()
                .address,
            base + 0x2000 + 1024 * 0x20
        );
    }

    #[test]
    fn recovers_6_4_plus_kallsyms() {
        let (image, base) = build_kallsyms_fixture("6.4+");
        let recovered = recover_arm64_kernel_metadata(&image).unwrap();
        assert!(recovered.btf.is_none());
        let recovered = recovered.kallsyms;
        assert_eq!(recovered.layout, "6.4+");
        assert_eq!(recovered.count, 2049);
        assert_eq!(recovered.symbols.resolve("_text").unwrap().address, base);
        assert_eq!(
            recovered
                .symbols
                .resolve("fixture_symbol_1024")
                .unwrap()
                .address,
            base + 0x2000 + 1024 * 0x20
        );
    }

    #[test]
    fn recovers_kallsyms_with_empty_tokens() {
        for layout in ["pre-6.4", "6.4+"] {
            let (image, base) = build_kallsyms_fixture_with_btf_and_token(layout, None, Some(&[]));
            let recovered = recover_arm64_kernel_metadata(&image).unwrap();
            assert_eq!(
                recovered.kallsyms.symbols.resolve("_text").unwrap().address,
                base
            );
            assert_eq!(recovered.kallsyms.count, 2049);
        }
    }

    #[test]
    fn recovers_kallsyms_with_long_tokens() {
        for length in [257, 512] {
            let token = vec![b'a'; length];
            let (image, base) =
                build_kallsyms_fixture_with_btf_and_token("pre-6.4", None, Some(&token));
            let recovered = recover_arm64_kernel_metadata(&image).unwrap();
            assert_eq!(
                recovered.kallsyms.symbols.resolve("_text").unwrap().address,
                base
            );
            assert_eq!(recovered.kallsyms.count, 2049);
        }
    }

    #[test]
    fn rejects_kallsyms_with_oversized_tokens() {
        let token = vec![b'a'; 513];
        let (image, _) = build_kallsyms_fixture_with_btf_and_token("pre-6.4", None, Some(&token));
        assert!(recover_arm64_kernel_metadata(&image).is_err());
    }

    #[test]
    fn rejects_kallsyms_with_non_ascii_tokens() {
        let (image, _) = build_kallsyms_fixture_with_btf_and_token("pre-6.4", None, Some(&[0x80]));
        assert!(recover_arm64_kernel_metadata(&image).is_err());
    }

    #[test]
    fn rejects_kallsyms_with_incorrect_token_index() {
        let (mut image, _) = build_kallsyms_fixture_with_btf_and_token("pre-6.4", None, Some(&[]));
        let token_index = find_kallsyms_token_tables(&image)[0].2;
        image[token_index..token_index + 2].copy_from_slice(&1_u16.to_le_bytes());
        assert!(recover_arm64_kernel_metadata(&image).is_err());
    }

    #[test]
    fn selects_vmlinux_btf_by_kallsyms_boundaries() {
        let unrelated_btf = unusable_load_info_test_btf();
        let kernel_btf = minimal_test_btf();
        let unrelated_offset = 0x17_0000usize;
        let kernel_offset = 0x18_0000usize;
        let (mut image, _) =
            build_kallsyms_fixture_with_btf("6.4+", Some((kernel_offset, kernel_btf.len())));
        image[unrelated_offset..unrelated_offset + unrelated_btf.len()]
            .copy_from_slice(&unrelated_btf);
        image[kernel_offset..kernel_offset + kernel_btf.len()].copy_from_slice(&kernel_btf);

        assert_eq!(find_btf_candidates(&image).len(), 2);
        let recovered = recover_arm64_kernel_metadata(&image).unwrap();
        let selected = recovered.btf.unwrap();
        assert_eq!(selected.file_offset, kernel_offset);
        assert_eq!(selected.size, kernel_btf.len());
    }

    #[test]
    fn ignores_unmatched_embedded_btf() {
        let unrelated_btf = unusable_load_info_test_btf();
        let unrelated_offset = 0x17_0000usize;
        let (mut image, _) = build_kallsyms_fixture("6.4+");
        image[unrelated_offset..unrelated_offset + unrelated_btf.len()]
            .copy_from_slice(&unrelated_btf);

        assert_eq!(find_btf_candidates(&image).len(), 1);
        let recovered = recover_arm64_kernel_metadata(&image).unwrap();
        assert!(recovered.btf.is_none());
    }

    #[test]
    fn validates_btf_boundaries_against_kallsyms() {
        let base = 0xffff_ffc0_0800_0000;
        let btf = KernelBtf {
            file_offset: 0x1234,
            size: 0x5678,
            type_count: 1,
            load_info: None,
            ..Default::default()
        };
        let symbols = SymbolMap::new(vec![
            MapSymbol {
                address: base,
                name: "_text".to_owned(),
            },
            MapSymbol {
                address: base + btf.file_offset as u64,
                name: "__start_BTF".to_owned(),
            },
            MapSymbol {
                address: base + (btf.file_offset + btf.size) as u64,
                name: "__stop_BTF".to_owned(),
            },
        ])
        .unwrap();
        let layout = IdentityLayout::new(0x1_0000);
        validate_kallsyms_btf_boundaries(&layout, &symbols, btf.file_offset, btf.size).unwrap();

        let mismatched = KernelBtf {
            size: btf.size + 1,
            ..btf
        };
        assert!(
            validate_kallsyms_btf_boundaries(
                &layout,
                &symbols,
                mismatched.file_offset,
                mismatched.size
            )
            .is_err()
        );
    }

    #[test]
    fn btf_overlays_load_info_abi_with_aligned_storage() {
        let current = KernelBtf {
            file_offset: 0,
            size: 1,
            type_count: 1,
            load_info: Some(LoadInfoLayout {
                structure_size: 136,
                hdr_offset: 16,
                len_offset: 24,
            }),
            ..Default::default()
        };
        let current_abi = GKI_ABI.apply_btf(&current).unwrap();
        assert_eq!(current_abi.load_info_storage_size, 256);

        let btf = KernelBtf {
            file_offset: 0,
            size: 1,
            type_count: 1,
            load_info: Some(LoadInfoLayout {
                structure_size: 264,
                hdr_offset: 24,
                len_offset: 32,
            }),
            ..Default::default()
        };
        let abi = GKI_ABI.apply_btf(&btf).unwrap();
        assert_eq!(abi.load_info_structure_size, Some(264));
        assert_eq!(abi.load_info_storage_size, 272);
        assert_eq!(abi.load_info_hdr_offset, 24);
        assert_eq!(abi.load_info_len_offset, 32);
    }
}
