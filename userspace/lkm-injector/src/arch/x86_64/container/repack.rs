#![allow(clippy::too_many_arguments)]

use anyhow::{Context, Result, bail, ensure};

use super::codec::pad_payload_exact;
use super::stub::{
    ReferenceKind, analyze_stub_head, extract_stub_end_from_immediates, find_stub_lengths,
    finish_stub_cfg,
};
use super::{
    BzImageHeader, INIT_SIZE_OFFSET, PAYLOAD_LENGTH_OFFSET, PayloadFormat, SYSSIZE_OFFSET,
};
use crate::arch::x86_64::layout::X86_PAGE_SIZE;
use crate::bytes::{align_up, get_slice_mut, read_i32, read_u16, read_u32, write_u32};

/// Margin the kernel reserves for in-place decompression; see the long comment
/// in `arch/x86/boot/header.S` (`extra_bytes = (uncompressed >> 8) + 131072`).
pub const INIT_SIZE_MARGIN_SHIFT: usize = 8;
pub const INIT_SIZE_MARGIN_FIXED: usize = 128 * 1024;

/// Round `value` up to the next multiple of `alignment`.
pub const fn align_up_signed(value: i64, alignment: i64) -> i64 {
    let remainder = value.rem_euclid(alignment);
    if remainder == 0 {
        value
    } else {
        value + (alignment - remainder)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CrcMode {
    /// Linux `arch/x86/boot/tools/build.c` raw CRC-32 (0xffffffff seed, no final invert).
    BuildC,
    /// Standard IEEE CRC-32 (with final 0xffffffff invert).
    Ieee,
}

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = flate2::Crc::new();
    crc.update(data);
    crc.sum()
}

/// Detect whether the input `bzImage` carries a verified 4-byte CRC-32 trailer.
/// Non-standard images or test fixtures without a matching CRC-32 return `None`
/// so their trailing bytes are preserved untouched.
fn detect_bzimage_crc(original: &[u8], header: &BzImageHeader) -> Option<CrcMode> {
    let min_len = header
        .payload_start()
        .checked_add(header.payload_length)?
        .checked_add(4)?;
    if original.len() < min_len {
        return None;
    }
    let body_len = original.len() - 4;
    let stored = read_u32(original, body_len).ok()?;
    let ieee = crc32_ieee(&original[..body_len]);
    if stored == !ieee {
        Some(CrcMode::BuildC)
    } else if stored == ieee {
        Some(CrcMode::Ieee)
    } else {
        None
    }
}

fn update_bzimage_crc(image: &mut [u8], mode: CrcMode) -> Result<()> {
    let body_len = image
        .len()
        .checked_sub(4)
        .context("bzImage too small for CRC-32 trailer")?;
    let ieee = crc32_ieee(&image[..body_len]);
    let updated = match mode {
        CrcMode::BuildC => !ieee,
        CrcMode::Ieee => ieee,
    };
    write_u32(image, body_len, updated)
}

/// Update `CONFIG_EFI_STUB` PE/COFF header sizes when `cfg-relocate` shifts
/// the protected-mode blob length.
fn update_efi_pe_header(
    image: &mut [u8],
    setup_size: usize,
    old_file_len: usize,
    shift: i64,
    new_init_size: usize,
) -> Result<()> {
    if image.len() < 0x40 || &image[0..2] != b"MZ" {
        return Ok(());
    }
    let e_lfanew = usize::try_from(read_u32(image, 0x3c)?)?;
    if e_lfanew.checked_add(24).is_none_or(|end| end > setup_size)
        || image.get(e_lfanew..e_lfanew + 4) != Some(b"PE\0\0".as_slice())
    {
        return Ok(());
    }

    let num_sections = usize::from(read_u16(image, e_lfanew + 6)?);
    let opt_size = usize::from(read_u16(image, e_lfanew + 20)?);
    let opt_off = e_lfanew + 24;
    let sec_table_off = opt_off
        .checked_add(opt_size)
        .context("PE optional header overflow")?;
    let sec_table_end = sec_table_off
        .checked_add(num_sections.saturating_mul(40))
        .context("PE section table overflow")?;
    if opt_size < 64 || sec_table_end > setup_size {
        log::warn!("x86-64 bzImage has malformed EFI PE header bounds; skipping PE update");
        return Ok(());
    }

    let pe_magic = read_u16(image, opt_off)?;
    if pe_magic != 0x020b && pe_magic != 0x010b {
        log::warn!(
            "x86-64 bzImage has unsupported PE optional magic 0x{pe_magic:04x}; skipping PE update"
        );
        return Ok(());
    }
    let sec_align = usize::try_from(read_u32(image, opt_off + 32)?)?;
    let file_align = usize::try_from(read_u32(image, opt_off + 36)?)?;
    if !sec_align.is_power_of_two() || !file_align.is_power_of_two() {
        log::warn!("x86-64 bzImage has non-power-of-two PE alignments; skipping PE update");
        return Ok(());
    }

    // Locate the single file-backed PE section covering the protected-mode blob.
    let mut payload_sections = Vec::new();
    for idx in 0..num_sections {
        let sh_off = sec_table_off + idx * 40;
        let virt_size = read_u32(image, sh_off + 8)?;
        let virt_addr = read_u32(image, sh_off + 12)?;
        let raw_size = read_u32(image, sh_off + 16)?;
        let raw_ptr = read_u32(image, sh_off + 20)?;
        let raw_end = usize::try_from(raw_ptr)?.checked_add(usize::try_from(raw_size)?);
        if usize::try_from(raw_ptr)? >= setup_size
            && raw_size > 0
            && raw_end.is_some_and(|end| end <= old_file_len && end + 16 >= old_file_len)
        {
            payload_sections.push((idx, sh_off, virt_size, virt_addr, raw_size, raw_ptr));
        }
    }
    if payload_sections.len() != 1 {
        log::warn!(
            "x86-64 bzImage EFI PE layout has {} payload sections; skipping PE header update",
            payload_sections.len()
        );
        return Ok(());
    }
    let (target_idx, target_sh_off, target_vsize, target_va, target_rsize, target_rptr) =
        payload_sections[0];

    let Some(new_rsize_i64) = i64::from(target_rsize).checked_add(shift) else {
        return Ok(());
    };
    let Some(new_vsize_i64) = i64::from(target_vsize).checked_add(shift) else {
        return Ok(());
    };
    let (Ok(new_rsize), Ok(new_vsize)) =
        (u32::try_from(new_rsize_i64), u32::try_from(new_vsize_i64))
    else {
        log::warn!("x86-64 bzImage EFI PE section size overflow; skipping PE header update");
        return Ok(());
    };

    let new_sec_va_end = align_up(
        usize::try_from(target_va)? + usize::try_from(new_vsize)?,
        sec_align,
    );
    for idx in 0..num_sections {
        if idx == target_idx {
            continue;
        }
        let sh_off = sec_table_off + idx * 40;
        let other_va = read_u32(image, sh_off + 12)?;
        let other_rsize = read_u32(image, sh_off + 16)?;
        let other_rptr = read_u32(image, sh_off + 20)?;
        if other_rsize > 0 && other_rptr > target_rptr {
            log::warn!(
                "x86-64 bzImage EFI PE has file-backed section {idx} after payload; skipping PE header update"
            );
            return Ok(());
        }
        if other_va >= target_va && usize::try_from(other_va)? < new_sec_va_end {
            log::warn!(
                "x86-64 bzImage EFI PE section {idx} overlaps resized payload VA; skipping PE header update"
            );
            return Ok(());
        }
    }

    write_u32(image, target_sh_off + 8, new_vsize)?;
    write_u32(image, target_sh_off + 16, new_rsize)?;

    let old_size_of_code = i64::from(read_u32(image, opt_off + 4)?);
    if let Ok(new_size_of_code) = u32::try_from(old_size_of_code + shift) {
        write_u32(image, opt_off + 4, new_size_of_code)?;
    }

    let old_size_of_image = i64::from(read_u32(image, opt_off + 56)?);
    let shifted_image_size = usize::try_from(old_size_of_image + shift).unwrap_or(new_sec_va_end);
    let init_image_size = align_up(
        usize::try_from(target_va)?.saturating_add(new_init_size),
        sec_align,
    );
    let new_size_of_image = align_up(
        new_sec_va_end.max(shifted_image_size).max(init_image_size),
        sec_align,
    );
    write_u32(image, opt_off + 56, u32::try_from(new_size_of_image)?)?;
    Ok(())
}

pub struct BzImageBuildRequest<'a> {
    pub original: &'a [u8],
    pub header: &'a BzImageHeader,
    pub format: PayloadFormat,
    pub old_content_length: usize,
    pub new_content: &'a [u8],
    pub new_payload: &'a [u8],
    pub old_tail_padding: usize,
    pub restore_target: Option<(usize, usize)>,
}

