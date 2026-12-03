#![allow(clippy::too_many_arguments)]

use std::sync::atomic::AtomicBool;

use anyhow::{Context, Result, ensure};

use super::backend::X86_64Target;
use super::layout::KernelImageLayout;
use crate::arch::{ContainerOutput, ContainerSession, PreparedImage};
use crate::bytes::{read_i32, read_u16, read_u32};
use crate::payload::restore_record::RestoreRecord;

pub(crate) mod codec;
pub(crate) mod repack;
pub(crate) mod stub;
pub(crate) use codec::*;
pub(crate) use repack::*;

pub const SETUP_SECTS_OFFSET: usize = 0x1f1;
pub const SYSSIZE_OFFSET: usize = 0x1f4;
pub const BOOT_FLAG_OFFSET: usize = 0x1fe;
pub const HEADER_MAGIC_OFFSET: usize = 0x202;
pub const HEADER_MAGIC: &[u8; 4] = b"HdrS";
pub const HEADER_VERSION_OFFSET: usize = 0x206;
pub const PAYLOAD_OFFSET_OFFSET: usize = 0x248;
pub const PAYLOAD_LENGTH_OFFSET: usize = 0x24c;
pub const INIT_SIZE_OFFSET: usize = 0x260;
pub const BOOT_FLAG: u16 = 0xaa55;
pub const MINIMUM_HEADER_VERSION: u16 = 0x0208;
pub const SETUP_SECTOR_SIZE: usize = 512;

// --- LZ4 legacy (the format `arch/x86/boot/compressed` produces) -----------
/// `int3` padding the compiler emits between (and after) functions.
pub const TEXT_PADDING_BYTE: u8 = 0xcc;

/// A `bzImage` is a `bzImage` when the boot flag and the `HdrS` signature are
/// present; the compressed payload is stored at `setup_size + payload_offset`.
pub fn is_x86_bz_image(data: &[u8]) -> bool {
    data.len() >= 0x208 + 4
        && read_u16(data, BOOT_FLAG_OFFSET).ok() == Some(BOOT_FLAG)
        && data.get(HEADER_MAGIC_OFFSET..HEADER_MAGIC_OFFSET + 4) == Some(HEADER_MAGIC.as_slice())
}

#[derive(Clone, Copy, Debug)]
pub struct BzImageHeader {
    pub(crate) setup_size: usize,
    pub(crate) payload_offset: usize,
    pub(crate) payload_length: usize,
    pub(crate) init_size: usize,
    pub(crate) syssize: usize,
    pub(crate) version: u16,
}

impl BzImageHeader {
    pub(crate) fn parse(data: &[u8]) -> Result<Self> {
        ensure!(is_x86_bz_image(data), "kernel input is not an x86 bzImage");
        let version = read_u16(data, HEADER_VERSION_OFFSET)?;
        ensure!(
            version >= MINIMUM_HEADER_VERSION,
            "unsupported x86 boot protocol 0x{version:04x}; boot protocol 2.08 or newer is required"
        );
        // Per x86 boot protocol, `setup_sects == 0` means 4 setup sectors.
        let raw_setup_sects = usize::from(data[SETUP_SECTS_OFFSET]);
        let setup_sects = if raw_setup_sects == 0 {
            4
        } else {
            raw_setup_sects
        };
        let setup_size = (setup_sects + 1) * SETUP_SECTOR_SIZE;
        let payload_offset = usize::try_from(read_u32(data, PAYLOAD_OFFSET_OFFSET)?)?;
        let payload_length = usize::try_from(read_u32(data, PAYLOAD_LENGTH_OFFSET)?)?;
        let init_size = usize::try_from(read_u32(data, INIT_SIZE_OFFSET)?)?;
        let syssize = usize::try_from(read_u32(data, SYSSIZE_OFFSET)?)?;
        let payload_start = setup_size
            .checked_add(payload_offset)
            .context("bzImage payload offset overflow")?;
        let payload_end = payload_start
            .checked_add(payload_length)
            .context("bzImage payload length overflow")?;
        ensure!(
            setup_size < data.len() && payload_length > 0,
            "bzImage has no setup area or no payload"
        );
        ensure!(
            payload_end <= data.len(),
            "bzImage payload 0x{payload_start:x}..0x{payload_end:x} is outside the file ({} bytes)",
            data.len()
        );
        ensure!(
            // `syssize` counts 16-byte paragraphs and may round the protected
            // mode blob up.
            syssize.saturating_mul(16) <= (data.len() - setup_size) + 16,
            "bzImage syssize is larger than the protected-mode blob"
        );
        Ok(Self {
            setup_size,
            payload_offset,
            payload_length,
            init_size,
            syssize,
            version,
        })
    }

