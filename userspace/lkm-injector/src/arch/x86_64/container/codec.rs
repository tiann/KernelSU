#![allow(clippy::too_many_arguments)]

use anyhow::{Context, Result, bail, ensure};

use crate::bytes::{get_slice, read_u16, read_u32};

pub const LZ4_LEGACY_MAGIC: u32 = 0x184c_2102;
pub const LZ4_BLOCK_SIZE: usize = 8 << 20;
pub const GZIP_MAGIC: &[u8; 2] = b"\x1f\x8b";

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
        let want_i32 = i32::try_from(want).context("LZ4 block output size overflow")?;
        let produced = lz4::block::decompress_to_buffer(block, Some(want_i32), &mut buffer)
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

pub(crate) fn stretch_lz4_block(block: &[u8], raw: &[u8], extra: usize) -> Result<Option<Vec<u8>>> {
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
    // Collect pulled byte counts per sequence and prepend once per sequence to stay O(N).
    let mut pulled_counts = vec![0usize; seqs.len()];
    let mut guard = 0usize;
    while rem > 0 && guard < 4096 {
        guard += 1;
        let mut progressed = false;
        for i in (0..seqs.len().saturating_sub(1)).rev() {
            if rem == 0 {
                break;
            }
            let cur_lit = seqs[i].literals.len();
            let next_base_lit = seqs[i + 1].literals.len();
            let next_mlen = seqs[i + 1].match_len;
            let mut pull_steps = 0usize;
            while seqs[i].match_len >= 5 && rem > 0 {
                let mlen = seqs[i].match_len;
                let old_cost = lz4_seq_encoded_len(cur_lit, mlen)
                    + lz4_seq_encoded_len(next_base_lit + pull_steps, next_mlen);
                let new_cost = lz4_seq_encoded_len(cur_lit, mlen - 1)
                    + lz4_seq_encoded_len(next_base_lit + pull_steps + 1, next_mlen);
                if new_cost >= old_cost && new_cost - old_cost <= rem {
                    seqs[i].match_len = mlen - 1;
                    pull_steps += 1;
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
            if pull_steps > 0 {
                let pull_start = match_raw_starts[i] + seqs[i].match_len;
                let pull_end = pull_start + pull_steps;
                let mut expanded = Vec::with_capacity(pull_steps + seqs[i + 1].literals.len());
                expanded.extend_from_slice(&raw[pull_start..pull_end]);
                expanded.extend_from_slice(&seqs[i + 1].literals);
                seqs[i + 1].literals = expanded;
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
                    let max_undo = pulled_counts[i].min(16).min(seqs[i + 1].literals.len());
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
    // last raw chunk into literal chunks (1-byte = +5 overhead, 15-byte = +6, 270-byte = +7)
    // followed by a final compressed-and-stretched or literals-only tail block.
    if rem > 0
        && let Some((_last_block, last_start, last_len)) = blocks.pop()
    {
        let raw_chunk = &content[last_start..last_start + last_len];
        let current_prefix_len: usize =
            8 + blocks.iter().map(|(b, _, _)| 4 + b.len()).sum::<usize>();
        let needed_tail_total = target_len - current_prefix_len;
        let mut lit_chunks = Vec::new();
        let mut offset = 0usize;
        let mut budget = needed_tail_total;
        while offset + 1 < raw_chunk.len() {
            let remaining_raw = raw_chunk.len() - offset;
            let tail_lit_encoded = 4 + 1 + lz4_extra_len(remaining_raw) + remaining_raw;
            if budget <= tail_lit_encoded {
                break;
            }
            let rem_gap = budget - tail_lit_encoded;
            let chunk_raw_len =
                if rem_gap >= 7 && remaining_raw > 270 && matches!(rem_gap % 5, 2..=4) {
                    270
                } else if rem_gap >= 6 && !rem_gap.is_multiple_of(5) && remaining_raw > 15 {
                    15
                } else {
                    1
                };
            let chunk = encode_lz4_literals_only_block(&raw_chunk[offset..offset + chunk_raw_len]);
            let chunk_total = 4 + chunk.len();
            if budget < chunk_total {
                break;
            }
            lit_chunks.push(chunk);
            offset += chunk_raw_len;
            budget -= chunk_total;
        }
        let tail_raw = &raw_chunk[offset..];
        let tail_compressed = lz4::block::compress_to_buffer(
            tail_raw,
            Some(lz4::block::CompressionMode::FAST(1)),
            false,
            &mut scratch,
        )
        .context("cannot encode LZ4 tail block")?;
        let tail_block_raw = &scratch[..tail_compressed];
        let tail_block = if 4 + tail_block_raw.len() == budget {
            tail_block_raw.to_vec()
        } else if 4 + tail_block_raw.len() < budget
            && let Some(stretched) = stretch_lz4_block(
                tail_block_raw,
                tail_raw,
                budget - (4 + tail_block_raw.len()),
            )?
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