/// Rebuild the `bzImage` with Zero-Shift Fast Path when the payload fits in
/// place, or `yaxpeax-x86` CFG relocation when the tail shifts.
pub fn build_bz_image_with_request(
    req: &BzImageBuildRequest<'_>,
) -> Result<(Vec<u8>, &'static str)> {
    let BzImageBuildRequest {
        original,
        header,
        format,
        old_content_length,
        new_content,
        new_payload,
        old_tail_padding,
        restore_target,
    } = *req;
    let blob = header.blob(original);
    let payload_offset = header.payload_offset;
    let old_payload_length = header.payload_length;
    let old_tail_start = payload_offset
        .checked_add(old_payload_length)
        .and_then(|v| v.checked_add(old_tail_padding))
        .context("bzImage tail offset overflow")?;
    ensure!(
        old_tail_start <= blob.len(),
        "bzImage tail is outside the blob"
    );

    // Walk the stub head once so `zero-shift` skips tail decoding and
    // `cfg-relocate` reuses the head CFG pass without decoding it twice.
    let head_cfg = analyze_stub_head(blob, payload_offset, old_tail_start);
    let stub_end = extract_stub_end_from_immediates(blob, &head_cfg.stub_end_immediates)?;
    let tail_and_bss = stub_end
        .checked_sub(old_tail_start)
        .context("compressed stub _end precedes payload tail")?;
    let lengths_position =
        find_stub_lengths(blob, payload_offset, old_payload_length, old_content_length)?;
    let crc_mode = detect_bzimage_crc(original, header);

    let minimum_init_for = |shift: i64, padding: usize| -> Result<usize> {
        let new_stub_end = usize::try_from(i64::try_from(stub_end)? + shift)
            .context("relocated stub _end is negative")?;
        let margin = (new_content.len() >> INIT_SIZE_MARGIN_SHIFT) + INIT_SIZE_MARGIN_FIXED;
        let decompressed_bound = new_content
            .len()
            .checked_add(margin)
            .and_then(|v| v.checked_add(tail_and_bss))
            .and_then(|v| v.checked_add(padding))
            .context("init_size overflow")?;
        Ok(align_up(
            decompressed_bound.max(new_stub_end),
            X86_PAGE_SIZE as usize,
        ))
    };

    // --- Fast Path: Zero-Shift (shift == 0) ---------------------------------
    let can_zero_shift_inplace = if let Some((orig_payload_len, _)) = restore_target {
        old_tail_padding == 0
            && old_payload_length == orig_payload_len
            && new_payload.len() <= old_payload_length
    } else {
        new_payload.len() <= old_payload_length
    };
    if can_zero_shift_inplace
        && let Some(padded_payload) =
            pad_payload_exact(format, new_content, new_payload, old_payload_length)?
    {
        let mut new_blob = blob.to_vec();
        get_slice_mut(&mut new_blob, payload_offset, old_payload_length)?
            .copy_from_slice(&padded_payload);
        write_u32(
            &mut new_blob,
            lengths_position + 4,
            u32::try_from(new_content.len())?,
        )?;

        let mut image = original.to_vec();
        image.truncate(header.setup_size);
        image.extend_from_slice(&new_blob);

        let minimum_init_size = minimum_init_for(0, 0)?;
        let init_floor = restore_target.map_or(header.init_size, |(_, orig)| orig);
        let new_init_size = init_floor.max(minimum_init_size);
        if new_init_size != header.init_size {
            write_u32(&mut image, INIT_SIZE_OFFSET, u32::try_from(new_init_size)?)?;
        }
        if let Some(mode) = crc_mode {
            update_bzimage_crc(&mut image, mode)?;
        }
        return Ok((image, "zero-shift"));
    }

    // Re-patch slack fast path when tail_padding already accommodates growth.
    if restore_target.is_none()
        && old_tail_padding > 0
        && new_payload.len() > old_payload_length
        && new_payload.len() <= old_payload_length + old_tail_padding
    {
        let mut new_blob = blob.to_vec();
        get_slice_mut(&mut new_blob, payload_offset, new_payload.len())?
            .copy_from_slice(new_payload);
        new_blob[payload_offset + new_payload.len()..old_tail_start].fill(0);
        write_u32(
            &mut new_blob,
            lengths_position,
            u32::try_from(new_payload.len())?,
        )?;
        write_u32(
            &mut new_blob,
            lengths_position + 4,
            u32::try_from(new_content.len())?,
        )?;

        let mut image = original.to_vec();
        image.truncate(header.setup_size);
        image.extend_from_slice(&new_blob);
        write_u32(
            &mut image,
            PAYLOAD_LENGTH_OFFSET,
            u32::try_from(new_payload.len())?,
        )?;
        let minimum_init_size = minimum_init_for(0, 0)?;
        let new_init_size = header.init_size.max(minimum_init_size);
        if new_init_size != header.init_size {
            write_u32(&mut image, INIT_SIZE_OFFSET, u32::try_from(new_init_size)?)?;
        }
        if let Some(mode) = crc_mode {
            update_bzimage_crc(&mut image, mode)?;
        }
        return Ok((image, "zero-shift"));
    }

    // --- Fallback Path: yaxpeax-x86 CFG deterministic relocation ------------
    // On restore, try padding the recompressed payload back to the original
    // payload length so the tail lands at its exact original offset with 0 padding.
    let padded_restore = if let Some((orig_payload_len, _)) = restore_target
        && new_payload.len() <= orig_payload_len
    {
        pad_payload_exact(format, new_content, new_payload, orig_payload_len)?
    } else {
        None
    };
    let effective_payload = padded_restore.as_deref().unwrap_or(new_payload);

    let old_tail_slot = old_payload_length
        .checked_add(old_tail_padding)
        .context("old tail slot overflow")?;
    let delta = i64::try_from(effective_payload.len()).context("payload length overflow")?
        - i64::try_from(old_tail_slot).context("old tail length overflow")?;
    let shift = align_up_signed(delta, i64::try_from(X86_PAGE_SIZE)?);
    let padding = usize::try_from(shift - delta).context("stub padding overflow")?;

    let analysis = finish_stub_cfg(blob, payload_offset, old_tail_start, stub_end, head_cfg)?;
    let copy_count_position = analysis
        .copy_count_position
        .context("cannot uniquely locate compressed stub copy count via CFG")?;
    ensure!(
        copy_count_position < payload_offset,
        "compressed stub copy loop is not in the stub head"
    );
    let copy_count = read_u32(blob, copy_count_position)?;
    ensure!(
        !analysis.stub_end_immediates.is_empty(),
        "cannot recover the compressed stub's _end"
    );

    let mut new_blob = Vec::with_capacity(
        blob.len()
            .saturating_sub(old_tail_padding)
            .saturating_add(effective_payload.len())
            .saturating_add(padding),
    );
    new_blob.extend_from_slice(&blob[..payload_offset]);
    new_blob.extend_from_slice(effective_payload);
    new_blob.resize(new_blob.len() + padding, 0);
    new_blob.extend_from_slice(&blob[old_tail_start..]);

    let map_offset = |position: usize| -> Result<usize> {
        let pos_i64 = i64::try_from(position).context("stub offset overflow")?;
        let mapped = if position < payload_offset {
            pos_i64
        } else if position >= old_tail_start {
            pos_i64 + shift
        } else {
            bail!("reference inside the compressed payload or tail padding");
        };
        usize::try_from(mapped).context("relocated stub offset does not fit this host")
    };

    for reference in analysis.references {
        let new_position = map_offset(reference.position)?;
        let adjustment = if reference.target_in_tail {
            shift
        } else {
            -shift
        };
        match reference.kind {
            ReferenceKind::RipRelative | ReferenceKind::RelativeBranch => {
                let displacement = i64::from(read_i32(blob, reference.position)?);
                let updated = i32::try_from(displacement + adjustment)
                    .context("relocated displacement is out of range")?;
                write_u32(&mut new_blob, new_position, updated as u32)?;
            }
            ReferenceKind::BaseRelative => {
                let value = u64::from(read_u32(blob, reference.position)?);
                let adjusted = i128::from(value) + i128::from(adjustment);
                write_u32(
                    &mut new_blob,
                    new_position,
                    u32::try_from(adjusted).context("stub offset overflow")?,
                )?;
            }
        }
    }

    let new_copy_count = i64::from(copy_count) + shift;
    ensure!(
        new_copy_count >= 0,
        "relocated stub copy length is negative"
    );
    let new_copy_count = ((new_copy_count + 7) / 8) * 8;
    write_u32(
        &mut new_blob,
        copy_count_position,
        u32::try_from(new_copy_count)?,
    )?;

    for position in analysis.stub_end_immediates {
        let value = i64::from(read_i32(blob, position)?);
        let updated = i32::try_from(value + shift).context("stub _end is out of range")?;
        write_u32(&mut new_blob, position, updated as u32)?;
    }

    let new_lengths_position = map_offset(lengths_position)?;
    write_u32(
        &mut new_blob,
        new_lengths_position,
        u32::try_from(effective_payload.len())?,
    )?;
    write_u32(
        &mut new_blob,
        new_lengths_position + 4,
        u32::try_from(new_content.len())?,
    )?;

    let mut image = original.to_vec();
    image.truncate(header.setup_size);
    image.extend_from_slice(&new_blob);

    write_u32(
        &mut image,
        PAYLOAD_LENGTH_OFFSET,
        u32::try_from(effective_payload.len())?,
    )?;
    let new_syssize = new_blob.len().div_ceil(16);
    write_u32(&mut image, SYSSIZE_OFFSET, u32::try_from(new_syssize)?)?;
    let minimum_init_size = minimum_init_for(shift, padding)?;
    let init_floor = restore_target.map_or(header.init_size, |(_, orig)| orig);
    let new_init_size = init_floor.max(minimum_init_size);
    write_u32(&mut image, INIT_SIZE_OFFSET, u32::try_from(new_init_size)?)?;
    if shift != 0 {
        update_efi_pe_header(
            &mut image,
            header.setup_size,
            original.len(),
            shift,
            new_init_size,
        )?;
    }
    if let Some(mode) = crc_mode {
        update_bzimage_crc(&mut image, mode)?;
    }
    let _ = header.version;
    Ok((image, "cfg-relocate"))
}

#[cfg(test)]
#[allow(dead_code)]
pub fn build_bz_image(
    original: &[u8],
    header: &BzImageHeader,
    format: PayloadFormat,
    old_content_length: usize,
    new_payload: &[u8],
    new_content: &[u8],
) -> Result<(Vec<u8>, &'static str)> {
    build_bz_image_with_request(&BzImageBuildRequest {
        original,
        header,
        format,
        old_content_length,
        new_content,
        new_payload,
        old_tail_padding: 0,
        restore_target: None,
    })
}

// --- injection -------------------------------------------------------------
