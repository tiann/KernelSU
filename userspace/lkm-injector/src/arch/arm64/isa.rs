#![allow(clippy::similar_names)]

use anyhow::{Result, ensure};

use crate::bytes::read_u32;
use crate::kernel::layout::BranchCodec;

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

/// Whether `address` is a plausible high-half, page-aligned arm64 kernel address.
pub const fn is_arm64_kernel_address(address: u64) -> bool {
    address >> 48 == 0xffff && address.is_multiple_of(4096)
}

pub fn decode_sub_shifted_register(instruction: u32) -> Option<(u32, u32, u32)> {
    (instruction & 0xffe0_fc00 == 0xcb00_0000).then_some((
        instruction & 31,
        (instruction >> 5) & 31,
        (instruction >> 16) & 31,
    ))
}

/// Whether `instruction` ends/diverges a straight-line block, i.e. a scan must
/// not look past it when attributing registers to a following call.
pub fn is_control_flow_boundary(instruction: u32) -> bool {
    // B / BL (immediate branch)
    if instruction & 0x7c00_0000 == 0x1400_0000 {
        return true;
    }
    // B.cond (immediate conditional branch)
    if instruction & 0xff00_0010 == 0x5400_0000 {
        return true;
    }
    // CBZ / CBNZ
    if instruction & 0x7e00_0000 == 0x3400_0000 {
        return true;
    }
    // TBZ / TBNZ
    if instruction & 0x7e00_0000 == 0x3600_0000 {
        return true;
    }
    // BR / BLR / RET
    instruction & 0xffff_fc1f == 0xd61f_0000
        || instruction & 0xffff_fc1f == 0xd63f_0000
        || instruction & 0xffff_fc1f == 0xd65f_0000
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
