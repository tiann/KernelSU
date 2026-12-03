//!
//! Little-endian buffer helpers shared by every architecture.

use anyhow::{Context, Result, anyhow, ensure};

pub const fn align_up(value: usize, alignment: usize) -> usize {
    assert!(
        alignment > 0 && alignment.is_power_of_two(),
        "alignment must be a non-zero power of two"
    );
    value.checked_add(alignment - 1).expect("align_up overflow") & !(alignment - 1)
}

#[cfg_attr(not(any(test, feature = "arch-x86_64")), allow(dead_code))]
pub const fn align_up_u64(value: u64, alignment: u64) -> Option<u64> {
    if alignment == 0 || !alignment.is_power_of_two() {
        return None;
    }
    match value.checked_add(alignment - 1) {
        Some(value) => Some(value & !(alignment - 1)),
        None => None,
    }
}

pub fn get_slice(data: &[u8], offset: usize, size: usize) -> Result<&[u8]> {
    let end = offset
        .checked_add(size)
        .ok_or_else(|| anyhow!("offset overflow"))?;
    data.get(offset..end)
        .ok_or_else(|| anyhow!("offset 0x{offset:x} size 0x{size:x} is outside input"))
}

pub fn read_u16(data: &[u8], offset: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(get_slice(data, offset, 2)?.try_into()?))
}

pub fn read_u32(data: &[u8], offset: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(get_slice(data, offset, 4)?.try_into()?))
}

pub fn read_i32(data: &[u8], offset: usize) -> Result<i32> {
    Ok(i32::from_le_bytes(get_slice(data, offset, 4)?.try_into()?))
}

pub fn read_u64(data: &[u8], offset: usize) -> Result<u64> {
    Ok(u64::from_le_bytes(get_slice(data, offset, 8)?.try_into()?))
}

pub fn read_i64(data: &[u8], offset: usize) -> Result<i64> {
    Ok(i64::from_le_bytes(get_slice(data, offset, 8)?.try_into()?))
}

pub fn write_u32(data: &mut [u8], offset: usize, value: u32) -> Result<()> {
    get_slice_mut(data, offset, 4)?.copy_from_slice(&value.to_le_bytes());
    Ok(())
}

pub fn write_u64(data: &mut [u8], offset: usize, value: u64) -> Result<()> {
    get_slice_mut(data, offset, 8)?.copy_from_slice(&value.to_le_bytes());
    Ok(())
}

pub fn get_slice_mut(data: &mut [u8], offset: usize, size: usize) -> Result<&mut [u8]> {
    let end = offset
        .checked_add(size)
        .ok_or_else(|| anyhow!("offset overflow"))?;
    data.get_mut(offset..end)
        .ok_or_else(|| anyhow!("offset 0x{offset:x} size 0x{size:x} is outside output"))
}

pub fn find_subslice(data: &[u8], needle: &[u8], start: usize) -> Option<usize> {
    if needle.is_empty() || start > data.len() {
        return None;
    }
    data[start..]
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|position| position + start)
}

pub fn read_c_string(data: &[u8], offset: usize) -> Option<String> {
    let tail = data.get(offset..)?;
    let end = tail.iter().position(|byte| *byte == 0)?;
    Some(String::from_utf8_lossy(&tail[..end]).into_owned())
}

pub fn checked_align_up(value: usize, alignment: usize) -> Result<usize> {
    ensure!(
        alignment.is_power_of_two(),
        "ELF section alignment is invalid"
    );
    value
        .checked_add(alignment - 1)
        .map(|aligned| aligned & !(alignment - 1))
        .context("ELF section layout overflow")
}

pub fn checked_align_up_u64(value: u64, alignment: u64) -> Result<u64> {
    ensure!(alignment.is_power_of_two(), "alignment is invalid");
    value
        .checked_add(alignment - 1)
        .map(|aligned| aligned & !(alignment - 1))
        .context("alignment overflow")
}

pub fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    let digest = sha256::digest(data);
    let mut output = [0u8; 32];
    base16ct::lower::decode(digest.as_bytes(), &mut output)
        .expect("sha256::digest always produces 64 lowercase hex bytes");
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn align_up_and_slice_handle_edge_cases() {
        assert_eq!(align_up(0, 16), 0);
        assert_eq!(align_up(17, 16), 32);
        assert_eq!(align_up_u64(17, 0), None);
        assert_eq!(align_up_u64(17, 3), None);
        assert_eq!(align_up_u64(u64::MAX, 16), None);
        assert!(checked_align_up(usize::MAX, 16).is_err());
        assert!(checked_align_up_u64(u64::MAX, 16).is_err());
        assert!(checked_align_up_u64(16, 0).is_err());
        assert!(get_slice(&[1, 2, 3], 1, usize::MAX).is_err());
        assert!(get_slice_mut(&mut [1, 2, 3], 1, usize::MAX).is_err());
        assert_eq!(
            sha256_bytes(b"abc"),
            [
                0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae,
                0x22, 0x23, 0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61,
                0xf2, 0x00, 0x15, 0xad
            ]
        );
    }
}
