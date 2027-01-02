//! Legacy standalone ramdisk partitions, not pre-GKI kernel images.
use super::{BootImage, BootImagePatchOption, Context, Cpio, Cursor, Result, ensure};
use libdeflater::{CompressionLvl, Compressor};
use sha1::{Digest, Sha1};

pub(super) fn standalone(boot: &BootImage<'_>) -> bool {
    let h = boot.get_header();
    h.get_kernel_size() == 0
        && h.get_second_size() == 0
        && h.get_page_size() >= 2048
        && h.get_page_size().is_power_of_two()
        && h.get_ramdisk_size() != 0
        && boot.get_blocks().get_ramdisk().is_some()
}

pub(super) fn validate_init(cpio: &Cpio) -> Result<()> {
    let nonempty = |name| cpio.entry_by_name(name).is_some_and(|e| e.len() > 0);
    let has_backup = cpio.exists("init.real") || cpio.exists("kernelsu.ko");
    ensure!(
        nonempty("init") && (!has_backup || (nonempty("init.real") && nonempty("kernelsu.ko"))),
        "Standalone ramdisk needs an unambiguous init"
    );
    Ok(())
}

// mkbootimg v0 hashes each component followed by its little-endian length.
// There is no kernel or second stage in these images.
fn image_id(ramdisk: &[u8]) -> Result<[u8; 20]> {
    let mut digest = Sha1::new();
    digest.update(0u32.to_le_bytes());
    digest.update(ramdisk);
    digest.update(u32::try_from(ramdisk.len())?.to_le_bytes());
    digest.update(0u32.to_le_bytes());
    Ok(digest.finalize().into())
}

pub(super) fn repack(
    boot: &BootImage<'_>,
    mut patcher: BootImagePatchOption<'_>,
    cpio: &[u8],
) -> Result<Vec<u8>> {
    let h = boot.get_header();
    let original = boot
        .get_blocks()
        .get_ramdisk()
        .context("Missing ramdisk")?
        .get_data();
    let id = h.get_id();
    let update_id = id.iter().any(|&b| b != 0);
    if update_id {
        ensure!(
            id.starts_with(&image_id(original)?) && id[20..].iter().all(|&b| b == 0),
            "Unsupported standalone ramdisk ID"
        );
    }
    // Small fixed-size ramdisk partitions can overflow with the default encoder.
    // Keep gzip on gzip inputs and let android-bootimg retain other formats.
    if original.starts_with(&[0x1f, 0x8b]) {
        let mut encoder = Compressor::new(CompressionLvl::best());
        let mut compressed = vec![0; encoder.gzip_compress_bound(cpio.len())];
        let size = encoder.gzip_compress(cpio, &mut compressed)?;
        compressed.truncate(size);
        patcher.replace_ramdisk(Box::new(Cursor::new(compressed)), true);
    } else {
        patcher.replace_ramdisk(Box::new(Cursor::new(cpio.to_vec())), false);
    }
    let mut buf = Cursor::new(Vec::with_capacity(boot.get_size()));
    patcher.patch(&mut buf)?;
    let mut output = buf.into_inner();
    ensure!(
        output.len() <= boot.get_size(),
        "Patched image exceeds original ramdisk capacity"
    );
    if update_id {
        let parsed = BootImage::parse(&output)?;
        let ramdisk = parsed
            .get_blocks()
            .get_ramdisk()
            .context("Missing output ramdisk")?;
        let new_id = image_id(ramdisk.get_data())?;
        let offset = usize::from(h.get_layout().offset_id);
        output[offset..offset + new_id.len()].copy_from_slice(&new_id);
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boot_patch::CpioEntry;
    use crate::boot_patch::enforce_bootimage_version;

    fn classify(version: u32, kernel: u32, ramdisk: u32, second: u32) -> Result<bool> {
        let mut image = vec![0u8; 16384];
        image[..8].copy_from_slice(b"ANDROID!");
        for (offset, value) in [
            (8, kernel),
            (16, ramdisk),
            (24, second),
            (36, 2048),
            (40, version),
        ] {
            image[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
        enforce_bootimage_version(&BootImage::parse(&image)?)
    }

    #[test]
    fn only_standalone_v0_is_newly_supported() -> Result<()> {
        assert!(classify(0, 0, 64, 0)?);
        assert!(classify(0, 64, 64, 0).is_err());
        assert!(classify(0, 0, 64, 64).is_err());
        assert!(classify(0, 0, 0, 0).is_err());
        for version in [1, 2] {
            assert!(classify(version, 0, 64, 0).is_err());
        }
        for version in [3, 4] {
            assert!(!classify(version, 0, 0, 0)?);
        }
        Ok(())
    }

    fn file(content: &str) -> CpioEntry {
        CpioEntry::regular(0o644, Box::new(content.as_bytes().to_vec()))
    }

    #[test]
    fn requires_init_and_unambiguous_backup() -> Result<()> {
        let mut c = Cpio::new();
        assert!(validate_init(&c).is_err());
        c.add("init", file("original"))?;
        validate_init(&c)?;
        c.add("init.real", file("backup"))?;
        assert!(validate_init(&c).is_err());
        c.add("kernelsu.ko", file("module"))?;
        validate_init(&c)?;
        c.add("init.real", file(""))?;
        assert!(validate_init(&c).is_err());
        c.rm("init.real", false);
        assert!(validate_init(&c).is_err());
        Ok(())
    }

    #[test]
    fn rejects_growth_past_partition_capacity() -> Result<()> {
        let mut image = vec![0u8; 4096];
        image[..8].copy_from_slice(b"ANDROID!");
        image[36..40].copy_from_slice(&2048u32.to_le_bytes());
        let mut encoder = Compressor::new(CompressionLvl::best());
        let size = encoder.gzip_compress(b"original", &mut image[2048..])?;
        image[16..20].copy_from_slice(&(size as u32).to_le_bytes());
        let boot = BootImage::parse(&image)?;
        // A small deterministic payload that won't fit in one compressed page.
        let data: Vec<_> = (0..256u32)
            .flat_map(|i| <[u8; 20]>::from(Sha1::digest(i.to_le_bytes())))
            .collect();
        let error = repack(&boot, BootImagePatchOption::new(&boot), &data).unwrap_err();
        assert!(error.to_string().contains("capacity"));
        Ok(())
    }

    #[test]
    fn round_trip_gzip_with_legacy_id() -> Result<()> {
        let mut img = vec![0u8; 8192];
        img[..8].copy_from_slice(b"ANDROID!");
        img[36..40].copy_from_slice(&2048u32.to_le_bytes());
        let mut source = [0; 128];
        let size =
            Compressor::new(CompressionLvl::best()).gzip_compress(b"original", &mut source)?;
        img[16..20].copy_from_slice(&(size as u32).to_le_bytes());
        img[2048..2048 + size].copy_from_slice(&source[..size]);
        img[576..596].copy_from_slice(&image_id(&source[..size])?);
        let boot = BootImage::parse(&img)?;
        let out = repack(&boot, BootImagePatchOption::new(&boot), b"changed")?;
        let parsed = BootImage::parse(&out)?;
        let rd = parsed.get_blocks().get_ramdisk().unwrap();
        let mut data = Vec::new();
        rd.dump(&mut data, false)?;
        assert_eq!(data, b"changed");
        assert!(
            parsed
                .get_header()
                .get_id()
                .starts_with(&image_id(rd.get_data())?)
        );

        img[576] ^= 1;
        let invalid = BootImage::parse(&img)?;
        assert!(repack(&invalid, BootImagePatchOption::new(&invalid), b"changed").is_err());
        Ok(())
    }
}