    pub(crate) const fn payload_start(&self) -> usize {
        self.setup_size + self.payload_offset
    }

    pub(crate) fn blob<'a>(&self, data: &'a [u8]) -> &'a [u8] {
        &data[self.setup_size..]
    }
}

// --- payload codec ---------------------------------------------------------

/// The kernel relocation table lives at the very end of the decompressed image:
/// three zero-terminated lists of 32-bit sign-extended addresses, which
/// `handle_relocations()` walks backwards from the last byte.
pub fn relocation_table_range(content: &[u8]) -> Result<(usize, usize)> {
    let length = content.len();
    ensure!(length >= 16, "decompressed image is too small");
    let mut position = length;
    let mut total = 0usize;
    for list in 0..3 {
        ensure!(position >= 4, "truncated kernel relocation table");
        let mut count = 0usize;
        while position >= 4 && read_i32(content, position - 4)? != 0 {
            position -= 4;
            count += 1;
        }
        // A list may legitimately be empty (e.g. android17-6.18 has no entries
        // in the third list), which appears as two consecutive zero
        // terminators while walking backwards.  Only the whole table being
        // empty means the kernel is not relocatable.
        ensure!(
            position >= 4,
            "kernel relocation list {list} has no terminator"
        );
        position -= 4;
        total += count;
    }
    ensure!(
        total > 0,
        "kernel relocation table is empty; the image is not a relocatable kernel"
    );
    Ok((position, length))
}

// --- required symbols and patch sites -------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::struct_field_names)]
pub(crate) struct X86ContainerState {
    pub(crate) original_syssize: u32,
    pub(crate) original_init_size: u32,
    pub(crate) original_payload_length: u32,
    pub(crate) original_tail_bytes_after_payload: u32,
}

pub(crate) fn encode_x86_64_container_state(state: X86ContainerState) -> Vec<u8> {
    let mut out = Vec::with_capacity(16);
    out.extend_from_slice(&state.original_syssize.to_le_bytes());
    out.extend_from_slice(&state.original_init_size.to_le_bytes());
    out.extend_from_slice(&state.original_payload_length.to_le_bytes());
    out.extend_from_slice(&state.original_tail_bytes_after_payload.to_le_bytes());
    out
}

pub(crate) fn decode_x86_64_container_state(state: &[u8]) -> Result<X86ContainerState> {
    ensure!(
        state.len() == 16,
        "restore record is not an x86-64 container state ({} bytes)",
        state.len()
    );
    Ok(X86ContainerState {
        original_syssize: read_u32(state, 0)?,
        original_init_size: read_u32(state, 4)?,
        original_payload_length: read_u32(state, 8)?,
        original_tail_bytes_after_payload: read_u32(state, 12)?,
    })
}

pub(crate) struct X86_64Session {
    pub(crate) original: Vec<u8>,
    pub(crate) header: BzImageHeader,
    pub(crate) format: PayloadFormat,
    pub(crate) unpacked_content_len: usize,
}

impl X86_64Session {
    fn after_payload_len(&self) -> Result<usize> {
        let blob_len = self
            .original
            .len()
            .checked_sub(self.header.setup_size)
            .context("bzImage truncated inside setup")?;
        let payload_end = self
            .header
            .payload_offset
            .checked_add(self.header.payload_length)
            .context("bzImage payload offset overflow")?;
        blob_len
            .checked_sub(payload_end)
            .context("bzImage payload extends past protected-mode blob")
    }
}

