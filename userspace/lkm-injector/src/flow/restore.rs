//!
//! Verification and restoration of a patched kernel image.
//!
//! A single unpack of the container serves both the integrity check and the
//! restore, so `verify` and `restore` never decompress or repack twice.

use anyhow::Result;

use crate::arch::{ArchBackend, ContainerSession, detect_arch, detect_backend, is_arch_supported};
use crate::error::Error;
use crate::payload::restore_record::{PatchedImage, open_patched_image};
use crate::types::{Arch, RestoreOutput, VerifyReport};

/// A patched image that has been unpacked and had its injection undone in
/// decompressed memory.
pub(crate) struct UndoneImage {
    pub session: Box<dyn ContainerSession>,
    pub restored_content: Vec<u8>,
    pub patched: PatchedImage,
}

fn resolve_backend(kernel: &[u8]) -> Result<(Arch, &'static dyn ArchBackend)> {
    let arch = detect_arch(kernel).ok_or(Error::UnrecognizedKernel)?;
    if !is_arch_supported(arch) {
        return Err(Error::UnsupportedArchitecture(arch).into());
    }
    let backend = detect_backend(kernel).map_err(|_| Error::UnrecognizedKernel)?;
    Ok((arch, backend))
}

/// Undo and verify an injection in decompressed memory (sites and SHA-256)
/// without recompressing or repacking the container.
pub(crate) fn verify_and_restore_content(
    backend: &dyn ArchBackend,
    raw_kernel: &[u8],
) -> Result<UndoneImage> {
    let desc = backend.descriptor();
    let unpacked = backend.unpack(raw_kernel)?;
    let patched = open_patched_image(&unpacked.content, desc.e_machine, desc.container_name)?;
    let restored_content = backend.undo_capsule_from_content(&unpacked.content, &patched)?;
    Ok(UndoneImage {
        session: unpacked.session,
        restored_content,
        patched,
    })
}

/// Verify that a patched raw kernel image is intact and restorable.
pub fn verify(kernel: &[u8]) -> crate::Result<VerifyReport> {
    let (arch, backend) = resolve_backend(kernel)?;
    let undone = verify_and_restore_content(backend, kernel)?;
    let record = &undone.patched.record;
    Ok(VerifyReport {
        arch,
        patched: true,
        capsule_offset: undone.patched.capsule_offset,
        capsule_size: undone.patched.capsule_size,
        patched_sites: record.sites.len(),
        patched_caves: record.caves.len(),
        original_content_len: record.original_content_len,
        details: Vec::new(),
    })
}

/// Restore a patched raw kernel image to its original bytes.
pub fn restore(kernel: &[u8]) -> crate::Result<RestoreOutput> {
    let (arch, backend) = resolve_backend(kernel)?;
    let UndoneImage {
        session,
        restored_content,
        patched,
    } = verify_and_restore_content(backend, kernel)?;
    let (image, details) = session.repack_restored(restored_content, &patched.record)?;
    Ok(RestoreOutput {
        arch,
        capsule_offset: patched.capsule_offset,
        capsule_size: patched.capsule_size,
        patched_sites: patched.record.sites.len(),
        patched_caves: patched.record.caves.len(),
        original_content_len: patched.record.original_content_len,
        details: details
            .iter()
            .map(|(label, value)| ((*label).to_owned(), value.clone()))
            .collect(),
        restored_kernel: image,
    })
}
