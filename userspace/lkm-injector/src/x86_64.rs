//!
//! x86-64 (`bzImage`) LKM injection for `ksud boot-patch-v2`.
//!
//! The arm64 implementation appends the `KSULKM1` capsule past the end of an
//! uncompressed kernel `Image` and grows the header's `image_size` field.  An
//! x86-64 kernel is a `bzImage`: a small position-dependent stub immediately
//! followed by an LZ4 compressed payload, with the rest of the stub's code and
//! data stored *after* the payload.  Stub and payload reference each other with
//! link-time offsets, so the payload cannot grow in place.
//!
//! The injection therefore works like this:
//!
//! 1. decode the payload, recover kallsyms/BTF from the decompressed image and
//!    insert the capsule inside that image, right after `_end` and before the
//!    kernel's relocation table (which must stay at the very end);
//! 2. patch the three call sites (kernel-image reservation, `kernel_init`,
//!    `load_module`) and link the x86-64 bootstrap into the `int3` padding at
//!    the tail of `.text`;
//! 3. recompress the image (the capsule makes it bigger) and rebuild the
//!    `bzImage`, shifting the stub data that follows the payload and adjusting
//!    every cross-boundary reference, plus the stub's copy length, `input_len`
//!    and `output_len` and the setup header fields.

#![allow(clippy::too_many_arguments)]

#[cfg(test)]
use std::collections::BTreeMap;
use std::collections::{HashMap, VecDeque};

use anyhow::{Context, Result, bail, ensure};

use crate::Error;

use yaxpeax_arch::{
    LengthedInstruction, U8Reader,
    annotation::{AnnotatingDecoder, VecSink},
};
use yaxpeax_x86::{long_mode, protected_mode};

use super::backend::{
    ArchBackend, ArchDescriptor, ContainerOutput, ContainerSession, InjectionTarget, PatchPlan,
    PreparedImage, UnpackedContainer, X86_64_DESCRIPTOR,
};
#[cfg(test)]
use super::bootstrap::{
    BOOTSTRAP_X86_64_OBJECT, BootstrapObject, CommonBootstrapParams, bootstrap_printk_address,
    common_bootstrap_definitions,
};
use super::bootstrap::{
    BootstrapLayoutSpec, BootstrapRelocator, LinkedBootstrap, RelocationContext,
};
use super::btf::KernelBtf;
use super::bytes::{
    align_up, find_subslice, get_slice, get_slice_mut, read_i32, read_u16, read_u32, read_u64,
    write_u32, write_u64,
};
use super::capsule::{CAPSULE_ALIGNMENT, Capsule};
use super::elf::{
    R_X86_64_32, R_X86_64_32S, R_X86_64_64, R_X86_64_PC32, R_X86_64_PC64, R_X86_64_PLT32,
};
use super::image::{
    BranchCodec, CallMatch, ImageLayout, check_non_overlapping, find_unique_direct_call, is_branch,
    patch_site_scan_range, write_branch,
};
use super::restore::{PatchedImage, RestoreCave, RestoreRecord, RestoreSite, RestoreSiteKind};
#[cfg(test)]
use super::symbols::{GKI_ABI, MapSymbol};
use super::symbols::{GkiAbi, RequiredSymbolSpec, RequiredSymbols, SymbolMap, symbol_addresses};
use super::x86_64_layout::{KernelImageLayout, X86_PAGE_SIZE};

/// Everything the x86-64 bootstrap resolves from the kernel symbol map.
pub const REQUIRED_SYMBOLS: &[RequiredSymbolSpec] = &[
    RequiredSymbolSpec::new("_text"),
    RequiredSymbolSpec::new("_end").allow_end(),
    RequiredSymbolSpec::new("__end_of_kernel_reserve").allow_end(),
    RequiredSymbolSpec::new("_stext"),
    RequiredSymbolSpec::new("_etext"),
    RequiredSymbolSpec::new("linux_banner"),
    RequiredSymbolSpec::new("kernel_init"),
    RequiredSymbolSpec::new("async_synchronize_full"),
    RequiredSymbolSpec::new("load_module"),
    RequiredSymbolSpec::new("strndup_user"),
    RequiredSymbolSpec::new("memblock_reserve"),
    RequiredSymbolSpec::new("vmalloc").or("vmalloc_noprof"),
    RequiredSymbolSpec::new("memcpy"),
    RequiredSymbolSpec::new("kstrdup"),
    RequiredSymbolSpec::new("page_offset_base")
        .hint("the kernel has no page_offset_base (CONFIG_RANDOMIZE_MEMORY is required)"),
    RequiredSymbolSpec::new("phys_base"),
    // The bootstrap logs through the kernel's printk; `_printk` is the symbol
    // since 5.15 (older kernels keep a real `printk`).  Missing means the
    // injection still succeeds, only without its boot messages.
    RequiredSymbolSpec::new("_printk").or("printk").optional(),
];

/// The x86-64 specific invariants on top of
/// [`RequiredSymbols::validate_image_bounds`]: the reservation has to stay
/// inside `[_text, _end]` and `.text` has to be a real range.
pub fn validate_symbols(required: &RequiredSymbols, layout: &KernelImageLayout) -> Result<()> {
    required.validate_image_bounds(
        usize::try_from(layout.kernel_total_size)
            .context("kernel image size does not fit this host")?,
    )?;
    let reserve_end = required.get("__end_of_kernel_reserve");
    ensure!(
        reserve_end.address >= required.image_base() && reserve_end.address <= required.image_end(),
        "__end_of_kernel_reserve is outside the kernel image"
    );
    ensure!(
        required.get("_etext").address > required.get("_stext").address,
        "_etext is not above _stext"
    );
    Ok(())
}

// --- bzImage (x86 boot protocol) constants ---------------------------------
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
pub const LZ4_LEGACY_MAGIC: u32 = 0x184c_2102;
pub const LZ4_BLOCK_SIZE: usize = 8 << 20;
pub const GZIP_MAGIC: &[u8; 2] = b"\x1f\x8b";

/// Margin the kernel reserves for in-place decompression; see the long comment
/// in `arch/x86/boot/header.S` (`extra_bytes = (uncompressed >> 8) + 131072`).
pub const INIT_SIZE_MARGIN_SHIFT: usize = 8;
pub const INIT_SIZE_MARGIN_FIXED: usize = 128 * 1024;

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
    setup_size: usize,
    payload_offset: usize,
    payload_length: usize,
    init_size: usize,
    syssize: usize,
    version: u16,
}

impl BzImageHeader {
    fn parse(data: &[u8]) -> Result<Self> {
        ensure!(is_x86_bz_image(data), "kernel input is not an x86 bzImage");
        let version = read_u16(data, HEADER_VERSION_OFFSET)?;
        ensure!(
            version >= MINIMUM_HEADER_VERSION,
            "unsupported x86 boot protocol 0x{version:04x}; boot protocol 2.08 or newer is required"
        );
        let setup_size = (usize::from(data[SETUP_SECTS_OFFSET]) + 1) * SETUP_SECTOR_SIZE;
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
            setup_size > 0 && payload_length > 0,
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

    const fn payload_start(&self) -> usize {
        self.setup_size + self.payload_offset
    }

    fn blob<'a>(&self, data: &'a [u8]) -> &'a [u8] {
        &data[self.setup_size..]
    }
}

// --- payload codec ---------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PayloadFormat {
    Lz4Legacy,
    Gzip,
}

pub fn detect_payload_format(payload: &[u8]) -> Result<PayloadFormat> {
    if payload.len() >= 4 && read_u32(payload, 0)? == LZ4_LEGACY_MAGIC {
        Ok(PayloadFormat::Lz4Legacy)
    } else if payload.starts_with(GZIP_MAGIC) {
        Ok(PayloadFormat::Gzip)
    } else {
        bail!(
            "unsupported x86-64 kernel payload compression (magic {:02x?}); only LZ4 and gzip are supported",
            get_slice(payload, 0, 4.min(payload.len()))?
        )
    }
}

pub fn decompress_lz4_legacy(payload: &[u8]) -> Result<Vec<u8>> {
    ensure!(
        payload.len() > 4 && read_u32(payload, 0)? == LZ4_LEGACY_MAGIC,
        "invalid LZ4 legacy payload"
    );
    let trailer = payload.len() - 4;
    let total = usize::try_from(read_u32(payload, trailer)?).context("LZ4 output size overflow")?;
    let mut output = Vec::with_capacity(total);
    let mut buffer = vec![0u8; LZ4_BLOCK_SIZE];
    let mut position = 4;
    while position + 4 <= trailer {
        let compressed_size = usize::try_from(read_u32(payload, position)?)?;
        if compressed_size == 0 {
            break;
        }
        position += 4;
        let block = get_slice(payload, position, compressed_size)?;
        position = position
            .checked_add(compressed_size)
            .context("LZ4 block offset overflow")?;
        ensure!(position <= trailer, "LZ4 block crosses the payload trailer");
        let want = (total - output.len()).min(LZ4_BLOCK_SIZE);
        ensure!(want > 0, "LZ4 payload has more data than its trailer");
        let produced = lz4::block::decompress_to_buffer(block, Some(want as i32), &mut buffer)
            .context("cannot decode LZ4 block")?;
        ensure!(
            produced <= want,
            "LZ4 block expands past the declared output size"
        );
        output.extend_from_slice(&buffer[..produced]);
    }
    ensure!(
        output.len() == total,
        "LZ4 payload decoded to 0x{:x} bytes, expected 0x{total:x}",
        output.len()
    );
    Ok(output)
}

pub fn compress_lz4_legacy(content: &[u8]) -> Result<Vec<u8>> {
    let bound = lz4::block::compress_bound(LZ4_BLOCK_SIZE).context("LZ4 block bound overflow")?;
    let mut scratch = vec![0u8; bound];
    let mut output = Vec::with_capacity(content.len() / 2);
    output.extend_from_slice(&LZ4_LEGACY_MAGIC.to_le_bytes());
    for chunk in content.chunks(LZ4_BLOCK_SIZE) {
        let compressed = lz4::block::compress_to_buffer(
            chunk,
            Some(lz4::block::CompressionMode::HIGHCOMPRESSION(12)),
            false,
            &mut scratch,
        )
        .context("cannot encode LZ4 block")?;
        output.extend_from_slice(&u32::try_from(compressed)?.to_le_bytes());
        output.extend_from_slice(&scratch[..compressed]);
    }
    let total =
        u32::try_from(content.len()).context("kernel image does not fit the LZ4 trailer")?;
    output.extend_from_slice(&total.to_le_bytes());
    Ok(output)
}

pub fn decompress_gzip(payload: &[u8]) -> Result<Vec<u8>> {
    use std::io::Read;

    let mut decoder = flate2::read::MultiGzDecoder::new(payload);
    let mut output = Vec::new();
    decoder
        .read_to_end(&mut output)
        .context("cannot decompress the gzip kernel payload")?;
    Ok(output)
}

pub fn compress_gzip(content: &[u8]) -> Result<Vec<u8>> {
    use std::io::Write;

    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    encoder
        .write_all(content)
        .context("cannot compress the gzip kernel payload")?;
    encoder.finish().context("cannot finish the gzip payload")
}

pub fn decompress_payload(format: PayloadFormat, payload: &[u8]) -> Result<Vec<u8>> {
    match format {
        PayloadFormat::Lz4Legacy => decompress_lz4_legacy(payload),
        PayloadFormat::Gzip => decompress_gzip(payload),
    }
}

pub fn compress_payload(format: PayloadFormat, content: &[u8]) -> Result<Vec<u8>> {
    match format {
        PayloadFormat::Lz4Legacy => compress_lz4_legacy(content),
        PayloadFormat::Gzip => compress_gzip(content),
    }
}

/// Insert format-legal `FLG.FEXTRA` or `FLG.FCOMMENT` padding into the first
/// gzip member header so the output matches `target_len` to the exact byte
/// without touching the DEFLATE payload, `CRC32`, or `ISIZE`.
pub fn pad_gzip_to_len(payload: &[u8], target_len: usize) -> Result<Option<Vec<u8>>> {
    if payload.len() == target_len {
        return Ok(Some(payload.to_vec()));
    }
    if payload.len() > target_len
        || payload.len() < 18
        || !payload.starts_with(GZIP_MAGIC)
        || payload[2] != 8
    {
        return Ok(None);
    }
    let flags = payload[3];
    // FHCRC covers header bytes and reserved flag bits are rejected by gunzip.
    if flags & (0x02 | 0xe0) != 0 {
        return Ok(None);
    }

    let mut cursor = 10usize;
    let extra_end = if flags & 0x04 != 0 {
        if cursor + 2 > payload.len() {
            return Ok(None);
        }
        let xlen = usize::from(read_u16(payload, cursor)?);
        cursor += 2 + xlen;
        if cursor > payload.len() {
            return Ok(None);
        }
        Some(cursor)
    } else {
        None
    };
    if flags & 0x08 != 0 {
        let Some(nul) = payload[cursor..].iter().position(|&b| b == 0) else {
            return Ok(None);
        };
        cursor += nul + 1;
    }
    let comment_end = if flags & 0x10 != 0 {
        let Some(nul) = payload[cursor..].iter().position(|&b| b == 0) else {
            return Ok(None);
        };
        cursor += nul;
        Some(cursor)
    } else {
        None
    };
    if cursor + 8 > payload.len() {
        return Ok(None);
    }

    let gap = target_len - payload.len();
    let mut out = Vec::with_capacity(target_len);
    if gap >= 3 && u16::try_from(gap - 2).is_ok() && (flags & 0x04) == 0 {
        out.extend_from_slice(&payload[..10]);
        out[3] |= 0x04;
        out.extend_from_slice(&u16::try_from(gap - 2)?.to_le_bytes());
        out.resize(out.len() + (gap - 2), 0);
        out.extend_from_slice(&payload[10..]);
    } else if (flags & 0x10) == 0 {
        out.extend_from_slice(&payload[..cursor]);
        out[3] |= 0x10;
        out.resize(out.len() + (gap - 1), b' ');
        out.push(0);
        out.extend_from_slice(&payload[cursor..]);
    } else if let Some(extra_pos) = extra_end {
        let old_xlen = usize::from(read_u16(payload, 10)?);
        let Some(new_xlen) = old_xlen
            .checked_add(gap)
            .filter(|&v| u16::try_from(v).is_ok())
        else {
            return Ok(None);
        };
        out.extend_from_slice(&payload[..extra_pos]);
        out.resize(out.len() + gap, 0);
        out.extend_from_slice(&payload[extra_pos..]);
        out[10..12].copy_from_slice(&u16::try_from(new_xlen)?.to_le_bytes());
    } else if let Some(comment_nul) = comment_end {
        out.extend_from_slice(&payload[..comment_nul]);
        out.resize(out.len() + gap, b' ');
        out.extend_from_slice(&payload[comment_nul..]);
    } else {
        return Ok(None);
    }

    Ok((out.len() == target_len).then_some(out))
}

#[derive(Clone, Debug)]
struct Lz4Seq {
    literals: Vec<u8>,
    match_len: usize,
    offset: u16,
}

const fn lz4_extra_len(value: usize) -> usize {
    if value >= 15 {
        1 + (value - 15) / 255
    } else {
        0
    }
}

const fn lz4_seq_encoded_len(lit_len: usize, match_len: usize) -> usize {
    let base = 1 + lz4_extra_len(lit_len) + lit_len;
    if match_len > 0 {
        base + 2 + lz4_extra_len(match_len - 4)
    } else {
        base
    }
}

fn push_lz4_extra(out: &mut Vec<u8>, mut value: usize) {
    while value >= 255 {
        out.push(255);
        value -= 255;
    }
    out.push(value as u8);
}

