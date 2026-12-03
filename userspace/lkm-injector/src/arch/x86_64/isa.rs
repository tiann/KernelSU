#![allow(clippy::too_many_arguments)]

use anyhow::{Context, Result};

use crate::bytes::read_i32;
use crate::kernel::layout::BranchCodec;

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

pub const fn is_x86_64_kernel_address(address: u64) -> bool {
    address >= 0xffff_ffff_8000_0000 && address.is_multiple_of(4096)
}

// --- stub CFG decoding & relocation (yaxpeax-x86) --------------------------