impl ContainerSession for X86_64Session {
    fn default_container_state(&self) -> Result<Vec<u8>> {
        Ok(encode_x86_64_container_state(X86ContainerState {
            original_syssize: u32::try_from(self.header.syssize).context("syssize does not fit")?,
            original_init_size: u32::try_from(self.header.init_size)
                .context("init_size does not fit")?,
            original_payload_length: u32::try_from(self.header.payload_length)
                .context("payload_length does not fit")?,
            original_tail_bytes_after_payload: u32::try_from(self.after_payload_len()?)
                .context("tail bytes after payload does not fit")?,
        }))
    }

    fn prepare_image(
        &self,
        content: &[u8],
        original_container_state: Option<&[u8]>,
    ) -> Result<PreparedImage> {
        let old_tail_padding = if let Some(state_bytes) = original_container_state {
            let state = decode_x86_64_container_state(state_bytes)?;
            let orig_after = usize::try_from(state.original_tail_bytes_after_payload)?;
            self.after_payload_len()?
                .checked_sub(orig_after)
                .context("bzImage tail shrank below original clean tail length")?
        } else {
            0
        };
        let layout = KernelImageLayout::parse(content)?;
        let kernel_total_size = usize::try_from(layout.kernel_total_size)
            .context("kernel image size does not fit this host")?;
        Ok(PreparedImage {
            layout: Box::new(layout.clone()),
            kernel_total_size,
            fixup_bounds_size: kernel_total_size,
            target: Box::new(X86_64Target {
                original: self.original.clone(),
                header: self.header,
                format: self.format,
                layout,
                unpacked_content_len: self.unpacked_content_len,
                content_len: content.len(),
                old_tail_padding,
                used_init_cave: AtomicBool::new(false),
            }),
        })
    }

    fn repack_restored(
        &self,
        restored_content: Vec<u8>,
        record: &RestoreRecord,
    ) -> Result<ContainerOutput> {
        let state = decode_x86_64_container_state(&record.container_state)?;
        let orig_payload_len = usize::try_from(state.original_payload_length)?;
        let orig_init_size = usize::try_from(state.original_init_size)?;
        let orig_after = usize::try_from(state.original_tail_bytes_after_payload)?;
        let old_tail_padding = self
            .after_payload_len()?
            .checked_sub(orig_after)
            .context("bzImage tail shrank below original clean tail length")?;
        let new_payload = compress_payload(self.format, &restored_content)?;
        let (rebuilt, repack_mode) = build_bz_image_with_request(&BzImageBuildRequest {
            original: &self.original,
            header: &self.header,
            format: self.format,
            old_content_length: self.unpacked_content_len,
            new_content: &restored_content,
            new_payload: &new_payload,
            old_tail_padding,
            restore_target: Some((orig_payload_len, orig_init_size)),
        })?;
        let new_header = BzImageHeader::parse(&rebuilt)?;
        let new_init_size =
            u32::try_from(new_header.init_size).context("init_size does not fit")?;
        ensure!(
            new_init_size >= state.original_init_size,
            "the rebuilt bzImage reserves less memory (0x{new_init_size:x}) than the original (0x{:x})",
            state.original_init_size
        );
        let mut details = vec![
            (
                "Payload",
                format!(
                    "0x{:x} -> 0x{:x} bytes (re-encoded, {repack_mode})",
                    self.header.payload_length, new_header.payload_length
                ),
            ),
            (
                "Container",
                format!(
                    "syssize 0x{:x} -> 0x{:x}, init_size 0x{:x} -> 0x{new_init_size:x}",
                    state.original_syssize, new_header.syssize, state.original_init_size,
                ),
            ),
        ];
        if usize::try_from(state.original_syssize)? == new_header.syssize
            && state.original_init_size == new_init_size
        {
            details.push(("", "Container fields came back identical".to_owned()));
        } else {
            details.push((
                "Note",
                "the compressed payload is re-encoded, so the boot image is not byte-identical to the original; AVB/vbmeta has to be re-signed".to_owned(),
            ));
        }
        Ok((rebuilt, details))
    }
}
