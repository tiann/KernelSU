//!
//! The narrow interfaces shared by every architecture: how a linked kernel
//! address maps onto the decompressed image ([`ImageLayout`]) and how a fixed
//! length direct branch is decoded and encoded ([`BranchCodec`]).
//!
//! This module deliberately depends only on [`crate::bytes`] and the error
//! types, so both the kernel analysis layer and the architecture layer can use
//! it without a circular dependency.

use anyhow::{Result, anyhow, ensure};

/// Mapping between linked kernel addresses and content offsets in the
/// decompressed image.
///
/// The two are *not* interchangeable on x86-64: a segment may be loaded at a
/// different address than it is stored at, so an offset derived from
/// `image_base` only becomes a `content` index through this conversion.  Every
/// symbol in `SymbolMap` is an address, so every `content` index derived from
/// one goes through here.
pub trait ImageLayout {
    /// Content offset of a linked kernel address, when it is file backed.
    fn content_offset_of(&self, address: u64, image_base: u64) -> Option<usize>;

    /// Linked address of a decompressed content byte, when it is file backed.
    #[allow(dead_code)]
    fn address_of(&self, content_offset: usize, image_base: u64) -> Option<u64>;

    /// Content offset just past the last file-backed byte of the image.
    fn content_end(&self) -> usize;

    /// [`Self::content_offset_of`] with a diagnostic and a `room` byte
    /// requirement, for the instructions that are about to be written there.
    fn offset_of(&self, address: u64, image_base: u64, room: usize, label: &str) -> Result<usize> {
        ensure!(
            address >= image_base,
            "{label} address 0x{address:x} is below the kernel image base"
        );
        self.content_offset_of(address, image_base)
            .filter(|offset| offset.saturating_add(room) <= self.content_end())
            .ok_or_else(|| {
                anyhow!("{label} address 0x{address:x} is not backed by the kernel image")
            })
    }

    /// [`Self::content_offset_of`], clamped to the end of the image.
    #[allow(dead_code)]
    fn offset_or_end(&self, address: u64, image_base: u64, content_len: usize) -> usize {
        self.content_offset_of(address, image_base)
            .map_or(content_len, |offset| offset.min(content_len))
    }
}

/// A fixed-length direct branch: the arm64 `BL` or the x86-64 `call rel32`.
#[allow(dead_code)]
pub trait BranchCodec {
    /// Instruction size in bytes.
    const LENGTH: usize;
    /// Offset multiple a branch may start at.
    const ALIGNMENT: usize;
    /// Instruction name used in diagnostics.
    const NAME: &'static str;

    /// Decode the branch at `offset`, if the bytes there are one.
    fn decode(content: &[u8], offset: usize, address: u64) -> Option<u64>;

    /// Encode a branch from `source_address` to `target_address`.
    fn encode(source_address: u64, target_address: u64) -> Result<Vec<u8>>;
}