fn parse_lz4_block(block: &[u8], raw: &[u8]) -> Result<Vec<Lz4Seq>> {
    let mut seqs = Vec::new();
    let mut pos = 0usize;
    let mut raw_pos = 0usize;
    while pos < block.len() {
        let token = block[pos];
        pos += 1;
        let mut lit_len = usize::from(token >> 4);
        if lit_len == 15 {
            loop {
                ensure!(pos < block.len(), "truncated LZ4 literal length");
                let extra = block[pos];
                pos += 1;
                lit_len += usize::from(extra);
                if extra != 255 {
                    break;
                }
            }
        }
        let literals = get_slice(block, pos, lit_len)?.to_vec();
        pos += lit_len;
        raw_pos += lit_len;
        if pos == block.len() {
            ensure!(
                token.trailing_zeros() >= 4 && raw_pos == raw.len(),
                "malformed terminal LZ4 sequence"
            );
            seqs.push(Lz4Seq {
                literals,
                match_len: 0,
                offset: 0,
            });
            break;
        }
        ensure!(pos + 2 <= block.len(), "truncated LZ4 match offset");
        let offset = u16::from_le_bytes([block[pos], block[pos + 1]]);
        ensure!(offset > 0, "zero LZ4 match offset");
        pos += 2;
        let mut match_len = 4 + usize::from(token & 0x0f);
        if (token & 0x0f) == 15 {
            loop {
                ensure!(pos < block.len(), "truncated LZ4 match length");
                let extra = block[pos];
                pos += 1;
                match_len += usize::from(extra);
                if extra != 255 {
                    break;
                }
            }
        }
        raw_pos += match_len;
        ensure!(raw_pos <= raw.len(), "LZ4 sequence exceeds raw chunk");
        seqs.push(Lz4Seq {
            literals,
            match_len,
            offset,
        });
    }
    ensure!(raw_pos == raw.len(), "LZ4 block did not cover raw chunk");
    Ok(seqs)
}

fn encode_lz4_block(seqs: &[Lz4Seq]) -> Vec<u8> {
    let total_len: usize = seqs
        .iter()
        .map(|s| lz4_seq_encoded_len(s.literals.len(), s.match_len))
        .sum();
    let mut out = Vec::with_capacity(total_len);
    for seq in seqs {
        let lit_nibble = seq.literals.len().min(15) as u8;
        let match_nibble = if seq.match_len > 0 {
            (seq.match_len - 4).min(15) as u8
        } else {
            0
        };
        out.push((lit_nibble << 4) | match_nibble);
        if seq.literals.len() >= 15 {
            push_lz4_extra(&mut out, seq.literals.len() - 15);
        }
        out.extend_from_slice(&seq.literals);
        if seq.match_len > 0 {
            out.extend_from_slice(&seq.offset.to_le_bytes());
            if seq.match_len - 4 >= 15 {
                push_lz4_extra(&mut out, seq.match_len - 4 - 15);
            }
        }
    }
    out
}

fn encode_lz4_literals_only_block(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(1 + lz4_extra_len(raw.len()) + raw.len());
    out.push((raw.len().min(15) as u8) << 4);
    if raw.len() >= 15 {
        push_lz4_extra(&mut out, raw.len() - 15);
    }
    out.extend_from_slice(raw);
    out
}

