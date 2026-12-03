//!
//! The arm64 container layout: an uncompressed `Image` maps one-to-one from
//! `_text` at content offset 0.

use crate::kernel::layout::ImageLayout;

/// The whole image is mapped one-to-one from `_text` at content offset 0,
/// which is what an uncompressed arm64 `Image` looks like.
#[derive(Clone, Copy, Debug)]
#[allow(dead_code)]
pub struct IdentityLayout {
    size: usize,
}

impl IdentityLayout {
    #[allow(dead_code)]
    pub const fn new(size: usize) -> Self {
        Self { size }
    }
}

impl ImageLayout for IdentityLayout {
    fn content_offset_of(&self, address: u64, image_base: u64) -> Option<usize> {
        let offset = usize::try_from(address.checked_sub(image_base)?).ok()?;
        (offset <= self.size).then_some(offset)
    }

    fn address_of(&self, content_offset: usize, image_base: u64) -> Option<u64> {
        if content_offset > self.size {
            return None;
        }
        u64::try_from(content_offset).ok()?.checked_add(image_base)
    }

    fn content_end(&self) -> usize {
        self.size
    }
}
