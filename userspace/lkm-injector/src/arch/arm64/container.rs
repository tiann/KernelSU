#![allow(clippy::similar_names)]

use std::sync::atomic::AtomicBool;

use anyhow::{Context, Result, bail, ensure};

use crate::arch::{ContainerOutput, ContainerSession, PreparedImage};
use crate::bytes::{read_u32, read_u64};
use crate::payload::restore_record::RestoreRecord;

use super::backend::Arm64Target;
use super::layout::IdentityLayout;

pub const ARM64_HEADER_MIN_LEN: usize = 64;
pub const ARM64_IMAGE_MAGIC_OFFSET: usize = 0x38;
pub const ARM64_IMAGE_MAGIC: &[u8; 4] = b"ARM\x64";
pub const ARM64_IMAGE_SIZE_OFFSET: usize = 0x10;

pub(crate) const FDT_MAGIC_BE: [u8; 4] = [0xd0, 0x0d, 0xfe, 0xed];
pub(crate) const FDT_MAGIC_LE: [u8; 4] = [0xed, 0xfe, 0x0d, 0xd0];

/// Whether `data` carries the ARM64 `Image` header, i.e. whether it is an
/// uncompressed arm64 kernel rather than an Android boot image.
pub fn is_arm64_image(data: &[u8]) -> bool {
    data.len() >= ARM64_IMAGE_MAGIC_OFFSET + ARM64_IMAGE_MAGIC.len()
        && &data[ARM64_IMAGE_MAGIC_OFFSET..ARM64_IMAGE_MAGIC_OFFSET + ARM64_IMAGE_MAGIC.len()]
            == ARM64_IMAGE_MAGIC
}