fn stretch_lz4_block(block: &[u8], raw: &[u8], extra: usize) -> Result<Option<Vec<u8>>> {
    if extra == 0 {
        return Ok(Some(block.to_vec()));
    }
    let mut seqs = parse_lz4_block(block, raw)?;
    if seqs.len() <= 1 {
        return Ok(None);
    }

    // Track the raw byte start of each sequence's match for exact literal expansion.
    let mut match_raw_starts = Vec::with_capacity(seqs.len());
    let mut cursor = 0usize;
    for seq in &seqs {
        cursor += seq.literals.len();
        match_raw_starts.push(cursor);
        cursor += seq.match_len;
    }

    let mut rem = extra;
    // Phase 1: greedily expand whole matches from back to front for large gaps.
    // Every eliminated sequence is merged into the closest surviving successor.
    let mut survivor = seqs.len() - 1;
    for i in (0..seqs.len() - 1).rev() {
        let mlen = seqs[i].match_len;
        if mlen == 0 || rem == 0 {
            survivor = i;
            continue;
        }
        let old_cost = lz4_seq_encoded_len(seqs[i].literals.len(), mlen)
            + lz4_seq_encoded_len(seqs[survivor].literals.len(), seqs[survivor].match_len);
        let new_lit = seqs[i].literals.len() + mlen + seqs[survivor].literals.len();
        let new_cost = lz4_seq_encoded_len(new_lit, seqs[survivor].match_len);
        if new_cost > old_cost && new_cost - old_cost <= rem {
            let mstart = match_raw_starts[i];
            let mut merged = std::mem::take(&mut seqs[i].literals);
            merged.extend_from_slice(&raw[mstart..mstart + mlen]);
            merged.extend_from_slice(&seqs[survivor].literals);
            seqs[survivor].literals = merged;
            seqs[i].match_len = 0;
            rem -= new_cost - old_cost;
        } else {
            survivor = i;
        }
    }
    let last_ptr = seqs.last().map(std::ptr::from_ref);
    seqs.retain(|s| s.match_len > 0 || last_ptr.is_some_and(|p| std::ptr::eq(s, p)));

    // Recompute raw match starts after coalescing.
    match_raw_starts.clear();
    cursor = 0;
    for seq in &seqs {
        cursor += seq.literals.len();
        match_raw_starts.push(cursor);
        cursor += seq.match_len;
    }

    // Phase 2: step-by-step match shrinking (and splitting long matches when needed).
    let mut pulled_counts = vec![0usize; seqs.len()];
    let mut guard = 0usize;
    while rem > 0 && guard < 4096 {
        guard += 1;
        let mut progressed = false;
        for i in (0..seqs.len().saturating_sub(1)).rev() {
            if rem == 0 {
                break;
            }
            while seqs[i].match_len >= 5 && rem > 0 {
                let mlen = seqs[i].match_len;
                let old_cost = lz4_seq_encoded_len(seqs[i].literals.len(), mlen)
                    + lz4_seq_encoded_len(seqs[i + 1].literals.len(), seqs[i + 1].match_len);
                let new_cost = lz4_seq_encoded_len(seqs[i].literals.len(), mlen - 1)
                    + lz4_seq_encoded_len(seqs[i + 1].literals.len() + 1, seqs[i + 1].match_len);
                if new_cost >= old_cost && new_cost - old_cost <= rem {
                    let byte_idx = match_raw_starts[i] + mlen - 1;
                    seqs[i].match_len = mlen - 1;
                    seqs[i + 1].literals.insert(0, raw[byte_idx]);
                    pulled_counts[i] += 1;
                    rem -= new_cost - old_cost;
                    progressed = true;
                    if new_cost == old_cost && rem == 0 {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
        if rem > 0 && !progressed {
            // Try splitting a match >= 8 bytes into two matches to unlock +2..+3 byte steps
            // without hitting the 14->15 or 269->270 literal length jump.
            let mut split_done = false;
            for i in (0..seqs.len().saturating_sub(1)).rev() {
                let mlen = seqs[i].match_len;
                if mlen < 8 {
                    continue;
                }
                let old_cost = lz4_seq_encoded_len(seqs[i].literals.len(), mlen);
                let new_cost = lz4_seq_encoded_len(seqs[i].literals.len(), 4)
                    + lz4_seq_encoded_len(0, mlen - 4);
                if new_cost > old_cost && new_cost - old_cost <= rem {
                    let offset = seqs[i].offset;
                    let first_start = match_raw_starts[i];
                    seqs[i].match_len = 4;
                    seqs.insert(
                        i + 1,
                        Lz4Seq {
                            literals: Vec::new(),
                            match_len: mlen - 4,
                            offset,
                        },
                    );
                    match_raw_starts.insert(i + 1, first_start + 4);
                    pulled_counts.insert(i + 1, 0);
                    rem -= new_cost - old_cost;
                    split_done = true;
                    break;
                }
            }
            if !split_done && rem <= 16 {
                // If rem is blocked on a +2 literal boundary (e.g. 14->15 or 269->270),
                // undo a few pulled match bytes and split the enlarged match to match rem.
                'undo: for i in (0..seqs.len().saturating_sub(1)).rev() {
                    let max_undo = pulled_counts[i].min(16);
                    for undo_steps in 1..=max_undo {
                        let base_cost =
                            lz4_seq_encoded_len(seqs[i].literals.len(), seqs[i].match_len)
                                + lz4_seq_encoded_len(
                                    seqs[i + 1].literals.len(),
                                    seqs[i + 1].match_len,
                                );
                        let new_mlen = seqs[i].match_len + undo_steps;
                        let new_next_lit = seqs[i + 1].literals.len() - undo_steps;
                        let undone_cost = lz4_seq_encoded_len(seqs[i].literals.len(), new_mlen)
                            + lz4_seq_encoded_len(new_next_lit, seqs[i + 1].match_len);
                        let rem_after = rem as isize + (base_cost as isize - undone_cost as isize);
                        if rem_after <= 0 || new_mlen < 8 {
                            continue;
                        }
                        let split_cost = lz4_seq_encoded_len(seqs[i].literals.len(), 4)
                            + lz4_seq_encoded_len(0, new_mlen - 4)
                            - lz4_seq_encoded_len(seqs[i].literals.len(), new_mlen);
                        if split_cost as isize == rem_after {
                            let offset = seqs[i].offset;
                            let first_start = match_raw_starts[i];
                            seqs[i + 1].literals.drain(..undo_steps);
                            seqs[i].match_len = 4;
                            seqs.insert(
                                i + 1,
                                Lz4Seq {
                                    literals: Vec::new(),
                                    match_len: new_mlen - 4,
                                    offset,
                                },
                            );
                            match_raw_starts.insert(i + 1, first_start + 4);
                            pulled_counts.insert(i + 1, 0);
                            rem = 0;
                            split_done = true;
                            break 'undo;
                        }
                    }
                }
            }
            if !split_done {
                break;
            }
        }
    }

    if rem != 0 {
        return Ok(None);
    }
    let out = encode_lz4_block(&seqs);
    if out.len() != block.len() + extra {
        return Ok(None);
    }
    Ok(Some(out))
}

fn assemble_lz4_legacy(chunks: &[Vec<u8>], total_uncompressed: usize) -> Result<Vec<u8>> {
    let capacity = 8 + chunks.iter().map(|c| 4 + c.len()).sum::<usize>();
    let mut output = Vec::with_capacity(capacity);
    output.extend_from_slice(&LZ4_LEGACY_MAGIC.to_le_bytes());
    for chunk in chunks {
        output.extend_from_slice(&u32::try_from(chunk.len())?.to_le_bytes());
        output.extend_from_slice(chunk);
    }
    output.extend_from_slice(
        &u32::try_from(total_uncompressed)
            .context("kernel image does not fit the LZ4 trailer")?
            .to_le_bytes(),
    );
    Ok(output)
}

/// Pad an LZ4-legacy payload to `target_len` using purely standard LZ4-legacy
/// blocks (sequence stretching / literal chunking, never trailing zero words).
pub fn pad_lz4_legacy_to_len(
    content: &[u8],
    payload: &[u8],
    target_len: usize,
) -> Result<Option<Vec<u8>>> {
    if payload.len() == target_len {
        return Ok(Some(payload.to_vec()));
    }
    if payload.len() > target_len || target_len < 8 || payload.len() < 8 {
        return Ok(None);
    }

    let trailer = payload.len() - 4;
    let mut blocks: Vec<(Vec<u8>, usize, usize)> = Vec::new();
    let mut pos = 4usize;
    let mut raw_offset = 0usize;
    for raw_chunk in content.chunks(LZ4_BLOCK_SIZE) {
        if pos + 4 > trailer {
            return Ok(None);
        }
        let csize = usize::try_from(read_u32(payload, pos)?)?;
        pos += 4;
        if csize == 0 || pos + csize > trailer {
            return Ok(None);
        }
        blocks.push((
            payload[pos..pos + csize].to_vec(),
            raw_offset,
            raw_chunk.len(),
        ));
        pos += csize;
        raw_offset += raw_chunk.len();
    }
    if blocks.is_empty() || pos != trailer {
        return Ok(None);
    }

    let mut rem = target_len - payload.len();
    // Fast path: stretch the last block if it fits without touching earlier chunks.
    if let Some((last_block, last_start, last_len)) = blocks.last_mut()
        && let Some(stretched) = stretch_lz4_block(
            last_block,
            &content[*last_start..*last_start + *last_len],
            rem,
        )?
    {
        *last_block = stretched;
        let assembled = assemble_lz4_legacy(
            &blocks.iter().map(|(b, _, _)| b.clone()).collect::<Vec<_>>(),
            content.len(),
        )?;
        return Ok((assembled.len() == target_len).then_some(assembled));
    }

    // If the gap exceeds one block's match expansion budget, first try FAST(1) compression.
    let bound = lz4::block::compress_bound(LZ4_BLOCK_SIZE).context("LZ4 block bound overflow")?;
    let mut scratch = vec![0u8; bound];
    let mut fast_chunks = Vec::with_capacity(blocks.len());
    for chunk in content.chunks(LZ4_BLOCK_SIZE) {
        let compressed = lz4::block::compress_to_buffer(
            chunk,
            Some(lz4::block::CompressionMode::FAST(1)),
            false,
            &mut scratch,
        )
        .context("cannot encode LZ4 fast block")?;
        fast_chunks.push(scratch[..compressed].to_vec());
    }
    let fast_len: usize = 8 + fast_chunks.iter().map(|c| 4 + c.len()).sum::<usize>();
    if fast_len <= target_len {
        for (block, chunk) in blocks.iter_mut().zip(&fast_chunks) {
            block.0.clone_from(chunk);
        }
        rem = target_len - fast_len;
    }

    // Spread remaining gap across chunks from back to front by expanding matches.
    for (block, rstart, rlen) in blocks.iter_mut().rev() {
        if rem == 0 {
            break;
        }
        let raw_chunk = &content[*rstart..*rstart + *rlen];
        let literal_bound = 1 + lz4_extra_len(raw_chunk.len()) + raw_chunk.len();
        let room = literal_bound.saturating_sub(block.len());
        if room == 0 {
            continue;
        }
        let step = rem.min(room);
        if let Some(stretched) = stretch_lz4_block(block, raw_chunk, step)? {
            *block = stretched;
            rem -= step;
        } else {
            let fallback = encode_lz4_literals_only_block(raw_chunk);
            if fallback.len() > block.len() && fallback.len() - block.len() <= rem {
                rem -= fallback.len() - block.len();
                *block = fallback;
            }
        }
    }

    // If rem is still > 0 (e.g. gap exceeds whole-image literals-only size), split the
    // last raw chunk into 1-byte literal chunks (6 bytes encoded = +5 net overhead)
    // followed by a final compressed-and-stretched tail block for the mod-5 remainder.
    if rem > 0
        && let Some((last_block, last_start, last_len)) = blocks.pop()
    {
        let raw_chunk = &content[last_start..last_start + last_len];
        let current_prefix_len: usize =
            8 + blocks.iter().map(|(b, _, _)| 4 + b.len()).sum::<usize>();
        let needed_tail_total = target_len - current_prefix_len;
        let _ = last_block;
        let mut lit_chunks = Vec::new();
        let mut offset = 0usize;
        let mut budget = needed_tail_total;
        while offset + 1 < raw_chunk.len() {
            let remaining_raw = raw_chunk.len() - offset;
            let tail_lit_encoded = 4 + 1 + lz4_extra_len(remaining_raw) + remaining_raw;
            if budget <= tail_lit_encoded {
                break;
            }
            if budget - tail_lit_encoded < 5 && remaining_raw >= 16 {
                break;
            }
            lit_chunks.push(encode_lz4_literals_only_block(&raw_chunk[offset..=offset]));
            offset += 1;
            budget -= 6;
        }
        let tail_raw = &raw_chunk[offset..];
        let mut tail_compressed = vec![0u8; lz4::block::compress_bound(tail_raw.len())?];
        let tail_csize = lz4::block::compress_to_buffer(
            tail_raw,
            Some(lz4::block::CompressionMode::HIGHCOMPRESSION(12)),
            false,
            &mut tail_compressed,
        )
        .context("cannot encode LZ4 tail sub-block")?;
        tail_compressed.truncate(tail_csize);
        let tail_block = if 4 + tail_csize == budget {
            tail_compressed
        } else if 4 + tail_csize < budget
            && let Some(stretched) =
                stretch_lz4_block(&tail_compressed, tail_raw, budget - (4 + tail_csize))?
        {
            stretched
        } else {
            let lit = encode_lz4_literals_only_block(tail_raw);
            if 4 + lit.len() == budget {
                lit
            } else {
                return Ok(None);
            }
        };
        lit_chunks.push(tail_block);
        let mut all_blocks: Vec<Vec<u8>> = blocks.into_iter().map(|(b, _, _)| b).collect();
        all_blocks.extend(lit_chunks);
        let assembled = assemble_lz4_legacy(&all_blocks, content.len())?;
        return Ok((assembled.len() == target_len).then_some(assembled));
    }

    let assembled = assemble_lz4_legacy(
        &blocks.into_iter().map(|(b, _, _)| b).collect::<Vec<_>>(),
        content.len(),
    )?;
    Ok((assembled.len() == target_len).then_some(assembled))
}

pub fn pad_payload_exact(
    format: PayloadFormat,
    content: &[u8],
    payload: &[u8],
    target_len: usize,
) -> Result<Option<Vec<u8>>> {
    match format {
        PayloadFormat::Gzip => pad_gzip_to_len(payload, target_len),
        PayloadFormat::Lz4Legacy => pad_lz4_legacy_to_len(content, payload, target_len),
    }
}

/// The kernel relocation table lives at the very end of the decompressed image:
/// three zero-terminated lists of 32-bit sign-extended addresses, which
/// `handle_relocations()` walks backwards from the last byte.
pub fn relocation_table_range(content: &[u8]) -> Result<(usize, usize)> {
    let length = content.len();
    ensure!(length >= 16, "decompressed image is too small");
    let mut position = length;
    for list in 0..3 {
        ensure!(position >= 4, "truncated kernel relocation table");
        let mut count = 0usize;
        while position >= 4 && read_i32(content, position - 4)? != 0 {
            position -= 4;
            count += 1;
        }
        ensure!(
            count > 0,
            "kernel relocation list {list} is empty; the image is not a relocatable kernel"
        );
        ensure!(
            position >= 4,
            "kernel relocation list {list} has no terminator"
        );
        position -= 4;
    }
    Ok((position, length))
}

// --- required symbols and patch sites -------------------------------------

#[derive(Clone, Copy, Debug)]
#[allow(clippy::struct_field_names)]
pub struct X86PatchSites {
    /// `kernel_init()` call to `async_synchronize_full()`.
    bootstrap_call: CallMatch,
    /// `load_module()` call to `strndup_user()`.
    strndup_call: CallMatch,
    /// `early_reserve_memory()` (or `setup_arch()`) call to `memblock_reserve()`.
    memblock_reserve_call: CallMatch,
}

pub fn decode_call_rel32(content: &[u8], offset: usize, address: u64) -> Option<u64> {
    if *content.get(offset)? != 0xe8 {
        return None;
    }
    let displacement = i64::from(read_i32(content, offset + 1).ok()?);
    address.checked_add_signed(5 + displacement)
}

/// `call rel32` (`e8`) is a signed 32 bit displacement after a 5 byte
/// instruction, and unlike `BL` it needs no alignment.
pub struct CallRel32;

impl BranchCodec for CallRel32 {
    const LENGTH: usize = 5;
    const ALIGNMENT: usize = 1;
    const NAME: &'static str = "call";

    fn decode(content: &[u8], offset: usize, address: u64) -> Option<u64> {
        decode_call_rel32(content, offset, address)
    }

    fn encode(source_address: u64, target_address: u64) -> Result<Vec<u8>> {
        let displacement = i128::from(target_address) - i128::from(source_address) - 5;
        let encoded = i32::try_from(displacement).with_context(|| {
            format!("relative branch 0x{source_address:x} -> 0x{target_address:x} is out of range")
        })?;
        let mut output = vec![0xe8, 0, 0, 0, 0];
        output[1..].copy_from_slice(&encoded.to_le_bytes());
        Ok(output)
    }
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

    let mut targets = symbol_addresses(symbols, &["memblock_reserve"]);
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
    let image_base = required.image_base();
    let mut async_targets = symbol_addresses(
        symbols,
        &[
            "async_synchronize_full",
            "async_synchronize_cookie_domain",
            "async_synchronize_full_domain",
        ],
    );
    async_targets.insert(required.get("async_synchronize_full").address);
    let mut strndup_targets = symbol_addresses(symbols, &["strndup_user"]);
    strndup_targets.insert(required.get("strndup_user").address);

    let bootstrap_call = find_unique_direct_call::<CallRel32>(
        layout,
        content,
        symbols,
        image_base,
        required.get("kernel_init"),
        &async_targets,
        "kernel_init async call",
        0x4000,
    )?;
    let strndup_call = find_unique_direct_call::<CallRel32>(
        layout,
        content,
        symbols,
        image_base,
        required.get("load_module"),
        &strndup_targets,
        "load_module strndup_user call",
        0x10000,
    )?;
    let memblock_reserve_call = find_memblock_reserve_call(layout, content, symbols, required)?;

    Ok(X86PatchSites {
        bootstrap_call,
        strndup_call,
        memblock_reserve_call,
    })
}

pub const fn is_x86_64_kernel_address(address: u64) -> bool {
    address >= 0xffff_ffff_8000_0000 && address.is_multiple_of(4096)
}

// --- stub CFG decoding & relocation (yaxpeax-x86) --------------------------

pub const STARTUP_64_OFFSET: usize = 0x200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReferenceKind {
    /// `disp32` of a RIP-relative operand, applied at `position`.
    RipRelative,
    /// `disp32` of a `[rbx+disp32]`/`[rbp+disp32]` operand.
    BaseRelative,
    /// `rel32` of a direct `call`/`jmp`/`jcc`, applied at `position`.
    RelativeBranch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StubReference {
    pub position: usize,
    pub kind: ReferenceKind,
    pub target_in_tail: bool,
}

#[derive(Debug)]
struct StubCfgAnalysis {
    references: Vec<StubReference>,
    stub_end_immediates: Vec<usize>,
    copy_count_position: Option<usize>,
}

fn find_lm_field_offset(
    blob: &[u8],
    inst_addr: usize,
    sink: &VecSink<long_mode::FieldDescription>,
    expected_val: i64,
    is_disp: bool,
) -> Option<usize> {
    for &(start, end, ref desc) in &sink.records {
        if end < start + 31 || !start.is_multiple_of(8) {
            continue;
        }
        let matched = match *desc.desc() {
            long_mode::InnerDescription::Number(label, value) => {
                let label_ok = if is_disp {
                    label == "displacement"
                } else {
                    label == "imm" || label == "4-byte immediate"
                };
                label_ok && value == expected_val
            }
            _ => false,
        };
        if !matched {
            continue;
        }
        let pos = inst_addr + (start / 8) as usize;
        if read_i32(blob, pos).ok() == Some(expected_val as i32) {
            return Some(pos);
        }
    }
    None
}

fn find_pm_field_offset(
    blob: &[u8],
    inst_addr: usize,
    sink: &VecSink<protected_mode::FieldDescription>,
    expected_val: i64,
    is_disp: bool,
) -> Option<usize> {
    for &(start, end, ref desc) in &sink.records {
        if end < start + 31 || !start.is_multiple_of(8) {
            continue;
        }
        let matched = match *desc.desc() {
            protected_mode::InnerDescription::Number(label, value) => {
                let label_ok = if is_disp {
                    label == "displacement"
                } else {
                    label == "imm" || label == "4-byte immediate"
                };
                label_ok && value == expected_val
            }
            _ => false,
        };
        if !matched {
            continue;
        }
        let pos = inst_addr + (start / 8) as usize;
        if read_i32(blob, pos).ok() == Some(expected_val as i32) {
            return Some(pos);
        }
    }
    None
}

fn lm_is_branch(opcode: long_mode::Opcode) -> bool {
    matches!(
        opcode,
        long_mode::Opcode::CALL
            | long_mode::Opcode::JMP
            | long_mode::Opcode::LOOPNZ
            | long_mode::Opcode::LOOPZ
            | long_mode::Opcode::LOOP
            | long_mode::Opcode::JRCXZ
    ) || opcode.condition().is_some()
}

const fn lm_terminates_fallthrough(opcode: long_mode::Opcode) -> bool {
    matches!(
        opcode,
        long_mode::Opcode::JMP
            | long_mode::Opcode::JMPF
            | long_mode::Opcode::RETURN
            | long_mode::Opcode::RETF
            | long_mode::Opcode::IRET
            | long_mode::Opcode::IRETD
            | long_mode::Opcode::IRETQ
            | long_mode::Opcode::HLT
            | long_mode::Opcode::UD2
            | long_mode::Opcode::Invalid
    )
}

fn pm_is_branch(opcode: protected_mode::Opcode) -> bool {
    matches!(
        opcode,
        protected_mode::Opcode::CALL
            | protected_mode::Opcode::JMP
            | protected_mode::Opcode::LOOPNZ
            | protected_mode::Opcode::LOOPZ
            | protected_mode::Opcode::LOOP
            | protected_mode::Opcode::JECXZ
            | protected_mode::Opcode::JCXZ
    ) || opcode.condition().is_some()
}

const fn pm_terminates_fallthrough(opcode: protected_mode::Opcode) -> bool {
    matches!(
        opcode,
        protected_mode::Opcode::JMP
            | protected_mode::Opcode::JMPF
            | protected_mode::Opcode::RETURN
            | protected_mode::Opcode::RETF
            | protected_mode::Opcode::IRET
            | protected_mode::Opcode::IRETD
            | protected_mode::Opcode::HLT
            | protected_mode::Opcode::UD2
            | protected_mode::Opcode::Invalid
    )
}

fn enqueue_cfg_target(
    target: u64,
    region_start: usize,
    region_end: usize,
    allow_tail_dispatch: bool,
    tail_start: usize,
    stub_end: usize,
    blob_len: usize,
    worklist: &mut VecDeque<usize>,
    tail_entries: &mut VecDeque<usize>,
) {
    if target >= region_start as u64 && target < region_end as u64 {
        worklist.push_back(target as usize);
    } else if allow_tail_dispatch
        && target >= tail_start as u64
        && target <= stub_end as u64
        && (target as usize) < blob_len
    {
        tail_entries.push_back(target as usize);
    }
}

const fn is_tracked_stub_target(
    target: u64,
    region_start: usize,
    region_end: usize,
    allow_tail: bool,
    tail_start: usize,
    stub_end: usize,
) -> bool {
    (target >= region_start as u64 && target < region_end as u64)
        || (allow_tail && target >= tail_start as u64 && target <= stub_end as u64)
}

fn walk_protected_mode_cfg(
    blob: &[u8],
    entry: usize,
    region_start: usize,
    region_end: usize,
    payload_offset: usize,
    tail_start: usize,
    stub_end: usize,
    visited: &mut [bool],
    tail_entries: &mut VecDeque<usize>,
    references: &mut Vec<StubReference>,
    stub_end_immediates: &mut Vec<usize>,
) {
    let decoder = protected_mode::InstDecoder::default();
    let mut inst = protected_mode::Instruction::default();
    let mut sink = VecSink::new();
    let mut worklist = VecDeque::new();
    if entry >= region_start && entry < region_end {
        worklist.push_back(entry);
    }

    while let Some(start_pc) = worklist.pop_front() {
        let mut pc = start_pc;
        let mut lea_targets: HashMap<u8, u64> = HashMap::new();
        let mut pushed_targets: Vec<Option<u64>> = Vec::new();

        while pc >= region_start && pc < region_end && !visited[pc] {
            visited[pc] = true;
            sink.records.clear();
            let mut reader = U8Reader::new(&blob[pc..region_end]);
            if decoder
                .decode_with_annotation(&mut inst, &mut reader, &mut sink)
                .is_err()
            {
                break;
            }
            let len = inst.len().to_const() as usize;
            if len == 0 || pc + len > region_end {
                break;
            }
            let opcode = inst.opcode();

            // Capture `subl $_end, %ebx` immediate in startup_32.
            if opcode == protected_mode::Opcode::SUB
                && inst.operand_count() >= 2
                && inst.operand(0)
                    == (protected_mode::Operand::Register {
                        reg: protected_mode::RegSpec::ebx(),
                    })
                && let protected_mode::Operand::ImmediateI32 { imm } = inst.operand(1)
                && usize::try_from(imm).is_ok_and(|v| v > payload_offset)
                && let Some(pos) = find_pm_field_offset(blob, pc, &sink, i64::from(imm), false)
            {
                stub_end_immediates.push(pos);
            }

            // Inspect `[ebx+disp32]` / `[ebp+disp32]` operands.
            let mut recorded_lea_target = None;
            for idx in 0..inst.operand_count() {
                if let protected_mode::Operand::Disp { base, disp } = inst.operand(idx)
                    && (base == protected_mode::RegSpec::ebx()
                        || base == protected_mode::RegSpec::ebp())
                {
                    let value = u64::from(disp as u32);
                    if value >= tail_start as u64
                        && value <= stub_end as u64
                        && let Some(pos) =
                            find_pm_field_offset(blob, pc, &sink, i64::from(disp), true)
                    {
                        references.push(StubReference {
                            position: pos,
                            kind: ReferenceKind::BaseRelative,
                            target_in_tail: true,
                        });
                    }
                    if opcode == protected_mode::Opcode::LEA
                        && inst.operand_count() >= 1
                        && let protected_mode::Operand::Register { reg } = inst.operand(0)
                        && is_tracked_stub_target(
                            value,
                            region_start,
                            region_end,
                            true,
                            tail_start,
                            stub_end,
                        )
                    {
                        recorded_lea_target = Some((reg.num(), value));
                    }
                }
            }
            if let Some((reg_num, target)) = recorded_lea_target {
                lea_targets.insert(reg_num, target);
            } else if opcode == protected_mode::Opcode::PUSH && inst.operand_count() >= 1 {
                let pushed = match inst.operand(0) {
                    protected_mode::Operand::Register { reg } => {
                        lea_targets.get(&reg.num()).copied()
                    }
                    _ => None,
                };
                pushed_targets.push(pushed);
            } else if opcode == protected_mode::Opcode::PUSHF {
                pushed_targets.push(None);
            } else if matches!(
                opcode,
                protected_mode::Opcode::POP | protected_mode::Opcode::POPF
            ) {
                pushed_targets.pop();
                if opcode == protected_mode::Opcode::POP
                    && inst.operand_count() >= 1
                    && let protected_mode::Operand::Register { reg } = inst.operand(0)
                {
                    lea_targets.remove(&reg.num());
                }
            } else if matches!(
                opcode,
                protected_mode::Opcode::RETF | protected_mode::Opcode::RETURN
            ) {
                if let Some(Some(target)) = pushed_targets.pop() {
                    enqueue_cfg_target(
                        target,
                        region_start,
                        region_end,
                        true,
                        tail_start,
                        stub_end,
                        blob.len(),
                        &mut worklist,
                        tail_entries,
                    );
                }
            } else if matches!(
                opcode,
                protected_mode::Opcode::JMP | protected_mode::Opcode::CALL
            ) && inst.operand_count() >= 1
                && let protected_mode::Operand::Register { reg } = inst.operand(0)
                && let Some(&target) = lea_targets.get(&reg.num())
            {
                enqueue_cfg_target(
                    target,
                    region_start,
                    region_end,
                    true,
                    tail_start,
                    stub_end,
                    blob.len(),
                    &mut worklist,
                    tail_entries,
                );
            } else if matches!(
                opcode,
                protected_mode::Opcode::MOV
                    | protected_mode::Opcode::LEA
                    | protected_mode::Opcode::XOR
                    | protected_mode::Opcode::ADD
                    | protected_mode::Opcode::SUB
            ) && inst.operand_count() >= 1
                && let protected_mode::Operand::Register { reg } = inst.operand(0)
            {
                lea_targets.remove(&reg.num());
            }

            // Direct branches.
            if pm_is_branch(opcode) && inst.operand_count() >= 1 {
                let target = match inst.operand(0) {
                    protected_mode::Operand::ImmediateI8 { imm } => {
                        Some(((pc as i64 + len as i64 + i64::from(imm)) as u64, None))
                    }
                    protected_mode::Operand::ImmediateI32 { imm } => {
                        let tgt = (pc as i64 + len as i64 + i64::from(imm)) as u64;
                        let pos = find_pm_field_offset(blob, pc, &sink, i64::from(imm), false);
                        Some((tgt, pos))
                    }
                    _ => None,
                };
                if let Some((target, imm_pos)) = target {
                    if target >= region_start as u64 && target < region_end as u64 {
                        worklist.push_back(target as usize);
                    } else if target >= tail_start as u64 && target <= stub_end as u64 {
                        if let Some(pos) = imm_pos {
                            references.push(StubReference {
                                position: pos,
                                kind: ReferenceKind::RelativeBranch,
                                target_in_tail: true,
                            });
                        }
                        if (target as usize) < blob.len() {
                            tail_entries.push_back(target as usize);
                        }
                    }
                }
            }

            if pm_terminates_fallthrough(opcode) {
                break;
            }
            pc += len;
        }
    }
}

fn walk_long_mode_cfg(
    blob: &[u8],
    entries: &[usize],
    region_start: usize,
    region_end: usize,
    is_head: bool,
    payload_offset: usize,
    tail_start: usize,
    stub_end: usize,
    visited: &mut [bool],
    tail_entries: &mut VecDeque<usize>,
    references: &mut Vec<StubReference>,
    stub_end_immediates: &mut Vec<usize>,
    copy_count_candidates: &mut Vec<usize>,
) {
    let decoder = long_mode::InstDecoder::default();
    let mut inst = long_mode::Instruction::default();
    let mut sink = VecSink::new();
    let mut worklist: VecDeque<usize> = entries
        .iter()
        .copied()
        .filter(|&e| e >= region_start && e < region_end)
        .collect();

    while let Some(start_pc) = worklist.pop_front() {
        let mut pc = start_pc;
        let mut lea_targets: HashMap<u8, u64> = HashMap::new();
        let mut pushed_targets: Vec<Option<u64>> = Vec::new();
        let mut last_mov_ecx_imm: Option<(usize, usize)> = None;
        let mut saw_shr_ecx_3_at: Option<usize> = None;

        while pc >= region_start && pc < region_end && !visited[pc] {
            visited[pc] = true;
            sink.records.clear();
            let mut reader = U8Reader::new(&blob[pc..region_end]);
            if decoder
                .decode_with_annotation(&mut inst, &mut reader, &mut sink)
                .is_err()
            {
                break;
            }
            let len = inst.len().to_const() as usize;
            if len == 0 || pc + len > region_end {
                break;
            }
            let opcode = inst.opcode();

            if is_head {
                // Capture `subl $_end, %ebx` in startup_64.
                if opcode == long_mode::Opcode::SUB
                    && inst.operand_count() >= 2
                    && inst.operand(0)
                        == (long_mode::Operand::Register {
                            reg: long_mode::RegSpec::ebx(),
                        })
                    && let long_mode::Operand::ImmediateI32 { imm } = inst.operand(1)
                    && usize::try_from(imm).is_ok_and(|v| v > payload_offset)
                    && let Some(pos) = find_lm_field_offset(blob, pc, &sink, i64::from(imm), false)
                {
                    stub_end_immediates.push(pos);
                }

                let is_cx_reg = |op| {
                    op == long_mode::Operand::Register {
                        reg: long_mode::RegSpec::ecx(),
                    } || op
                        == long_mode::Operand::Register {
                            reg: long_mode::RegSpec::rcx(),
                        }
                };
                // Capture `movl $copy_count, %ecx; shr[lq] $3, %[er]cx; std; rep movsq`.
                if opcode == long_mode::Opcode::MOV
                    && inst.operand_count() >= 2
                    && is_cx_reg(inst.operand(0))
                {
                    let imm_val = match inst.operand(1) {
                        long_mode::Operand::ImmediateI32 { imm } => Some(i64::from(imm)),
                        long_mode::Operand::ImmediateU32 { imm } => Some(i64::from(imm)),
                        _ => None,
                    };
                    if let Some(val) = imm_val
                        && let Some(pos) = find_lm_field_offset(blob, pc, &sink, val, false)
                    {
                        last_mov_ecx_imm = Some((pc, pos));
                        saw_shr_ecx_3_at = None;
                    }
                } else if opcode == long_mode::Opcode::SHR
                    && inst.operand_count() >= 2
                    && is_cx_reg(inst.operand(0))
                    && last_mov_ecx_imm.is_some_and(|(mov_pc, _)| pc.saturating_sub(mov_pc) <= 12)
                {
                    saw_shr_ecx_3_at = Some(pc);
                } else if opcode == long_mode::Opcode::MOVS
                    && let Some(shr_pc) = saw_shr_ecx_3_at
                    && pc.saturating_sub(shr_pc) <= 8
                    && let Some((_, pos)) = last_mov_ecx_imm
                {
                    copy_count_candidates.push(pos);
                }
            }

            // Inspect RIP-relative and `[rbx/rbp+disp32]` operands.
            let mut recorded_lea_target = None;
            for idx in 0..inst.operand_count() {
                if let long_mode::Operand::Disp { base, disp } = inst.operand(idx) {
                    if base == long_mode::RegSpec::rip() || base == long_mode::RegSpec::eip() {
                        let target = (pc as i64 + len as i64 + i64::from(disp)) as u64;
                        let crosses = if is_head {
                            target >= tail_start as u64 && target <= stub_end as u64
                        } else {
                            target < tail_start as u64
                        };
                        if crosses
                            && let Some(pos) =
                                find_lm_field_offset(blob, pc, &sink, i64::from(disp), true)
                        {
                            references.push(StubReference {
                                position: pos,
                                kind: ReferenceKind::RipRelative,
                                target_in_tail: is_head,
                            });
                        }
                        if opcode == long_mode::Opcode::LEA
                            && inst.operand_count() >= 1
                            && let long_mode::Operand::Register { reg } = inst.operand(0)
                            && is_tracked_stub_target(
                                target,
                                region_start,
                                region_end,
                                is_head,
                                tail_start,
                                stub_end,
                            )
                        {
                            recorded_lea_target = Some((reg.num(), target));
                        }
                    } else if is_head
                        && (base == long_mode::RegSpec::rbx()
                            || base == long_mode::RegSpec::rbp()
                            || base == long_mode::RegSpec::ebx()
                            || base == long_mode::RegSpec::ebp())
                    {
                        let value = u64::from(disp as u32);
                        if value >= tail_start as u64
                            && value <= stub_end as u64
                            && let Some(pos) =
                                find_lm_field_offset(blob, pc, &sink, i64::from(disp), true)
                        {
                            references.push(StubReference {
                                position: pos,
                                kind: ReferenceKind::BaseRelative,
                                target_in_tail: true,
                            });
                        }
                        if opcode == long_mode::Opcode::LEA
                            && inst.operand_count() >= 1
                            && let long_mode::Operand::Register { reg } = inst.operand(0)
                            && is_tracked_stub_target(
                                value,
                                region_start,
                                region_end,
                                true,
                                tail_start,
                                stub_end,
                            )
                        {
                            recorded_lea_target = Some((reg.num(), value));
                        }
                    }
                }
            }
            if let Some((reg_num, target)) = recorded_lea_target {
                lea_targets.insert(reg_num, target);
            } else if opcode == long_mode::Opcode::PUSH && inst.operand_count() >= 1 {
                let pushed = match inst.operand(0) {
                    long_mode::Operand::Register { reg } => lea_targets.get(&reg.num()).copied(),
                    _ => None,
                };
                pushed_targets.push(pushed);
            } else if opcode == long_mode::Opcode::PUSHF {
                pushed_targets.push(None);
            } else if matches!(opcode, long_mode::Opcode::POP | long_mode::Opcode::POPF) {
                pushed_targets.pop();
                if opcode == long_mode::Opcode::POP
                    && inst.operand_count() >= 1
                    && let long_mode::Operand::Register { reg } = inst.operand(0)
                {
                    lea_targets.remove(&reg.num());
                }
            } else if matches!(opcode, long_mode::Opcode::RETF | long_mode::Opcode::RETURN) {
                if let Some(Some(target)) = pushed_targets.pop() {
                    enqueue_cfg_target(
                        target,
                        region_start,
                        region_end,
                        is_head,
                        tail_start,
                        stub_end,
                        blob.len(),
                        &mut worklist,
                        tail_entries,
                    );
                }
            } else if matches!(opcode, long_mode::Opcode::JMP | long_mode::Opcode::CALL)
                && inst.operand_count() >= 1
                && let long_mode::Operand::Register { reg } = inst.operand(0)
                && let Some(&target) = lea_targets.get(&reg.num())
            {
                enqueue_cfg_target(
                    target,
                    region_start,
                    region_end,
                    is_head,
                    tail_start,
                    stub_end,
                    blob.len(),
                    &mut worklist,
                    tail_entries,
                );
            } else if matches!(
                opcode,
                long_mode::Opcode::MOV
                    | long_mode::Opcode::LEA
                    | long_mode::Opcode::XOR
                    | long_mode::Opcode::ADD
                    | long_mode::Opcode::SUB
            ) && inst.operand_count() >= 1
                && let long_mode::Operand::Register { reg } = inst.operand(0)
            {
                lea_targets.remove(&reg.num());
            }

            // Direct branches.
            if lm_is_branch(opcode) && inst.operand_count() >= 1 {
                let target = match inst.operand(0) {
                    long_mode::Operand::ImmediateI8 { imm } => {
                        Some(((pc as i64 + len as i64 + i64::from(imm)) as u64, None))
                    }
                    long_mode::Operand::ImmediateI32 { imm } => {
                        let tgt = (pc as i64 + len as i64 + i64::from(imm)) as u64;
                        let pos = find_lm_field_offset(blob, pc, &sink, i64::from(imm), false);
                        Some((tgt, pos))
                    }
                    _ => None,
                };
                if let Some((target, imm_pos)) = target {
                    if target >= region_start as u64 && target < region_end as u64 {
                        worklist.push_back(target as usize);
                    } else if is_head && target >= tail_start as u64 && target <= stub_end as u64 {
                        if let Some(pos) = imm_pos {
                            references.push(StubReference {
                                position: pos,
                                kind: ReferenceKind::RelativeBranch,
                                target_in_tail: true,
                            });
                        }
                        if (target as usize) < blob.len() {
                            tail_entries.push_back(target as usize);
                        }
                    } else if !is_head
                        && target < tail_start as u64
                        && let Some(pos) = imm_pos
                    {
                        references.push(StubReference {
                            position: pos,
                            kind: ReferenceKind::RelativeBranch,
                            target_in_tail: false,
                        });
                    }
                }
            }

            if lm_terminates_fallthrough(opcode) {
                break;
            }
            pc += len;
        }
    }
}

fn analyze_stub_cfg(
    blob: &[u8],
    payload_offset: usize,
    tail_start: usize,
    stub_end: usize,
) -> StubCfgAnalysis {
    let mut visited = vec![false; blob.len()];
    let mut tail_entries = VecDeque::new();
    let mut references = Vec::new();
    let mut stub_end_immediates = Vec::new();
    let mut copy_count_candidates = Vec::new();

    if payload_offset > STARTUP_64_OFFSET {
        walk_protected_mode_cfg(
            blob,
            0,
            0,
            STARTUP_64_OFFSET.min(payload_offset),
            payload_offset,
            tail_start,
            stub_end,
            &mut visited,
            &mut tail_entries,
            &mut references,
            &mut stub_end_immediates,
        );
        walk_long_mode_cfg(
            blob,
            &[STARTUP_64_OFFSET],
            STARTUP_64_OFFSET,
            payload_offset,
            true,
            payload_offset,
            tail_start,
            stub_end,
            &mut visited,
            &mut tail_entries,
            &mut references,
            &mut stub_end_immediates,
            &mut copy_count_candidates,
        );
    } else {
        walk_long_mode_cfg(
            blob,
            &[0],
            0,
            payload_offset,
            true,
            payload_offset,
            tail_start,
            stub_end,
            &mut visited,
            &mut tail_entries,
            &mut references,
            &mut stub_end_immediates,
            &mut copy_count_candidates,
        );
    }

    let initial_tail: Vec<usize> = tail_entries.into_iter().collect();
    let mut dummy_tail_entries = VecDeque::new();
    if !initial_tail.is_empty() && tail_start < blob.len() {
        walk_long_mode_cfg(
            blob,
            &initial_tail,
            tail_start,
            blob.len(),
            false,
            payload_offset,
            tail_start,
            stub_end,
            &mut visited,
            &mut dummy_tail_entries,
            &mut references,
            &mut stub_end_immediates,
            &mut copy_count_candidates,
        );
    }

    references.sort_by_key(|r| r.position);
    references.dedup_by_key(|r| r.position);
    stub_end_immediates.sort_unstable();
    stub_end_immediates.dedup();
    copy_count_candidates.sort_unstable();
    copy_count_candidates.dedup();

    StubCfgAnalysis {
        references,
        stub_end_immediates,
        copy_count_position: (copy_count_candidates.len() == 1).then(|| copy_count_candidates[0]),
    }
}

/// Every reference that crosses the payload boundary has to be adjusted when
/// the stub data after the payload moves.
#[cfg(test)]
#[allow(dead_code)]
pub fn collect_stub_references(
    blob: &[u8],
    payload_offset: usize,
    payload_length: usize,
    stub_end: usize,
) -> Result<Vec<StubReference>> {
    let tail_start = payload_offset + payload_length;
    ensure!(
        stub_end > tail_start,
        "compressed stub end 0x{stub_end:x} is not past the payload; unsupported layout"
    );
    Ok(analyze_stub_cfg(blob, payload_offset, tail_start, stub_end).references)
}

/// Positions of the immediates of the `subl $_end, %ebx` instructions in the
/// stub head, discovered via CFG decoding.
pub fn find_stub_end_immediates(blob: &[u8], payload_offset: usize) -> Result<Vec<usize>> {
    let analysis = analyze_stub_cfg(blob, payload_offset, blob.len(), blob.len());
    ensure!(
        !analysis.stub_end_immediates.is_empty(),
        "cannot recover the compressed stub's _end"
    );
    Ok(analysis.stub_end_immediates)
}

/// The stub stores `_end - startup_32` in `%ebx`; `_end` is the end of the
/// stub's own image and bounds every link-time offset.
pub fn find_stub_end(blob: &[u8], payload_offset: usize) -> Result<usize> {
    let mut matches = Vec::new();
    for position in find_stub_end_immediates(blob, payload_offset)? {
        matches.push(usize::try_from(read_u32(blob, position)?)?);
    }
    matches.sort_unstable();
    matches.dedup();
    let candidate = matches
        .first()
        .copied()
        .context("cannot recover the compressed stub's _end")?;
    ensure!(
        matches.len() == 1,
        "ambiguous compressed stub _end ({} candidates)",
        matches.len()
    );
    Ok(candidate)
}

/// `input_len`/`output_len` are two adjacent 32-bit values in the stub's
/// rodata: the compressed payload size and the decompressed image size.
pub fn find_stub_lengths(
    blob: &[u8],
    payload_offset: usize,
    payload_length: usize,
    old_content_length: usize,
) -> Result<usize> {
    let mut needle = Vec::with_capacity(8);
    needle.extend_from_slice(&u32::try_from(payload_length)?.to_le_bytes());
    needle.extend_from_slice(&u32::try_from(old_content_length)?.to_le_bytes());
    let mut matches = Vec::new();
    let mut search_from = payload_offset + payload_length;
    while let Some(position) = find_subslice(blob, &needle, search_from) {
        matches.push(position);
        search_from = position + 1;
    }
    ensure!(
        matches.len() == 1,
        "cannot uniquely locate the compressed stub's input_len/output_len ({} matches)",
        matches.len()
    );
    Ok(matches[0])
}

/// Round `value` up to the next multiple of `alignment`.
pub const fn align_up_signed(value: i64, alignment: i64) -> i64 {
    let remainder = value.rem_euclid(alignment);
    if remainder == 0 {
        value
    } else {
        value + (alignment - remainder)
    }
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

    let stub_end = find_stub_end(blob, payload_offset)?;
    let lengths_position =
        find_stub_lengths(blob, payload_offset, old_payload_length, old_content_length)?;

    let minimum_init_for = |shift: i64| -> Result<usize> {
        let new_stub_end = usize::try_from(i64::try_from(stub_end)? + shift)
            .context("relocated stub _end is negative")?;
        let margin = (new_content.len() >> INIT_SIZE_MARGIN_SHIFT) + INIT_SIZE_MARGIN_FIXED;
        Ok(align_up(
            new_content
                .len()
                .checked_add(margin)
                .context("init_size overflow")?
                .max(new_stub_end),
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

        let minimum_init_size = minimum_init_for(0)?;
        let init_floor = restore_target.map_or(header.init_size, |(_, orig)| orig);
        let new_init_size = init_floor.max(minimum_init_size);
        if new_init_size != header.init_size {
            write_u32(&mut image, INIT_SIZE_OFFSET, u32::try_from(new_init_size)?)?;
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
        let minimum_init_size = minimum_init_for(0)?;
        let new_init_size = header.init_size.max(minimum_init_size);
        if new_init_size != header.init_size {
            write_u32(&mut image, INIT_SIZE_OFFSET, u32::try_from(new_init_size)?)?;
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

    let old_tail_slot = old_payload_length + old_tail_padding;
    let delta = effective_payload.len() as i64 - old_tail_slot as i64;
    let shift = align_up_signed(delta, X86_PAGE_SIZE as i64);
    let padding = usize::try_from(shift - delta).context("stub padding overflow")?;

    let analysis = analyze_stub_cfg(blob, payload_offset, old_tail_start, stub_end);
    let copy_count_position = analysis
        .copy_count_position
        .context("cannot uniquely locate compressed stub copy count via CFG")?;
    ensure!(
        copy_count_position < payload_offset,
        "compressed stub copy loop is not in the stub head"
    );
    let copy_count = usize::try_from(read_u32(blob, copy_count_position)?)?;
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
        let mapped = if position < payload_offset {
            position as i64
        } else if position >= old_tail_start {
            position as i64 + shift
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

    let new_copy_count = i64::from(copy_count as i32) + shift;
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
    let minimum_init_size = minimum_init_for(shift)?;
    let init_floor = restore_target.map_or(header.init_size, |(_, orig)| orig);
    let new_init_size = init_floor.max(minimum_init_size);
    write_u32(&mut image, INIT_SIZE_OFFSET, u32::try_from(new_init_size)?)?;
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
    ensure!(
        image_end == usize::try_from(layout.kernel_total_size)?,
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

/// Names of the symbols whose bodies the kernel rewrites during early boot.
///
/// The SRSO/retbleed/retpoline mitigations *generate* thunks in those areas and
/// fill the remainder with `int3`, so a cave placed in their padding is gone by
/// the time the kernel calls it.  Every other `cc` run in `.text` is plain
/// alignment padding that nothing but the bootstrap executes.
pub fn is_runtime_patched_symbol(name: &str) -> bool {
    let name = name.trim_start_matches('_');
    ["srso", "retbleed", "retpoline", "thunk", "altinstr", "ibt"]
        .iter()
        .any(|marker| name.contains(marker))
}

/// Code the kernel rewrites during early boot.
///
/// `int3` padding looks free in the image, but the kernel copies real code into
/// parts of it: `apply_alternatives` writes replacement bodies over the recorded
/// sites, the retpoline/return/SRSO mitigations patch the addresses listed in
/// their site arrays, and kCFI builds indirect-call thunks.  A cave inside any
/// of those ranges is overwritten before the bootstrap is ever called, which is
/// exactly how `distribute_cfs_runtime` ended up executing `int3`.
pub struct BootPatchedRanges {
    ranges: Vec<(usize, usize)>,
}

impl BootPatchedRanges {
    /// Every recorded patch site, as content offsets.
    fn collect(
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

        // `struct alt_instr` layout queried via BTF (modern x86-64 kernels use 14 bytes:
        // `instr_offset @ +0`, `instrlen @ +12`, `replacementlen @ +13`).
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
                btf_alt.unwrap_or((14, 0, 12, 13));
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
        for (first, last, struct_name, field_name, default_size, site_len) in [
            (
                "__start___jump_table",
                "__stop___jump_table",
                "jump_entry",
                "code",
                16usize,
                8usize,
            ),
            (
                "__start_static_call_sites",
                "__stop_static_call_sites",
                "static_call_site",
                "addr",
                8usize,
                8usize,
            ),
        ] {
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
                btf_pv.unwrap_or((16, 0, 8, Some(9)));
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
        for (start_name, end_name) in [
            ("__retpoline_sites", "__retpoline_sites_end"),
            ("__return_sites", "__return_sites_end"),
            ("__srso_sites", "__srso_sites_end"),
            ("__start_ibt_endbr_seal", "__stop_ibt_endbr_seal"),
            ("__start_cfi_sites", "__stop_cfi_sites"),
        ] {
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

        ranges.sort_unstable();
        Self { ranges }
    }

    fn overlaps(&self, start: usize, end: usize) -> bool {
        self.ranges
            .iter()
            .any(|(low, high)| *low < end && start < *high)
    }
}

/// Find an executable `int3` padding cave inside `[start, end)` avoiding symbols,
/// runtime-patched regions, boot-patched ranges, and an optional exclusion window.
#[allow(clippy::too_many_arguments)]
fn find_x86_padding_cave(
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
    for (index, entry) in symbols.entries.iter().enumerate() {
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
        let next = symbols
            .entries
            .get(index + 1)
            .and_then(|next_entry| layout.content_offset_of(next_entry.address, image_base))
            .unwrap_or(end);
        if next > offset {
            patched.push((offset, next));
        }
    }
    starts.sort_unstable();
    patched.sort_unstable();

    let overlaps_avoid = |cand_start: usize, cand_end: usize| -> bool {
        avoid_range.is_some_and(|(a_start, a_end)| a_start < cand_end && cand_start < a_end)
    };

    let mut candidates: Vec<(usize, usize)> = Vec::new();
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

        let mut bounds = vec![run_start];
        bounds.extend(
            starts
                .iter()
                .copied()
                .filter(|offset| *offset > run_start && *offset < run_end),
        );
        bounds.push(run_end);

        for pair in bounds.windows(2) {
            let (gap_start, gap_end) = (pair[0], pair[1]);
            let mut floor = gap_start;
            for &(symbol_start, symbol_end) in &patched {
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

pub struct X86_64Relocator;
pub static X86_64_RELOCATOR: X86_64Relocator = X86_64Relocator;

impl BootstrapRelocator for X86_64Relocator {
    fn relocation_width(&self, relocation_type: u32) -> Result<usize> {
        match relocation_type {
            R_X86_64_64 | R_X86_64_PC64 => Ok(8),
            R_X86_64_PC32 | R_X86_64_PLT32 | R_X86_64_32 | R_X86_64_32S => Ok(4),
            _ => bail!("unsupported x86-64 bootstrap relocation {relocation_type}"),
        }
    }

    fn apply_relocation(&self, ctx: &mut RelocationContext<'_>) -> Result<()> {
        let value = i128::from(ctx.symbol_value) + i128::from(ctx.addend);
        let output_offset = ctx.output_offset;
        let place_address = ctx.place_address;
        let relocation_type = ctx.relocations[ctx.relocation_index].relocation_type;
        match relocation_type {
            R_X86_64_64 => {
                ensure!(
                    output_offset.is_multiple_of(8),
                    "unaligned R_X86_64_64 relocation"
                );
                write_u64(
                    ctx.output,
                    output_offset,
                    u64::try_from(value).context("R_X86_64_64 relocation overflow")?,
                )
            }
            R_X86_64_PC32 | R_X86_64_PLT32 => {
                let delta = value - i128::from(place_address);
                let encoded = i32::try_from(delta).context("R_X86_64_PC32 relocation overflow")?;
                write_u32(ctx.output, output_offset, encoded as u32)
            }
            R_X86_64_32 => {
                // `R_X86_64_32` zero extends, so the full unsigned range is valid;
                // `R_X86_64_32S` sign extends and only allows the signed half.
                // Constants like 0x8000_0000 are reachable through `movl`.
                let encoded = u32::try_from(value).context("R_X86_64_32 relocation overflow")?;
                write_u32(ctx.output, output_offset, encoded)
            }
            R_X86_64_32S => {
                let encoded = i32::try_from(value).context("R_X86_64_32S relocation overflow")?;
                write_u32(ctx.output, output_offset, encoded as u32)
            }
            R_X86_64_PC64 => {
                let delta = value - i128::from(place_address);
                write_u64(
                    ctx.output,
                    output_offset,
                    u64::try_from(delta).context("R_X86_64_PC64 relocation overflow")?,
                )
            }
            _ => bail!("unsupported x86-64 bootstrap relocation {relocation_type}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::struct_field_names)]
struct X86ContainerState {
    original_syssize: u32,
    original_init_size: u32,
    original_payload_length: u32,
    original_tail_bytes_after_payload: u32,
}

fn encode_x86_64_container_state(state: X86ContainerState) -> Vec<u8> {
    let mut out = Vec::with_capacity(16);
    out.extend_from_slice(&state.original_syssize.to_le_bytes());
    out.extend_from_slice(&state.original_init_size.to_le_bytes());
    out.extend_from_slice(&state.original_payload_length.to_le_bytes());
    out.extend_from_slice(&state.original_tail_bytes_after_payload.to_le_bytes());
    out
}

fn decode_x86_64_container_state(state: &[u8]) -> Result<X86ContainerState> {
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

pub struct X86_64Backend;
pub static X86_64_BACKEND: X86_64Backend = X86_64Backend;

struct X86_64Session {
    original: Vec<u8>,
    header: BzImageHeader,
    format: PayloadFormat,
    unpacked_content_len: usize,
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

struct X86_64Target {
    original: Vec<u8>,
    header: BzImageHeader,
    format: PayloadFormat,
    layout: KernelImageLayout,
    unpacked_content_len: usize,
    content_len: usize,
    old_tail_padding: usize,
}

impl ArchBackend for X86_64Backend {
    fn descriptor(&self) -> &'static ArchDescriptor {
        &X86_64_DESCRIPTOR
    }

    fn probe_raw_kernel(&self, data: &[u8]) -> bool {
        is_x86_bz_image(data)
    }

    fn relocator(&self) -> &'static dyn BootstrapRelocator {
        &X86_64_RELOCATOR
    }

    fn required_symbols(&self) -> &'static [RequiredSymbolSpec] {
        REQUIRED_SYMBOLS
    }

    fn kernel_address_validator(&self) -> fn(u64) -> bool {
        is_x86_64_kernel_address
    }

    fn unpack(&self, raw_kernel: &[u8]) -> Result<UnpackedContainer> {
        let header = BzImageHeader::parse(raw_kernel)?;
        let payload = get_slice(raw_kernel, header.payload_start(), header.payload_length)?;
        let format = detect_payload_format(payload)?;
        let content =
            decompress_payload(format, payload).context("cannot decompress the kernel payload")?;
        let unpacked_content_len = content.len();
        Ok(UnpackedContainer {
            content,
            session: Box::new(X86_64Session {
                original: raw_kernel.to_vec(),
                header,
                format,
                unpacked_content_len,
            }),
        })
    }

    fn verify_patched_site(&self, content: &[u8], site: &RestoreSite) -> Result<()> {
        let range = site.range()?;
        match site.kind {
            RestoreSiteKind::DirectCall => {
                if !is_branch::<CallRel32>(content, range.start) {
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

    fn undo_capsule_from_content(&self, content: &[u8], patched: &PatchedImage) -> Result<Vec<u8>> {
        let record = &patched.record;
        for site in &record.sites {
            self.verify_patched_site(content, site)?;
        }

        let mut restored = content.to_vec();
        record.apply(&mut restored)?;

        // Removing the capsule has to leave exactly the recorded payload behind:
        // the kernel relocation table stays at the very end of the image, so the
        // tail behind the capsule is its original self.
        let capsule_end = patched
            .capsule_offset
            .checked_add(patched.capsule_size)
            .context("capsule end overflow")?;
        let original_len = usize::try_from(record.original_content_len)?;
        let table_length = restored
            .len()
            .checked_sub(capsule_end)
            .context("capsule ends past the decompressed image")?;
        let relocation_start = original_len
            .checked_sub(table_length)
            .context("the recorded image is shorter than its relocation table")?;
        ensure!(
            relocation_start <= patched.capsule_offset,
            "the capsule overlaps the kernel relocation table"
        );
        let mut image = Vec::with_capacity(original_len);
        image.extend_from_slice(&restored[..relocation_start]);
        image.extend_from_slice(&restored[capsule_end..]);
        ensure!(
            image.len() == original_len,
            "restored image is 0x{:x} bytes, the record says 0x{original_len:x}",
            image.len()
        );
        let (recovered_relocation_start, _) = relocation_table_range(&image)?;
        ensure!(
            recovered_relocation_start == relocation_start,
            "the restored image does not end with the kernel relocation table"
        );
        record.verify(&image)?;
        Ok(image)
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

impl InjectionTarget for X86_64Target {
    fn validate_symbols(&self, required: &RequiredSymbols) -> Result<()> {
        validate_symbols(required, &self.layout)
    }

    fn analyze_and_plan(
        &self,
        content: &[u8],
        symbols: &SymbolMap,
        required: &RequiredSymbols,
        bootstrap_spec: BootstrapLayoutSpec,
        kernel_btf: Option<&KernelBtf>,
    ) -> Result<PatchPlan> {
        let image_base = required.image_base();
        let (relocation_start, _) = relocation_table_range(content)?;
        let capsule_offset = capsule_offset(&self.layout, required, relocation_start)?;
        let sites = analyze_patch_sites(&self.layout, content, symbols, required)?;

        let text_start =
            self.layout
                .offset_of(required.get("_stext").address, image_base, 0, "_stext")?;
        let text_end =
            self.layout
                .offset_of(required.get("_etext").address, image_base, 0, "_etext")?;
        ensure!(
            text_start < text_end && text_end <= content.len(),
            "cannot establish a permanent text range"
        );
        let boot_patched =
            BootPatchedRanges::collect(&self.layout, content, symbols, image_base, kernel_btf);

        // Try split placement (.text perm + .init.text tail) first, falling back to
        // combined .text cave if .init.text symbols or tail padding are absent or too small.
        let split_plan = (bootstrap_spec.init_size > 0)
            .then(|| -> Option<(usize, usize, u64, usize, usize, u64)> {
                let init_start_sym = symbols
                    .resolve("_sinittext")
                    .or_else(|_| symbols.resolve("__init_begin"))
                    .ok()?;
                let init_end_sym = symbols.resolve("_einittext").ok()?;
                let init_start = self
                    .layout
                    .content_offset_of(init_start_sym.address, image_base)?;
                let init_end = self
                    .layout
                    .content_offset_of(init_end_sym.address, image_base)?;
                if init_start >= init_end || init_end > content.len() {
                    return None;
                }
                let (perm_offset, perm_cave_size) = find_x86_padding_cave(
                    &self.layout,
                    content,
                    symbols,
                    &boot_patched,
                    image_base,
                    text_start,
                    text_end,
                    bootstrap_spec.perm_size,
                    false,
                    None,
                )?;
                let (init_offset, init_cave_size) = find_x86_padding_cave(
                    &self.layout,
                    content,
                    symbols,
                    &boot_patched,
                    image_base,
                    init_start,
                    init_end,
                    bootstrap_spec.init_size,
                    true,
                    Some((perm_offset, perm_offset + perm_cave_size)),
                )?;
                let perm_address = self.layout.address_of(perm_offset, image_base)?;
                let init_address = self.layout.address_of(init_offset, image_base)?;
                let delta = i128::from(init_address) - i128::from(perm_address);
                if i32::try_from(delta).is_err() {
                    return None;
                }
                Some((
                    perm_offset,
                    perm_cave_size,
                    perm_address,
                    init_offset,
                    init_cave_size,
                    init_address,
                ))
            })
            .flatten();

        let (
            code_offset,
            code_cave_size,
            code_address,
            init_code_offset,
            init_code_cave_size,
            init_code_address,
            mut caves,
        ) = if let Some((
            perm_offset,
            perm_cave_size,
            perm_address,
            init_offset,
            init_cave_size,
            init_address,
        )) = split_plan
        {
            (
                perm_offset,
                perm_cave_size,
                perm_address,
                Some(init_offset),
                Some(init_cave_size),
                Some(init_address),
                vec![
                    RestoreCave::single_byte(perm_offset, perm_cave_size, TEXT_PADDING_BYTE)?,
                    RestoreCave::single_byte(init_offset, init_cave_size, TEXT_PADDING_BYTE)?,
                ],
            )
        } else {
            let (code_offset, code_cave_size) = find_x86_padding_cave(
                &self.layout,
                content,
                symbols,
                &boot_patched,
                image_base,
                text_start,
                text_end,
                bootstrap_spec.total_size,
                false,
                None,
            )
            .context("cannot find an executable cave for the x86-64 bootstrap")?;
            let code_address = self
                .layout
                .address_of(code_offset, image_base)
                .context("bootstrap cave is not backed by the decompressed image")?;
            (
                code_offset,
                code_cave_size,
                code_address,
                None,
                None,
                None,
                vec![RestoreCave::single_byte(
                    code_offset,
                    code_cave_size,
                    TEXT_PADDING_BYTE,
                )?],
            )
        };
        caves.sort_by_key(|cave| cave.offset);

        let mut original_sites = Vec::with_capacity(3);
        for (offset, length) in [
            (sites.bootstrap_call.offset, sites.bootstrap_call.len),
            (sites.strndup_call.offset, sites.strndup_call.len),
            (
                sites.memblock_reserve_call.offset,
                sites.memblock_reserve_call.len,
            ),
        ] {
            original_sites.push(RestoreSite::new(
                RestoreSiteKind::DirectCall,
                offset,
                get_slice(content, offset, length)?,
            )?);
        }

        Ok(PatchPlan {
            capsule_offset,
            original_content: content.to_vec(),
            sites: original_sites,
            caves,
            code_offset,
            code_cave_size,
            code_address,
            init_code_offset,
            init_code_cave_size,
            init_code_address,
            async_synchronize_full_address: required.get("async_synchronize_full").address,
            strndup_user_address: required.get("strndup_user").address,
            memblock_reserve_address: required.get("memblock_reserve").address,
            extra_definitions: vec![
                ("ksu_image_base", image_base),
                (
                    "ksu_page_offset_base",
                    required.get("page_offset_base").address,
                ),
                ("ksu_phys_base", required.get("phys_base").address),
            ],
        })
    }

    fn reserve_extension(&self, required: &RequiredSymbols, capsule_end: usize) -> Result<usize> {
        reservation_extension(required, capsule_end)
    }

    fn apply_and_repack(
        &self,
        mut patched: Vec<u8>,
        plan: &PatchPlan,
        bootstrap: &LinkedBootstrap,
        capsule: &Capsule,
        _abi: &GkiAbi,
        reserve_extension: usize,
    ) -> Result<ContainerOutput> {
        let (relocation_start, _) = relocation_table_range(&patched)?;
        let image_base = plan
            .extra_definitions
            .iter()
            .find(|(key, _)| *key == "ksu_image_base")
            .map(|(_, value)| *value)
            .context("missing x86-64 image base")?;

        let mut ranges = vec![(
            plan.code_offset,
            plan.code_offset + bootstrap.data.len(),
            "bootstrap perm cave",
        )];
        if let (Some(init_offset), Some(init_data)) = (plan.init_code_offset, &bootstrap.init_data)
        {
            ranges.push((
                init_offset,
                init_offset + init_data.len(),
                "bootstrap init cave",
            ));
        }
        for site in &plan.sites {
            let range = site.range()?;
            ranges.push((range.start, range.end, "patch site"));
        }
        check_non_overlapping(&ranges)?;

        get_slice_mut(&mut patched, plan.code_offset, bootstrap.data.len())?
            .copy_from_slice(&bootstrap.data);
        if let (Some(init_offset), Some(init_data)) = (plan.init_code_offset, &bootstrap.init_data)
        {
            get_slice_mut(&mut patched, init_offset, init_data.len())?.copy_from_slice(init_data);
        }

        let call_targets = [
            bootstrap.entry_address,
            bootstrap.strndup_adapter_address,
            bootstrap.reserve_wrapper_address,
        ];
        ensure!(
            plan.sites.len() == call_targets.len(),
            "unexpected number of x86-64 patch sites ({})",
            plan.sites.len()
        );
        for (site, &target_address) in plan.sites.iter().zip(&call_targets) {
            let offset = usize::try_from(site.offset)?;
            match site.kind {
                RestoreSiteKind::DirectCall => {
                    let site_address = self
                        .layout
                        .address_of(offset, image_base)
                        .context("patch site is not backed by the decompressed image")?;
                    write_branch::<CallRel32>(&mut patched, offset, site_address, target_address)?;
                }
                RestoreSiteKind::Immediate | RestoreSiteKind::Custom => {
                    bail!("unexpected non-DirectCall restore site on x86-64");
                }
            }
        }

        // Insert the capsule before the kernel relocation table.
        let mut extended = Vec::with_capacity(patched.len() + capsule.data.len());
        extended.extend_from_slice(&patched[..relocation_start]);
        extended.resize(capsule.file_offset, 0);
        extended.extend_from_slice(&capsule.data);
        extended.extend_from_slice(&patched[relocation_start..]);

        let new_payload = compress_payload(self.format, &extended)?;
        let (rebuilt, repack_mode) = build_bz_image_with_request(&BzImageBuildRequest {
            original: &self.original,
            header: &self.header,
            format: self.format,
            old_content_length: self.unpacked_content_len,
            new_content: &extended,
            new_payload: &new_payload,
            old_tail_padding: self.old_tail_padding,
            restore_target: None,
        })?;
        let new_header = BzImageHeader::parse(&rebuilt)?;

        let cave_mode = if plan.init_code_offset.is_some() {
            "split(.text+.init.text)"
        } else {
            "combined(.text)"
        };
        let details = vec![
            (
                "Capsule",
                format!(
                    "offset 0x{:x}, {} bytes, reservation extension 0x{reserve_extension:x}",
                    capsule.file_offset,
                    capsule.data.len()
                ),
            ),
            (
                "Bootstrap",
                format!(
                    "{cave_mode}, perm 0x{:x} ({} B){}",
                    plan.code_offset,
                    bootstrap.data.len(),
                    plan.init_code_offset
                        .zip(bootstrap.init_data.as_ref())
                        .map_or(String::new(), |(off, data)| {
                            format!(", init 0x{off:x} ({} B)", data.len())
                        })
                ),
            ),
            (
                "Payload",
                format!(
                    "0x{:x} -> 0x{:x} bytes ({:?}, {repack_mode})",
                    self.header.payload_length, new_header.payload_length, self.format
                ),
            ),
            (
                "Image",
                format!(
                    "0x{:x} -> 0x{:x} bytes (syssize 0x{:x} -> 0x{:x}, init_size 0x{:x} -> 0x{:x})",
                    self.content_len,
                    extended.len(),
                    self.header.syssize,
                    new_header.syssize,
                    self.header.init_size,
                    new_header.init_size,
                ),
            ),
        ];
        Ok((rebuilt, details))
    }
}

/// Everything the x86-64 link definitions are derived from.
#[cfg(test)]
pub struct BootstrapDefinitions<'a> {
    pub required: &'a RequiredSymbols,
    pub capsule_offset: usize,
    pub capsule_size: usize,
    pub module_count: usize,
    pub capsule_args_offset: usize,
    pub capsule_args_size: usize,
    pub reserve_extension: usize,
    pub abi: &'a GkiAbi,
    pub printk_address: u64,
}

/// The definitions the embedded x86-64 bootstrap object is linked against.
#[cfg(test)]
pub fn bootstrap_definitions(context: &BootstrapDefinitions<'_>) -> BTreeMap<&'static str, u64> {
    let mut definitions = common_bootstrap_definitions(&CommonBootstrapParams {
        required: context.required,
        abi: context.abi,
        async_synchronize_full_address: context.required.get("async_synchronize_full").address,
        strndup_user_address: context.required.get("strndup_user").address,
        memblock_reserve_address: context.required.get("memblock_reserve").address,
        printk_address: context.printk_address,
        capsule_file_offset: context.capsule_offset,
        capsule_size: context.capsule_size,
        module_count: context.module_count,
        capsule_args_offset: context.capsule_args_offset,
        capsule_args_size: context.capsule_args_size,
        reserve_extension: context.reserve_extension,
    });
    definitions.insert(
        "ksu_page_offset_base",
        context.required.get("page_offset_base").address,
    );
    definitions.insert("ksu_phys_base", context.required.get("phys_base").address);
    definitions
}

#[cfg(test)]
pub mod tests {
    use super::*;

    use crate::bootstrap::assert_definition_contract;
    use crate::btf::{BTF_INT_SIGNED, BTF_KIND_INT, BTF_KIND_PTR, BTF_KIND_STRUCT};
    use crate::elf::{EM_X86_64, ExportedSymbolMap, collect_module_fixups};
    use crate::x86_64_layout::ProgramSegment;

    /// See the arm64 counterpart: the definitions and the object have to
    /// agree, because a definition that never reaches the linker is exactly
    /// how the capsule magic used to end up wrong.
    #[test]
    fn bootstrap_definitions_match_the_object() {
        let object = BootstrapObject::parse(BOOTSTRAP_X86_64_OBJECT, EM_X86_64).unwrap();
        let required = RequiredSymbols::synthetic(REQUIRED_SYMBOLS);
        let definitions = bootstrap_definitions(&BootstrapDefinitions {
            required: &required,
            capsule_offset: 0x31_0000,
            capsule_size: 0x4000,
            module_count: 2,
            capsule_args_offset: 0x100,
            capsule_args_size: 0x20,
            reserve_extension: 0x1000,
            abi: &GKI_ABI,
            printk_address: required.optional("_printk").expect("synthetic").address,
        });
        assert_definition_contract("x86-64", &object, &definitions);
        assert_ne!(definitions["ksu_ext_printk"], 0);

        let code_address = required.image_base() + 0x10_0000;
        let init_address = required.image_base() + 0x20_0000;
        let split_linked = object
            .link_split(code_address, init_address, &definitions, &X86_64_RELOCATOR)
            .expect("split linking should succeed");
        assert_eq!(split_linked.entry_address, init_address);
        assert_eq!(split_linked.strndup_adapter_address, code_address);
        let split_init = split_linked.init_data.expect("split init bytes");
        assert!(
            split_linked.reserve_wrapper_address >= init_address
                && split_linked.reserve_wrapper_address < init_address + split_init.len() as u64
        );

        // See the arm64 counterpart: a kernel without `printk` still has to
        // link, with the logger pointing at `ksu_no_printk`.
        let required = RequiredSymbols::synthetic_without_optionals(REQUIRED_SYMBOLS);
        let code_address = 0xffff_ff80_0000_0000;
        let init_address = 0xffff_ff80_0020_0000;
        let printk_address =
            bootstrap_printk_address(&required, &object, code_address, Some(init_address)).unwrap();
        let definitions = bootstrap_definitions(&BootstrapDefinitions {
            required: &required,
            capsule_offset: 0x31_0000,
            capsule_size: 0x4000,
            module_count: 2,
            capsule_args_offset: 0x100,
            capsule_args_size: 0x20,
            reserve_extension: 0x1000,
            abi: &GKI_ABI,
            printk_address,
        });
        assert!(required.optional("_printk").is_none());
        assert_definition_contract("x86-64 without printk", &object, &definitions);
        object
            .link_split(code_address, init_address, &definitions, &X86_64_RELOCATOR)
            .expect("a kernel without printk has to stay injectable (split)");
        let fallback_printk =
            bootstrap_printk_address(&required, &object, code_address, None).unwrap();
        let mut fallback_defs = definitions;
        fallback_defs.insert("ksu_ext_printk", fallback_printk);
        object
            .link(code_address, &fallback_defs, &X86_64_RELOCATOR)
            .expect("a kernel without printk has to stay injectable (combined)");
    }

    /// Verify `yaxpeax-x86` CFG decoding accurately handles trailing immediates,
    /// near conditional branches, non-branch `0x0f 0xb6` (`movzbl`), `0x66`
    /// operand-size overrides, `[ebx+disp32]`, and tail `startup_64` dispatch.
    #[test]
    fn yaxpeax_cfg_relocates_stub_and_avoids_heuristic_pitfalls() {
        let payload_offset = 0x300usize;
        let tail_start = 0x500usize;
        let stub_end = 0x620usize;
        let mut blob = vec![0x90_u8; stub_end];

        // --- Protected-mode startup_32 at 0x000..0x200 ---
        // 0x00: 81 eb <stub_end:u32>        subl $stub_end, %ebx
        blob[0x00] = 0x81;
        blob[0x01] = 0xeb;
        blob[0x02..0x06].copy_from_slice(&(stub_end as u32).to_le_bytes());
        // 0x06: 0f 85 <rel32 -> 0x20>       jnz 0x20 (near conditional branch in 32-bit mode)
        blob[0x06] = 0x0f;
        blob[0x07] = 0x85;
        blob[0x08..0x0c].copy_from_slice(&(0x20i32 - 0x0c).to_le_bytes());
        // 0x0c: 8b 83 <tail+0x10:u32>       movl tail_data(%ebx), %eax -> BaseRelative ref!
        blob[0x0c] = 0x8b;
        blob[0x0d] = 0x83;
        blob[0x0e..0x12].copy_from_slice(&((tail_start + 0x10) as u32).to_le_bytes());
        // 0x12: 66 b8 0f 85                 movw $0x850f, %ax (16-bit imm must NOT confuse CFG!)
        blob[0x12] = 0x66;
        blob[0x13] = 0xb8;
        blob[0x14] = 0x0f;
        blob[0x15] = 0x85;
        // 0x16: ea <0x200:u32> <0x10:u16>   ljmp $0x10, $startup_64 (protected -> long mode entry)
        blob[0x16] = 0xea;
        blob[0x17..0x1b].copy_from_slice(&(0x200u32).to_le_bytes());
        blob[0x1b..0x1d].copy_from_slice(&(0x10u16).to_le_bytes());
        // 0x20: 0f b6 05 <tail+0x20:u32>    movzbl (disp32), %eax (0f b6 must NOT be treated as branch!)
        blob[0x20] = 0x0f;
        blob[0x21] = 0xb6;
        blob[0x22] = 0x05;
        blob[0x23..0x27].copy_from_slice(&((tail_start + 0x20) as u32).to_le_bytes());
        // 0x27: c3                          ret
        blob[0x27] = 0xc3;

        // --- Long-mode startup_64 at 0x200..0x280 ---
        // 0x200: 81 3d <rel32 -> tail+0x40> <imm32 0x184c2102>  cmpl $0x184c2102, tail+0x40(%rip)
        blob[0x200] = 0x81;
        blob[0x201] = 0x3d;
        let disp: i32 = (tail_start + 0x40) as i32 - 0x20a;
        blob[0x202..0x206].copy_from_slice(&disp.to_le_bytes());
        blob[0x206..0x20a].copy_from_slice(&0x184c_2102_u32.to_le_bytes());
        // 0x20a: 48 8d 05 <rel32 -> tail+0x60>                 leaq tail+0x60(%rip), %rax
        blob[0x20a] = 0x48;
        blob[0x20b] = 0x8d;
        blob[0x20c] = 0x05;
        let lea_disp: i32 = (tail_start + 0x60) as i32 - 0x211;
        blob[0x20d..0x211].copy_from_slice(&lea_disp.to_le_bytes());
        // 0x211: b9 <0x500:u32>                                movl $0x500, %ecx
        blob[0x211] = 0xb9;
        blob[0x212..0x216].copy_from_slice(&0x500u32.to_le_bytes());
        // 0x216: 48 c1 e9 03                                   shrq $3, %rcx
        blob[0x216..0x21a].copy_from_slice(&[0x48, 0xc1, 0xe9, 0x03]);
        // 0x21a: f3 48 a5                                      rep movsq
        blob[0x21a..0x21d].copy_from_slice(&[0xf3, 0x48, 0xa5]);
        // 0x21d: ff e0                                         jmp *%rax (dispatches to tail+0x60!)
        blob[0x21d] = 0xff;
        blob[0x21e] = 0xe0;

        // --- Tail code at tail_start + 0x60 = 0x560 ---
        // 0x560: 48 8d 3d <rel32 -> head 0x280>                leaq 0x280(%rip), %rdi (tail -> head ref!)
        blob[0x560] = 0x48;
        blob[0x561] = 0x8d;
        blob[0x562] = 0x3d;
        let back_disp: i32 = 0x280i32 - 0x567;
        blob[0x563..0x567].copy_from_slice(&back_disp.to_le_bytes());
        // 0x567: c3                                            ret
        blob[0x567] = 0xc3;

        let analysis = analyze_stub_cfg(&blob, payload_offset, tail_start, stub_end);
        assert_eq!(analysis.stub_end_immediates, vec![0x02]);
        assert_eq!(analysis.copy_count_position, Some(0x212));
        let positions: Vec<(usize, ReferenceKind, bool)> = analysis
            .references
            .iter()
            .map(|r| (r.position, r.kind, r.target_in_tail))
            .collect();
        assert!(
            positions.contains(&(0x0e, ReferenceKind::BaseRelative, true)),
            "{positions:?}"
        );
        assert!(
            positions.contains(&(0x202, ReferenceKind::RipRelative, true)),
            "{positions:?}"
        );
        assert!(
            positions.contains(&(0x20d, ReferenceKind::RipRelative, true)),
            "{positions:?}"
        );
        assert!(
            positions.contains(&(0x563, ReferenceKind::RipRelative, false)),
            "{positions:?}"
        );
        assert!(!positions.iter().any(|(pos, _, _)| *pos == 0x23));
    }

    #[test]
    fn yaxpeax_cfg_follows_lret_transitions_and_stub_end_boundary() {
        let payload_offset = 0x300usize;
        let tail_start = 0x500usize;
        let stub_end = 0x620usize;
        let mut blob = vec![0x90_u8; stub_end];

        // --- Protected-mode startup_32 at 0x000..0x200 ---
        // 0x00: 6a 08                        push $0x8
        blob[0x00..0x02].copy_from_slice(&[0x6a, 0x08]);
        // 0x02: 8d 85 <0x20:u32>             leal 0x20(%ebp), %eax
        blob[0x02..0x04].copy_from_slice(&[0x8d, 0x85]);
        blob[0x04..0x08].copy_from_slice(&0x20u32.to_le_bytes());
        // 0x08: 50                           push %eax
        blob[0x08] = 0x50;
        // 0x09: cb                           lret (continues at 0x20)
        blob[0x09] = 0xcb;
        // 0x20: 81 eb <stub_end:u32>         subl $stub_end, %ebx
        blob[0x20..0x22].copy_from_slice(&[0x81, 0xeb]);
        blob[0x22..0x26].copy_from_slice(&(stub_end as u32).to_le_bytes());
        // 0x26: 8d 83 <stub_end:u32>         leal _end(%ebx), %eax (exact stub_end boundary)
        blob[0x26..0x28].copy_from_slice(&[0x8d, 0x83]);
        blob[0x28..0x2c].copy_from_slice(&(stub_end as u32).to_le_bytes());
        // 0x2c: ea <0x200:u32> <0x10:u16>    ljmp $0x10, $startup_64
        blob[0x2c] = 0xea;
        blob[0x2d..0x31].copy_from_slice(&0x200u32.to_le_bytes());
        blob[0x31..0x33].copy_from_slice(&0x10u16.to_le_bytes());

        // --- Long-mode startup_64 at 0x200..0x300 ---
        // 0x200: 6a 10                       push $0x10
        blob[0x200..0x202].copy_from_slice(&[0x6a, 0x10]);
        // 0x202: 48 8d 05 03 00 00 00        leaq 0x3(%rip), %rax -> 0x20c
        blob[0x202..0x209].copy_from_slice(&[0x48, 0x8d, 0x05, 0x03, 0x00, 0x00, 0x00]);
        // 0x209: 50                          push %rax
        blob[0x209] = 0x50;
        // 0x20a: 48 cb                       lretq (reloads %cs and continues at 0x20c)
        blob[0x20a..0x20c].copy_from_slice(&[0x48, 0xcb]);
        // 0x20c: 48 8d 35 <rel32 -> stub_end> leaq _end(%rip), %rsi (exact stub_end boundary)
        blob[0x20c..0x20f].copy_from_slice(&[0x48, 0x8d, 0x35]);
        let end_disp: i32 = stub_end as i32 - 0x213;
        blob[0x20f..0x213].copy_from_slice(&end_disp.to_le_bytes());
        // 0x213: b9 <0x600:u32>              movl $0x600, %ecx
        blob[0x213] = 0xb9;
        blob[0x214..0x218].copy_from_slice(&0x600u32.to_le_bytes());
        // 0x218: 48 c1 e9 03                 shrq $3, %rcx
        blob[0x218..0x21c].copy_from_slice(&[0x48, 0xc1, 0xe9, 0x03]);
        // 0x21c: f3 48 a5                    rep movsq
        blob[0x21c..0x21f].copy_from_slice(&[0xf3, 0x48, 0xa5]);
        // 0x21f: 6a 10                       push $0x10
        blob[0x21f..0x221].copy_from_slice(&[0x6a, 0x10]);
        // 0x221: 48 8d 85 <0x560:u32>        leaq .Lrelocated(%rbp), %rax
        blob[0x221..0x224].copy_from_slice(&[0x48, 0x8d, 0x85]);
        blob[0x224..0x228].copy_from_slice(&0x560u32.to_le_bytes());
        // 0x228: 50                          push %rax
        blob[0x228] = 0x50;
        // 0x229: 48 cb                       lretq (dispatches to tail 0x560)
        blob[0x229..0x22b].copy_from_slice(&[0x48, 0xcb]);

        // --- Tail code at 0x560 ---
        // 0x560: 48 8d 3d <rel32 -> 0x280>   leaq 0x280(%rip), %rdi
        blob[0x560..0x563].copy_from_slice(&[0x48, 0x8d, 0x3d]);
        let back_disp: i32 = 0x280i32 - 0x567;
        blob[0x563..0x567].copy_from_slice(&back_disp.to_le_bytes());
        // 0x567: c3                          ret
        blob[0x567] = 0xc3;

        let analysis = analyze_stub_cfg(&blob, payload_offset, tail_start, stub_end);
        assert_eq!(analysis.stub_end_immediates, vec![0x22]);
        assert_eq!(analysis.copy_count_position, Some(0x214));
        let positions: Vec<(usize, ReferenceKind, bool)> = analysis
            .references
            .iter()
            .map(|r| (r.position, r.kind, r.target_in_tail))
            .collect();
        assert!(
            positions.contains(&(0x28, ReferenceKind::BaseRelative, true)),
            "{positions:?}"
        );
        assert!(
            positions.contains(&(0x20f, ReferenceKind::RipRelative, true)),
            "{positions:?}"
        );
        assert!(
            positions.contains(&(0x224, ReferenceKind::BaseRelative, true)),
            "{positions:?}"
        );
        assert!(
            positions.contains(&(0x563, ReferenceKind::RipRelative, false)),
            "{positions:?}"
        );
    }

    #[test]
    fn pad_gzip_and_lz4_legacy_exact_gaps() {
        let mut raw = vec![0_u8; 0x3000];
        for (i, byte) in raw.iter_mut().enumerate() {
            *byte = ((i * 73 + (i >> 5) * 19) & 0xff) as u8;
        }
        for format in [PayloadFormat::Gzip, PayloadFormat::Lz4Legacy] {
            let compressed = compress_payload(format, &raw).unwrap();
            assert_eq!(decompress_payload(format, &compressed).unwrap(), raw);
            for gap in [0usize, 1, 2, 3, 15, 16, 270, 4096] {
                let target_len = compressed.len() + gap;
                let padded = pad_payload_exact(format, &raw, &compressed, target_len)
                    .unwrap()
                    .unwrap_or_else(|| panic!("{format:?} failed to pad by {gap} bytes"));
                assert_eq!(padded.len(), target_len, "{format:?} gap={gap}");
                let decoded = decompress_payload(format, &padded).unwrap();
                assert_eq!(decoded, raw, "{format:?} decode mismatch gap={gap}");
            }
        }
    }

    #[test]
    fn zero_shift_and_cfg_multi_round_restore_have_no_page_leak() {
        let setup_size = 0x1000usize;
        let payload_offset = 0x300usize;
        let mut raw_content = vec![0_u8; 0x3000];
        let mut x = 0x1234_5678_u32;
        for byte in &mut raw_content[..0x1800] {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            *byte = (x >> 16) as u8;
        }

        for format in [PayloadFormat::Gzip, PayloadFormat::Lz4Legacy] {
            let payload = compress_payload(format, &raw_content).unwrap();
            let tail_len = 0x100usize;
            let tail_start = payload_offset + payload.len();
            let stub_end = tail_start + tail_len;

            let mut bz = vec![0_u8; setup_size + stub_end];
            // Minimal valid x86 bzImage setup header
            write_u32(&mut bz, SYSSIZE_OFFSET, stub_end.div_ceil(16) as u32).unwrap();
            bz[SETUP_SECTS_OFFSET] = ((setup_size / 512) - 1) as u8;
            bz[BOOT_FLAG_OFFSET..BOOT_FLAG_OFFSET + 2].copy_from_slice(&BOOT_FLAG.to_le_bytes());
            bz[HEADER_MAGIC_OFFSET..HEADER_MAGIC_OFFSET + 4].copy_from_slice(HEADER_MAGIC);
            bz[HEADER_VERSION_OFFSET..HEADER_VERSION_OFFSET + 2]
                .copy_from_slice(&MINIMUM_HEADER_VERSION.to_le_bytes());
            write_u32(&mut bz, PAYLOAD_OFFSET_OFFSET, payload_offset as u32).unwrap();
            write_u32(&mut bz, PAYLOAD_LENGTH_OFFSET, payload.len() as u32).unwrap();
            let orig_init_size = 0x40_0000usize;
            write_u32(&mut bz, INIT_SIZE_OFFSET, orig_init_size as u32).unwrap();

            let blob = &mut bz[setup_size..];
            // startup_32 at 0x00: subl $stub_end, %ebx ; movl tail_data(%ebx), %eax ; ljmp $0x10, $0x200
            blob[0x00] = 0x81;
            blob[0x01] = 0xeb;
            blob[0x02..0x06].copy_from_slice(&(stub_end as u32).to_le_bytes());
            blob[0x06] = 0x8b;
            blob[0x07] = 0x83;
            blob[0x08..0x0c].copy_from_slice(&((tail_start + 0x20) as u32).to_le_bytes());
            blob[0x0c] = 0xea;
            blob[0x0d..0x11].copy_from_slice(&0x200u32.to_le_bytes());
            blob[0x11..0x13].copy_from_slice(&0x10u16.to_le_bytes());
            // startup_64 at 0x200: movl $copy_len, %ecx ; shrq $3, %rcx ; rep movsq ; leaq tail+0x40(%rip), %rax ; jmp *%rax
            blob[0x200] = 0xb9;
            blob[0x201..0x205].copy_from_slice(&(tail_start as u32).to_le_bytes());
            blob[0x205..0x209].copy_from_slice(&[0x48, 0xc1, 0xe9, 0x03]);
            blob[0x209..0x20c].copy_from_slice(&[0xf3, 0x48, 0xa5]);
            blob[0x20c] = 0x48;
            blob[0x20d] = 0x8d;
            blob[0x20e] = 0x05;
            let jmp_disp = (tail_start + 0x40) as i32 - 0x213;
            blob[0x20f..0x213].copy_from_slice(&jmp_disp.to_le_bytes());
            blob[0x213] = 0xff;
            blob[0x214] = 0xe0;

            blob[payload_offset..tail_start].copy_from_slice(&payload);
            // Tail holds lengths at tail_start+0x10 and entry code at tail_start+0x40
            write_u32(blob, tail_start + 0x10, payload.len() as u32).unwrap();
            write_u32(blob, tail_start + 0x14, raw_content.len() as u32).unwrap();
            blob[tail_start + 0x40] = 0xc3;

            let orig_header = BzImageHeader::parse(&bz).unwrap();
            let orig_state = X86ContainerState {
                original_syssize: orig_header.syssize as u32,
                original_init_size: orig_header.init_size as u32,
                original_payload_length: orig_header.payload_length as u32,
                original_tail_bytes_after_payload: tail_len as u32,
            };

            // 1. Shrink/same-size payload -> zero-shift fast path.
            let mut smaller = raw_content.clone();
            smaller[..0x1000].fill(0);
            let small_payload = compress_payload(format, &smaller).unwrap();
            assert!(small_payload.len() < payload.len());
            let (zs_image, zs_mode) = build_bz_image_with_request(&BzImageBuildRequest {
                original: &bz,
                header: &orig_header,
                format,
                old_content_length: raw_content.len(),
                new_content: &smaller,
                new_payload: &small_payload,
                old_tail_padding: 0,
                restore_target: None,
            })
            .unwrap();
            assert_eq!(zs_mode, "zero-shift");
            assert_eq!(zs_image.len(), bz.len());
            let zs_hdr = BzImageHeader::parse(&zs_image).unwrap();
            assert_eq!(
                decompress_payload(
                    format,
                    get_slice(&zs_image, zs_hdr.payload_start(), zs_hdr.payload_length).unwrap(),
                )
                .unwrap(),
                smaller
            );

            // 2. Grow payload -> cfg-relocate shifts tail by +4096.
            let mut grown = raw_content.clone();
            for i in 0..0x2000usize {
                grown.push((((i * 97) ^ (i >> 3)) & 0xff) as u8);
            }
            let grown_payload = compress_payload(format, &grown).unwrap();
            let (p1, mode1) = build_bz_image_with_request(&BzImageBuildRequest {
                original: &bz,
                header: &orig_header,
                format,
                old_content_length: raw_content.len(),
                new_content: &grown,
                new_payload: &grown_payload,
                old_tail_padding: 0,
                restore_target: None,
            })
            .unwrap();
            assert_eq!(mode1, "cfg-relocate");
            let p1_hdr = BzImageHeader::parse(&p1).unwrap();
            let p1_pad = (p1.len() - p1_hdr.setup_size)
                - (p1_hdr.payload_offset + p1_hdr.payload_length)
                - usize::try_from(orig_state.original_tail_bytes_after_payload).unwrap();
            assert!(p1_hdr.init_size >= orig_init_size);

            // 3. Re-patch with an even slightly different payload that fits in existing slack -> zero-shift!
            let (repatched, repatch_mode) = build_bz_image_with_request(&BzImageBuildRequest {
                original: &p1,
                header: &p1_hdr,
                format,
                old_content_length: grown.len(),
                new_content: &grown,
                new_payload: &grown_payload,
                old_tail_padding: p1_pad,
                restore_target: None,
            })
            .unwrap();
            assert_eq!(repatch_mode, "zero-shift");
            assert_eq!(repatched, p1);

            // 4. Restore back to clean image -> 0 extra 4 KiB page leak, exact original syssize & init_size.
            let (restored, _restore_mode) = build_bz_image_with_request(&BzImageBuildRequest {
                original: &p1,
                header: &p1_hdr,
                format,
                old_content_length: grown.len(),
                new_content: &raw_content,
                new_payload: &payload,
                old_tail_padding: p1_pad,
                restore_target: Some((
                    orig_state.original_payload_length as usize,
                    orig_state.original_init_size as usize,
                )),
            })
            .unwrap();
            assert_eq!(restored.len(), bz.len(), "{format:?}: page leak on restore");
            let rest_hdr = BzImageHeader::parse(&restored).unwrap();
            assert_eq!(rest_hdr.syssize, orig_header.syssize);
            assert_eq!(rest_hdr.init_size, orig_header.init_size);
        }
    }

    #[test]
    fn find_memblock_reserve_call_handles_early_and_setup_arch() {
        let base = 0xffff_ffff_8100_0000u64;
        let memblock_reserve_va = base + 0x1000;
        let early_reserve_va = base + 0x200;
        let setup_arch_va = base + 0x400;
        let reserve_end_va = base + 0x900;

        let mut content = vec![0x90_u8; 0x800];
        let layout = identity_layout(content.len());

        let write_call = |buf: &mut [u8], off: usize, target_va: u64| {
            let site_va = base + off as u64;
            let bytes = CallRel32::encode(site_va, target_va).unwrap();
            buf[off..off + 5].copy_from_slice(&bytes);
        };

        // Case 1: early_reserve_memory exists with a single call to memblock_reserve.
        write_call(&mut content, 0x220, memblock_reserve_va);
        // Multiple calls inside setup_arch: one unrelated, one near lea __end_of_kernel_reserve(%rip).
        write_call(&mut content, 0x410, memblock_reserve_va);
        // 0x440: 48 8d 05 <disp32 to reserve_end_va>
        content[0x440] = 0x48;
        content[0x441] = 0x8d;
        content[0x442] = 0x05;
        let disp = (reserve_end_va as i64 - (base + 0x447) as i64) as i32;
        content[0x443..0x447].copy_from_slice(&disp.to_le_bytes());
        write_call(&mut content, 0x450, memblock_reserve_va);

        let base_symbols = vec![
            MapSymbol {
                address: base,
                name: "_text".into(),
            },
            MapSymbol {
                address: base + 0x10,
                name: "_stext".into(),
            },
            MapSymbol {
                address: setup_arch_va,
                name: "setup_arch".into(),
            },
            MapSymbol {
                address: base + 0x100,
                name: "kernel_init".into(),
            },
            MapSymbol {
                address: base + 0x120,
                name: "async_synchronize_full".into(),
            },
            MapSymbol {
                address: base + 0x140,
                name: "load_module".into(),
            },
            MapSymbol {
                address: base + 0x160,
                name: "strndup_user".into(),
            },
            MapSymbol {
                address: base + 0x180,
                name: "vmalloc".into(),
            },
            MapSymbol {
                address: base + 0x1a0,
                name: "memcpy".into(),
            },
            MapSymbol {
                address: base + 0x1c0,
                name: "kstrdup".into(),
            },
            MapSymbol {
                address: base + 0x1e0,
                name: "linux_banner".into(),
            },
            MapSymbol {
                address: base + 0x1f0,
                name: "page_offset_base".into(),
            },
            MapSymbol {
                address: base + 0x1f8,
                name: "phys_base".into(),
            },
            MapSymbol {
                address: reserve_end_va,
                name: "__end_of_kernel_reserve".into(),
            },
            MapSymbol {
                address: memblock_reserve_va,
                name: "memblock_reserve".into(),
            },
            MapSymbol {
                address: base + 0x7e0,
                name: "_etext".into(),
            },
            MapSymbol {
                address: base + 0x7f0,
                name: "_end".into(),
            },
        ];

        let mut early_list = base_symbols.clone();
        early_list.push(MapSymbol {
            address: early_reserve_va,
            name: "early_reserve_memory".into(),
        });
        early_list.sort_by_key(|s| s.address);
        let symbols_early = SymbolMap::new(early_list).unwrap();
        let req_early = RequiredSymbols::resolve(REQUIRED_SYMBOLS, &symbols_early).unwrap();
        let m1 = find_memblock_reserve_call(&layout, &content, &symbols_early, &req_early).unwrap();
        assert_eq!(m1.offset, 0x220);

        // Case 2: early_reserve_memory inlined -> fallback to setup_arch disambiguation.
        let mut inlined_list = base_symbols;
        inlined_list.sort_by_key(|s| s.address);
        let symbols_inlined = SymbolMap::new(inlined_list).unwrap();
        let req_inlined = RequiredSymbols::resolve(REQUIRED_SYMBOLS, &symbols_inlined).unwrap();
        let m2 =
            find_memblock_reserve_call(&layout, &content, &symbols_inlined, &req_inlined).unwrap();
        assert_eq!(m2.offset, 0x450);
    }

    type SyntheticBtfStruct<'a> = (&'a str, u32, &'a [(&'a str, u32, u32)]);

    fn make_synthetic_btf(extra_structs: &[SyntheticBtfStruct<'_>]) -> Vec<u8> {
        // BTF header (24 bytes) + type section + string section
        let mut strings = vec![0u8];
        let mut add_str = |s: &str| -> u32 {
            let off = strings.len() as u32;
            strings.extend_from_slice(s.as_bytes());
            strings.push(0);
            off
        };
        let mut types = Vec::<u8>::new();
        // Type 1: s32 (4 bytes)
        let s32_name = add_str("s32");
        types.extend_from_slice(&s32_name.to_le_bytes());
        types.extend_from_slice(&(u32::from(BTF_KIND_INT) << 24).to_le_bytes());
        types.extend_from_slice(&4u32.to_le_bytes());
        types.extend_from_slice(&((BTF_INT_SIGNED << 24) | 32).to_le_bytes());
        // Type 2: void * (8 bytes ptr -> type 0)
        types.extend_from_slice(&0u32.to_le_bytes());
        types.extend_from_slice(&(u32::from(BTF_KIND_PTR) << 24).to_le_bytes());
        types.extend_from_slice(&0u32.to_le_bytes());
        // Type 3: u8 (1 byte)
        let u8_name = add_str("u8");
        types.extend_from_slice(&u8_name.to_le_bytes());
        types.extend_from_slice(&(u32::from(BTF_KIND_INT) << 24).to_le_bytes());
        types.extend_from_slice(&1u32.to_le_bytes());
        types.extend_from_slice(&8u32.to_le_bytes());

        for &(struct_name, struct_size, fields) in extra_structs {
            let name_off = add_str(struct_name);
            let info = (u32::from(BTF_KIND_STRUCT) << 24) | (fields.len() as u32);
            types.extend_from_slice(&name_off.to_le_bytes());
            types.extend_from_slice(&info.to_le_bytes());
            types.extend_from_slice(&struct_size.to_le_bytes());
            for &(fname, ftype, fbit_off) in fields {
                let fn_off = add_str(fname);
                types.extend_from_slice(&fn_off.to_le_bytes());
                types.extend_from_slice(&ftype.to_le_bytes());
                types.extend_from_slice(&fbit_off.to_le_bytes());
            }
        }

        let mut blob = Vec::new();
        blob.extend_from_slice(&0xeb9f_u16.to_le_bytes()); // BTF_MAGIC
        blob.push(1); // version
        blob.push(0); // flags
        blob.extend_from_slice(&24u32.to_le_bytes()); // hdr_len
        blob.extend_from_slice(&0u32.to_le_bytes()); // type_off
        blob.extend_from_slice(&(types.len() as u32).to_le_bytes()); // type_len
        blob.extend_from_slice(&(types.len() as u32).to_le_bytes()); // str_off
        blob.extend_from_slice(&(strings.len() as u32).to_le_bytes()); // str_len
        blob.extend_from_slice(&types);
        blob.extend_from_slice(&strings);
        blob
    }

    #[test]
    fn boot_patched_ranges_uses_btf_and_excludes_new_sections() {
        const BASE: u64 = 0xffff_ffff_8100_0000;
        let mut content = vec![0x90_u8; 0x8000];
        // Two candidate caves in .text: 0x1000..0x1800 and 0x2000..0x2800
        content[0x1000..0x1800].fill(TEXT_PADDING_BYTE);
        content[0x2000..0x2800].fill(TEXT_PADDING_BYTE);
        content[0x3000..0x3800].fill(TEXT_PADDING_BYTE);

        // Synthetic 16-byte custom alt_instr at 0x6000: instr_offset @ +0, instrlen @ +14, replacementlen @ +15
        let alt_off = 0x6000usize;
        let alt_disp = 0x1100i32 - alt_off as i32;
        write_u32(&mut content, alt_off, alt_disp as u32).unwrap();
        content[alt_off + 14] = 8;
        content[alt_off + 15] = 8;

        // __start_ibt_endbr_seal points into 0x2100 inside second cave
        let ibt_off = 0x6100usize;
        let ibt_disp = 0x2100i32 - ibt_off as i32;
        write_u32(&mut content, ibt_off, ibt_disp as u32).unwrap();

        let btf_bytes = make_synthetic_btf(&[(
            "alt_instr",
            16,
            &[
                ("instr_offset", 1, 0),
                ("instrlen", 3, 14 * 8),
                ("replacementlen", 3, 15 * 8),
            ],
        )]);
        let btf = KernelBtf {
            file_offset: 0,
            size: btf_bytes.len(),
            type_count: 4,
            pointer_size: 8,
            blob: btf_bytes,
            ..Default::default()
        };
        let alt_layout = btf
            .struct_layout("alt_instr", &["instr_offset", "instrlen", "replacementlen"])
            .unwrap();
        assert_eq!(alt_layout.size, 16);
        assert_eq!(alt_layout.fields["instrlen"].offset, 14);

        let symbols = SymbolMap::new(vec![
            MapSymbol {
                address: BASE,
                name: "_stext".into(),
            },
            MapSymbol {
                address: BASE + 0x5000,
                name: "_etext".into(),
            },
            MapSymbol {
                address: BASE + alt_off as u64,
                name: "__alt_instructions".into(),
            },
            MapSymbol {
                address: BASE + (alt_off + 16) as u64,
                name: "__alt_instructions_end".into(),
            },
            MapSymbol {
                address: BASE + ibt_off as u64,
                name: "__start_ibt_endbr_seal".into(),
            },
            MapSymbol {
                address: BASE + (ibt_off + 4) as u64,
                name: "__stop_ibt_endbr_seal".into(),
            },
            MapSymbol {
                address: BASE + 0x3000,
                name: "hypercall_page".into(),
            },
        ])
        .unwrap();
        let layout = identity_layout(content.len());
        let boot_patched =
            BootPatchedRanges::collect(&layout, &content, &symbols, BASE, Some(&btf));
        assert!(boot_patched.overlaps(0x1000, 0x1200));
        assert!(boot_patched.overlaps(0x2000, 0x2200));
        assert!(boot_patched.overlaps(0x3100, 0x3200));
    }

    #[test]
    fn split_cave_selects_init_tail_and_falls_back_to_combined_text() {
        const BASE: u64 = 0xffff_ffff_8100_0000;
        let mut content = vec![0x90_u8; 0x9000];
        let mut symbols_vec = vec![
            MapSymbol {
                address: BASE,
                name: "_text".into(),
            },
            MapSymbol {
                address: BASE + 0x100,
                name: "_stext".into(),
            },
            MapSymbol {
                address: BASE + 0x120,
                name: "early_reserve_memory".into(),
            },
            MapSymbol {
                address: BASE + 0x160,
                name: "kernel_init".into(),
            },
            MapSymbol {
                address: BASE + 0x1a0,
                name: "load_module".into(),
            },
            MapSymbol {
                address: BASE + 0x200,
                name: "async_synchronize_full".into(),
            },
            MapSymbol {
                address: BASE + 0x220,
                name: "strndup_user".into(),
            },
            MapSymbol {
                address: BASE + 0x240,
                name: "memblock_reserve".into(),
            },
            MapSymbol {
                address: BASE + 0x260,
                name: "vmalloc".into(),
            },
            MapSymbol {
                address: BASE + 0x280,
                name: "memcpy".into(),
            },
            MapSymbol {
                address: BASE + 0x2a0,
                name: "kstrdup".into(),
            },
            MapSymbol {
                address: BASE + 0x2c0,
                name: "linux_banner".into(),
            },
            MapSymbol {
                address: BASE + 0x2e0,
                name: "page_offset_base".into(),
            },
            MapSymbol {
                address: BASE + 0x300,
                name: "phys_base".into(),
            },
            MapSymbol {
                address: BASE + 0x320,
                name: "__end_of_kernel_reserve".into(),
            },
            MapSymbol {
                address: BASE + 0x4000,
                name: "_etext".into(),
            },
            MapSymbol {
                address: BASE + 0x4100,
                name: "__init_begin".into(),
            },
            MapSymbol {
                address: BASE + 0x6000,
                name: "_einittext".into(),
            },
            MapSymbol {
                address: BASE + 0x9000,
                name: "_end".into(),
            },
        ];
        symbols_vec.sort_by_key(|s| s.address);
        let symbols = SymbolMap::new(symbols_vec).unwrap();
        let required = RequiredSymbols::resolve(REQUIRED_SYMBOLS, &symbols).unwrap();
        let layout = identity_layout(content.len());

        // Write unique calls for kernel_init -> async_synchronize_full, load_module -> strndup_user,
        // early_reserve_memory -> memblock_reserve.
        for (off, target) in [(0x128, 0x240u64), (0x168, 0x200u64), (0x1a8, 0x220u64)] {
            let bytes = CallRel32::encode(BASE + off as u64, BASE + target).unwrap();
            content[off..off + 5].copy_from_slice(&bytes);
        }
        // Relocation table at end (walked backwards from end: 3 zero-terminated lists [0, e1, 0, e2, 0, e3])
        content[0x8fe8..0x8fec].copy_from_slice(&0u32.to_le_bytes());
        content[0x8fec..0x8ff0].copy_from_slice(&1u32.to_le_bytes());
        content[0x8ff0..0x8ff4].copy_from_slice(&0u32.to_le_bytes());
        content[0x8ff4..0x8ff8].copy_from_slice(&2u32.to_le_bytes());
        content[0x8ff8..0x8ffc].copy_from_slice(&0u32.to_le_bytes());
        content[0x8ffc..0x9000].copy_from_slice(&3u32.to_le_bytes());

        // Permanent .text padding 0x1000..0x2000; init tail padding 0x5000..0x5800.
        content[0x1000..0x2000].fill(TEXT_PADDING_BYTE);
        content[0x5000..0x5800].fill(TEXT_PADDING_BYTE);

        let target = X86_64Target {
            original: vec![],
            header: BzImageHeader {
                setup_size: 0x1000,
                version: MINIMUM_HEADER_VERSION,
                syssize: 0,
                payload_offset: 0x200,
                payload_length: 0x100,
                init_size: 0x40_0000,
            },
            format: PayloadFormat::Lz4Legacy,
            layout,
            unpacked_content_len: content.len(),
            content_len: content.len(),
            old_tail_padding: 0,
        };
        let spec = BootstrapLayoutSpec {
            total_size: 0x600,
            perm_size: 0x100,
            init_size: 0x400,
        };
        let split_plan = target
            .analyze_and_plan(&content, &symbols, &required, spec, None)
            .unwrap();
        assert!(split_plan.init_code_offset.is_some());
        let init_off = split_plan.init_code_offset.unwrap();
        assert!((0x5000..0x5800).contains(&init_off));
        assert!(split_plan.code_offset >= 0x1000 && split_plan.code_offset < 0x2000);
        assert_eq!(split_plan.caves.len(), 2);

        // Remove .init.text tail padding -> graceful fallback to combined .text cave.
        content[0x5000..0x5800].fill(0x90);
        let fallback_plan = target
            .analyze_and_plan(&content, &symbols, &required, spec, None)
            .unwrap();
        assert!(fallback_plan.init_code_offset.is_none());
        assert!(fallback_plan.code_offset >= 0x1000 && fallback_plan.code_offset < 0x2000);
        assert_eq!(fallback_plan.caves.len(), 1);
    }

    /// A cave must not land inside a symbol that merely *starts* before the
    /// padding run.  `srso_alias_return_thunk` covers a megabyte of `cc`
    /// padding that the SRSO mitigation rewrites at boot, so a cave placed
    /// there is filled with `int3` before the kernel ever calls it.
    #[test]
    fn text_cave_avoids_runtime_patched_thunk_padding() {
        const BASE: u64 = 0xffff_ffff_8100_0000;
        let mut content = vec![0x90_u8; 0x5000];
        content[0x1000..0x2000].fill(TEXT_PADDING_BYTE);
        let symbols = SymbolMap::new(vec![
            MapSymbol {
                address: BASE + 0x800,
                name: "wide_thunk".into(),
            },
            MapSymbol {
                address: BASE + 0x1800,
                name: "after".into(),
            },
            MapSymbol {
                address: BASE + 0x3000,
                name: "later".into(),
            },
        ])
        .unwrap();
        let text_start = MapSymbol {
            address: BASE,
            name: "_stext".into(),
        };
        let text_end = MapSymbol {
            address: BASE + 0x4800,
            name: "_etext".into(),
        };
        let layout = identity_layout(content.len());
        let (cave, available) = find_x86_text_cave(
            &layout,
            &content,
            &symbols,
            BASE,
            &text_start,
            &text_end,
            0x100,
        )
        .unwrap();
        assert!(cave >= 0x800 + 64, "cave 0x{cave:x} overlaps wide_thunk");
        assert_eq!(cave + available, 0x2000);
    }

    /// A layout whose content offsets and memory offsets coincide, which is what
    /// the hand-built `content` buffers in these tests assume.
    fn identity_layout(size: usize) -> KernelImageLayout {
        KernelImageLayout {
            segments: vec![ProgramSegment {
                file_offset: 0,
                memory_offset: 0,
                file_size: size as u64,
                memory_size: size as u64,
            }],
            kernel_total_size: size as u64,
        }
    }

    /// The cave search works on the decompressed image, whose segments are not
    /// necessarily stored at their load offsets.  Treating a content offset as
    /// an address put the bootstrap at the wrong RIP.
    #[test]
    fn text_cave_tracks_decompressed_program_segments() {
        const BASE: u64 = 0xffff_ffff_8100_0000;
        const SHIFT: usize = 0x2000;
        let mut content = vec![0x90_u8; 0x8000];
        content[SHIFT + 0x1000..SHIFT + 0x2000].fill(TEXT_PADDING_BYTE);
        let symbols = SymbolMap::new(vec![
            MapSymbol {
                address: BASE + 0x800,
                name: "func".into(),
            },
            MapSymbol {
                address: BASE + 0x2800,
                name: "later".into(),
            },
        ])
        .unwrap();
        let text_start = MapSymbol {
            address: BASE,
            name: "_stext".into(),
        };
        let text_end = MapSymbol {
            address: BASE + 0x4000,
            name: "_etext".into(),
        };
        let layout = KernelImageLayout {
            segments: vec![ProgramSegment {
                file_offset: SHIFT as u64,
                memory_offset: 0,
                file_size: 0x5000,
                memory_size: 0x5000,
            }],
            kernel_total_size: 0x5000,
        };
        let (cave, _) = find_x86_text_cave(
            &layout,
            &content,
            &symbols,
            BASE,
            &text_start,
            &text_end,
            0x100,
        )
        .unwrap();
        assert_eq!(cave, SHIFT + 0x1000);
        assert_eq!(layout.address_of(cave, BASE), Some(BASE + 0x1000));
    }

    /// The module fixup path, without needing a kernel image: the embedded
    /// bootstrap object is a real `ET_REL` full of relocations against symbols
    /// a module would import.
    #[test]
    fn collects_fixups_from_an_et_rel_object() {
        let base = 0xffff_ffff_8100_0000;
        let symbols = SymbolMap::new(vec![MapSymbol {
            address: base + 0x1000,
            name: "ksu_image_base".into(),
        }])
        .unwrap();
        let analysis = collect_module_fixups(
            BOOTSTRAP_X86_64_OBJECT,
            &symbols,
            base,
            BOOTSTRAP_X86_64_OBJECT.len(),
            EM_X86_64,
            &ExportedSymbolMap::new(),
        )
        .unwrap();
        let fixups = analysis.fixups;
        let unresolved = analysis.unresolved;
        assert!(
            unresolved.iter().any(|name| name == "ksu_capsule_magic"),
            "symbols the kernel cannot provide are reported: {unresolved:?}"
        );
        assert!(
            fixups
                .iter()
                .all(|fixup| fixup.symbol_file_offset < BOOTSTRAP_X86_64_OBJECT.len()),
            "every fixup points at a symbol inside the object"
        );
    }
}