pub fn parse_arm64_image_size(image: &[u8]) -> Result<usize> {
    ensure!(
        image.len() >= ARM64_HEADER_MIN_LEN,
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

fn read_uleb128(data: &[u8], cursor: &mut usize) -> Result<u64> {
    let mut result = 0u64;
    let mut shift = 0u32;
    for _ in 0..10 {
        let byte = *data
            .get(*cursor)
            .context("truncated ULEB128 in .eh_frame")?;
        *cursor += 1;
        let low = u64::from(byte & 0x7f);
        if shift == 63 && low > 1 {
            bail!("ULEB128 overflow in .eh_frame");
        }
        result |= low << shift;
        if byte & 0x80 == 0 {
            return Ok(result);
        }
        shift += 7;
    }
    bail!("ULEB128 exceeds 64 bits in .eh_frame");
}

fn read_sleb128(data: &[u8], cursor: &mut usize) -> Result<i64> {
    let mut result = 0u64;
    let mut shift = 0u32;
    for _ in 0..10 {
        let byte = *data
            .get(*cursor)
            .context("truncated SLEB128 in .eh_frame")?;
        *cursor += 1;
        let low = u64::from(byte & 0x7f);
        if shift == 63 {
            let valid = (byte & 0x80 == 0) && (byte == 0x00 || byte == 0x7f);
            ensure!(valid, "SLEB128 overflow in .eh_frame");
        }
        result |= low << shift;
        shift += 7;
        if byte & 0x80 == 0 {
            if shift < 64 && (byte & 0x40) != 0 {
                result |= !0u64 << shift;
            }
            return Ok(i64::from_le_bytes(result.to_le_bytes()));
        }
    }
    bail!("SLEB128 exceeds 64 bits in .eh_frame");
}

fn parse_eh_frame_cie(body: &[u8]) -> Result<()> {
    let mut cursor = 4usize;
    let version = *body
        .get(cursor)
        .context("truncated .eh_frame CIE version")?;
    cursor += 1;
    ensure!(
        matches!(version, 1 | 3 | 4),
        "unsupported .eh_frame CIE version {version}"
    );

    let aug_tail = body
        .get(cursor..)
        .context("truncated .eh_frame CIE augmentation")?;
    let nul_rel = aug_tail
        .iter()
        .position(|&byte| byte == 0)
        .context("unterminated .eh_frame CIE augmentation")?;
    let aug = &aug_tail[..nul_rel];
    ensure!(
        aug.iter().all(|&byte| (0x20..=0x7e).contains(&byte)),
        "non-printable ASCII in .eh_frame CIE augmentation"
    );
    cursor = cursor
        .checked_add(nul_rel + 1)
        .context(".eh_frame CIE augmentation offset overflow")?;

    let _code_alignment_factor = read_uleb128(body, &mut cursor)?;
    let _data_alignment_factor = read_sleb128(body, &mut cursor)?;
    if version == 1 {
        ensure!(
            cursor < body.len(),
            "truncated .eh_frame CIE return_address_register"
        );
        cursor += 1;
    } else {
        let _return_address_register = read_uleb128(body, &mut cursor)?;
    }

    if aug.starts_with(b"z") {
        let aug_len = read_uleb128(body, &mut cursor)?;
        let aug_len =
            usize::try_from(aug_len).context(".eh_frame CIE augmentation length does not fit")?;
        let aug_end = cursor
            .checked_add(aug_len)
            .context(".eh_frame CIE augmentation length overflow")?;
        ensure!(
            aug_end <= body.len(),
            ".eh_frame CIE augmentation data exceeds record bounds"
        );
    }
    Ok(())
}

fn parse_eh_frame_tail(tail: &[u8]) -> Result<()> {
    let mut cie_offsets: Vec<usize> = Vec::new();
    let mut fde_count: usize = 0;
    let mut pos: usize = 0;

    while pos < tail.len() {
        ensure!(
            pos.checked_add(4).is_some_and(|end| end <= tail.len()),
            "truncated .eh_frame record length at tail offset 0x{pos:x}"
        );
        let length = read_u32(tail, pos)?;
        if length == 0 {
            let rem_start = pos
                .checked_add(4)
                .context(".eh_frame terminator offset overflow")?;
            ensure!(
                tail[rem_start..].iter().all(|&byte| byte == 0),
                "non-zero bytes after .eh_frame zero terminator at tail offset 0x{pos:x}"
            );
            break;
        }
        ensure!(
            length != 0xffff_ffff,
            "64-bit DWARF .eh_frame at tail offset 0x{pos:x} is unsupported"
        );
        ensure!(
            length >= 4,
            "invalid .eh_frame record length {length} at tail offset 0x{pos:x}"
        );

        let rec_len = usize::try_from(length).context(".eh_frame record length does not fit")?;
        let body_start = pos
            .checked_add(4)
            .context(".eh_frame record body offset overflow")?;
        let rec_end = body_start
            .checked_add(rec_len)
            .context(".eh_frame record end overflow")?;
        ensure!(
            rec_end <= tail.len(),
            "truncated .eh_frame record at tail offset 0x{pos:x}"
        );

        let body = &tail[body_start..rec_end];
        let cie_id = read_u32(body, 0)?;
        if cie_id == 0 {
            parse_eh_frame_cie(body)?;
            cie_offsets.push(pos);
        } else {
            let cie_id_usize =
                usize::try_from(cie_id).context(".eh_frame FDE CIE pointer does not fit")?;
            let cie_offset = body_start
                .checked_sub(cie_id_usize)
                .context(".eh_frame FDE CIE pointer underflow")?;
            ensure!(
                cie_offsets.binary_search(&cie_offset).is_ok(),
                ".eh_frame FDE at tail offset 0x{pos:x} references unknown CIE offset 0x{cie_offset:x}"
            );
            ensure!(
                body.len() >= 12,
                "truncated .eh_frame FDE header at tail offset 0x{pos:x}"
            );
            fde_count = fde_count
                .checked_add(1)
                .context(".eh_frame FDE count overflow")?;
        }
        pos = rec_end;
    }

    ensure!(
        !cie_offsets.is_empty() && fde_count >= 1,
        "expected at least one CIE and one FDE in .eh_frame"
    );
    Ok(())
}

/// Validate trailing bytes beyond ARM64 `image_size` (accepts valid DWARF
/// `.eh_frame` CIE/FDE chains and rejects appended DTBs or arbitrary garbage).
pub fn validate_arm64_trailing_bytes(content: &[u8], image_size: usize) -> Result<()> {
    let Some(tail) = content.get(image_size..) else {
        return Ok(());
    };
    if tail.is_empty() {
        return Ok(());
    }
    if tail.starts_with(&FDT_MAGIC_BE) || tail.starts_with(&FDT_MAGIC_LE) {
        bail!("appended DTB beyond ARM64 image_size is unsupported");
    }
    parse_eh_frame_tail(tail).with_context(|| {
        format!(
            "input has unsupported trailing bytes beyond ARM64 image_size (0x{:x} bytes at offset 0x{image_size:x})",
            tail.len()
        )
    })
}

pub(crate) fn encode_arm64_container_state(image_size: usize) -> Result<Vec<u8>> {
    Ok(u64::try_from(image_size)?.to_le_bytes().to_vec())
}

pub(crate) fn decode_arm64_container_state(state: &[u8]) -> Result<u64> {
    ensure!(
        state.len() == 8,
        "restore record is not an arm64 container state ({} bytes)",
        state.len()
    );
    read_u64(state, 0)
}

pub(crate) struct Arm64Session {
    pub(crate) image_size: usize,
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
        validate_arm64_trailing_bytes(content, image_size)?;
        Ok(PreparedImage {
            layout: Box::new(IdentityLayout::new(content.len().min(image_size))),
            kernel_total_size: image_size,
            fixup_bounds_size: image_size,
            target: Box::new(Arm64Target {
                image_size,
                used_init_cave: AtomicBool::new(false),
            }),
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
