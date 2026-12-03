//!
//! The self-contained restore record (`KSUR`).
//!
//! `boot-patch-v2` writes one of these into the capsule before it links the
//! bootstrap, so `boot-restore-v2` can undo an injection without any external
//! backup file: it records the original bytes of everything the injection
//! overwrote, plus enough geometry to cut the capsule back out and rebuild the
//! container.
//!
//! The record is deliberately dumb -- it stores bytes, not instructions -- so
//! restoring never has to re-derive an address that KASLR may have moved.

use anyhow::{Context, Result, bail, ensure};

use crate::error::Error;

use crate::bytes::{get_slice, read_u16, read_u32, read_u64, sha256_bytes, write_u32, write_u64};
use crate::payload::capsule::{CapsuleView, scan_capsules};
use crate::types::ArchDescriptor;

pub const RESTORE_MAGIC: &[u8; 4] = b"KSUR";

/// The current extensible KSUR record format.
pub const RESTORE_VERSION: u16 = 1;

/// The longest instruction/immediate slice a single restore site records.
pub const MAXIMUM_SITE_LENGTH: usize = 8;

const V1_HEADER_SIZE: usize = 72;
const V1_SITE_SIZE: usize = 24;
const V1_CAVE_HEADER_SIZE: usize = 20;

const SHA_OFFSET: usize = 8;
const CONTENT_LEN_OFFSET: usize = 40;
const V1_CAPSULE_OFFSET: usize = 48;
const V1_CONTAINER_LEN_OFFSET: usize = 56;
const V1_SITE_COUNT_OFFSET: usize = 60;
const V1_CAVE_COUNT_OFFSET: usize = 64;

/// Classification of a patched site so backends can verify site signatures
/// without relying on positional index assumptions.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestoreSiteKind {
    DirectCall = 1,
    Immediate = 2,
    Custom = 3,
}

impl RestoreSiteKind {
    pub fn from_u8(value: u8) -> Result<Self> {
        match value {
            1 => Ok(Self::DirectCall),
            2 => Ok(Self::Immediate),
            3 => Ok(Self::Custom),
            other => bail!("unsupported restore site kind {other}"),
        }
    }
}

/// One instruction or immediate the injection replaced, and its original bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RestoreSite {
    pub kind: RestoreSiteKind,
    pub offset: u64,
    pub bytes: [u8; MAXIMUM_SITE_LENGTH],
    pub length: u8,
}

#[allow(dead_code)]
impl RestoreSite {
    pub fn new(kind: RestoreSiteKind, offset: usize, bytes: &[u8]) -> Result<Self> {
        ensure!(
            !bytes.is_empty() && bytes.len() <= MAXIMUM_SITE_LENGTH,
            "a restore site holds at most {MAXIMUM_SITE_LENGTH} bytes"
        );
        let mut recorded = [0u8; MAXIMUM_SITE_LENGTH];
        recorded[..bytes.len()].copy_from_slice(bytes);
        Ok(Self {
            kind,
            offset: u64::try_from(offset).context("restore site offset does not fit")?,
            bytes: recorded,
            length: u8::try_from(bytes.len())?,
        })
    }

    pub fn range(&self) -> Result<std::ops::Range<usize>> {
        let start = usize::try_from(self.offset)?;
        let end = start
            .checked_add(usize::from(self.length))
            .context("restore site range overflow")?;
        Ok(start..end)
    }

    fn write(&self, bytes: &mut [u8]) -> Result<()> {
        let range = self.range()?;
        let destination = bytes
            .get_mut(range)
            .with_context(|| format!("restore site 0x{:x} is outside the image", self.offset))?;
        destination.copy_from_slice(&self.bytes[..usize::from(self.length)]);
        Ok(())
    }

    pub fn is_intact(&self, bytes: &[u8]) -> Result<bool> {
        let range = self.range()?;
        let current = bytes
            .get(range)
            .with_context(|| format!("restore site 0x{:x} is outside the image", self.offset))?;
        Ok(current == &self.bytes[..usize::from(self.length)])
    }
}

/// One executable padding cave the bootstrap was linked into.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestoreCave {
    pub offset: u64,
    pub size: u64,
    pub padding_pattern: Vec<u8>,
}

#[allow(dead_code)]
impl RestoreCave {
    pub fn new(offset: usize, size: usize, padding_pattern: Vec<u8>) -> Result<Self> {
        ensure!(
            !padding_pattern.is_empty(),
            "restore cave padding pattern cannot be empty"
        );
        Ok(Self {
            offset: u64::try_from(offset).context("restore cave offset does not fit")?,
            size: u64::try_from(size).context("restore cave size does not fit")?,
            padding_pattern,
        })
    }

    pub fn single_byte(offset: usize, size: usize, padding: u8) -> Result<Self> {
        Self::new(offset, size, vec![padding])
    }

    fn apply(&self, content: &mut [u8]) -> Result<()> {
        ensure!(
            !self.padding_pattern.is_empty(),
            "restore cave padding pattern cannot be empty"
        );
        let start = usize::try_from(self.offset)?;
        let size = usize::try_from(self.size)?;
        let end = start
            .checked_add(size)
            .context("restore cave range overflow")?;
        let cave = content.get_mut(start..end).with_context(|| {
            format!(
                "bootstrap cave 0x{:x}..0x{end:x} is outside the decompressed image",
                self.offset
            )
        })?;
        if self.padding_pattern.len() == 1 {
            cave.fill(self.padding_pattern[0]);
        } else {
            let pattern = &self.padding_pattern;
            for chunk in cave.chunks_mut(pattern.len()) {
                chunk.copy_from_slice(&pattern[..chunk.len()]);
            }
        }
        Ok(())
    }
}

/// Everything `boot-restore-v2` needs to undo one injection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestoreRecord {
    pub e_machine: u16,
    pub content_sha256: [u8; 32],
    /// Length of the decompressed image the injection started from.
    pub original_content_len: u64,
    /// Architecture-owned opaque container state bytes.
    pub container_state: Vec<u8>,
    pub sites: Vec<RestoreSite>,
    pub caves: Vec<RestoreCave>,
    /// Offset of the capsule inside the decompressed image.
    pub capsule_offset: u64,
}

impl RestoreRecord {
    pub fn new(
        e_machine: u16,
        content: &[u8],
        container_state: Vec<u8>,
        sites: Vec<RestoreSite>,
        caves: Vec<RestoreCave>,
        capsule_offset: usize,
    ) -> Result<Self> {
        ensure!(
            !sites.is_empty(),
            "an injection always patches at least one instruction"
        );
        for cave in &caves {
            ensure!(
                !cave.padding_pattern.is_empty(),
                "restore cave padding pattern cannot be empty"
            );
        }
        Ok(Self {
            e_machine,
            content_sha256: sha256_bytes(content),
            original_content_len: u64::try_from(content.len())
                .context("content length does not fit")?,
            container_state,
            sites,
            caves,
            capsule_offset: u64::try_from(capsule_offset).context("capsule offset does not fit")?,
        })
    }

    fn encoded_len(&self) -> Result<usize> {
        let mut total = V1_HEADER_SIZE
            .checked_add(self.container_state.len())
            .context("restore record container state overflow")?;
        total = total
            .checked_add(
                self.sites
                    .len()
                    .checked_mul(V1_SITE_SIZE)
                    .context("site overflow")?,
            )
            .context("restore record site overflow")?;
        for cave in &self.caves {
            total = total
                .checked_add(V1_CAVE_HEADER_SIZE)
                .and_then(|value| value.checked_add(cave.padding_pattern.len()))
                .context("restore record cave overflow")?;
        }
        Ok(total)
    }

    pub fn encode(&self) -> Result<Vec<u8>> {
        for cave in &self.caves {
            ensure!(
                !cave.padding_pattern.is_empty(),
                "restore cave padding pattern cannot be empty"
            );
        }
        let mut data = vec![0u8; self.encoded_len()?];
        data[..4].copy_from_slice(RESTORE_MAGIC);
        data[4..6].copy_from_slice(&RESTORE_VERSION.to_le_bytes());
        data[6..8].copy_from_slice(&self.e_machine.to_le_bytes());
        data[SHA_OFFSET..SHA_OFFSET + 32].copy_from_slice(&self.content_sha256);
        write_u64(&mut data, CONTENT_LEN_OFFSET, self.original_content_len)?;
        write_u64(&mut data, V1_CAPSULE_OFFSET, self.capsule_offset)?;
        write_u32(
            &mut data,
            V1_CONTAINER_LEN_OFFSET,
            u32::try_from(self.container_state.len())?,
        )?;
        write_u32(
            &mut data,
            V1_SITE_COUNT_OFFSET,
            u32::try_from(self.sites.len())?,
        )?;
        write_u32(
            &mut data,
            V1_CAVE_COUNT_OFFSET,
            u32::try_from(self.caves.len())?,
        )?;

        let mut cursor = V1_HEADER_SIZE;
        data[cursor..cursor + self.container_state.len()].copy_from_slice(&self.container_state);
        cursor += self.container_state.len();

        for site in &self.sites {
            write_u64(&mut data, cursor, site.offset)?;
            data[cursor + 8] = site.kind as u8;
            data[cursor + 9] = site.length;
            data[cursor + 16..cursor + V1_SITE_SIZE].copy_from_slice(&site.bytes);
            cursor += V1_SITE_SIZE;
        }

        for cave in &self.caves {
            write_u64(&mut data, cursor, cave.offset)?;
            write_u64(&mut data, cursor + 8, cave.size)?;
            write_u32(
                &mut data,
                cursor + 16,
                u32::try_from(cave.padding_pattern.len())?,
            )?;
            cursor += V1_CAVE_HEADER_SIZE;
            data[cursor..cursor + cave.padding_pattern.len()]
                .copy_from_slice(&cave.padding_pattern);
            cursor += cave.padding_pattern.len();
        }

        Ok(data)
    }

    /// Parse a KSUR record the capsule points at, checking it describes `e_machine`.
    pub fn parse(data: &[u8], e_machine: u16) -> Result<Self> {
        ensure!(
            data.len() >= 8,
            "restore record is truncated ({} bytes)",
            data.len()
        );
        ensure!(
            &data[..4] == RESTORE_MAGIC,
            "restore record magic is missing"
        );
        let version = read_u16(data, 4)?;
        let record_arch = read_u16(data, 6)?;
        ensure!(
            record_arch == e_machine,
            "restore record is for a different architecture (record {record_arch}, image {e_machine})"
        );
        let record = match version {
            RESTORE_VERSION => Self::parse_record(data, record_arch)?,
            other => bail!(
                "restore record version {other} is not supported (this build understands v{RESTORE_VERSION})"
            ),
        };
        ensure!(
            record.original_content_len > 0,
            "restore record has no original content length"
        );
        Ok(record)
    }

    fn parse_record(data: &[u8], e_machine: u16) -> Result<Self> {
        ensure!(
            data.len() >= V1_HEADER_SIZE,
            "restore record is truncated ({} bytes)",
            data.len()
        );
        let mut content_sha256 = [0u8; 32];
        content_sha256.copy_from_slice(&data[SHA_OFFSET..SHA_OFFSET + 32]);
        let original_content_len = read_u64(data, CONTENT_LEN_OFFSET)?;
        let capsule_offset = read_u64(data, V1_CAPSULE_OFFSET)?;
        let container_len = usize::try_from(read_u32(data, V1_CONTAINER_LEN_OFFSET)?)?;
        let site_count = usize::try_from(read_u32(data, V1_SITE_COUNT_OFFSET)?)?;
        let cave_count = usize::try_from(read_u32(data, V1_CAVE_COUNT_OFFSET)?)?;
        ensure!(site_count > 0, "restore record has no patched sites");

        let mut cursor = V1_HEADER_SIZE;
        let container_state = get_slice(data, cursor, container_len)
            .context("restore record is truncated in container state")?
            .to_vec();
        cursor += container_len;

        let sites_bytes = site_count
            .checked_mul(V1_SITE_SIZE)
            .context("site overflow")?;
        let sites_end = cursor
            .checked_add(sites_bytes)
            .context("restore record site table overflow")?;
        ensure!(
            data.len() >= sites_end,
            "restore record is truncated: {site_count} sites need {sites_end} bytes, found {}",
            data.len()
        );
        let mut sites = Vec::with_capacity(site_count);
        for index in 0..site_count {
            let base = cursor + index * V1_SITE_SIZE;
            let offset = read_u64(data, base)?;
            let kind = RestoreSiteKind::from_u8(data[base + 8])?;
            let length = data[base + 9];
            ensure!(
                length > 0 && usize::from(length) <= MAXIMUM_SITE_LENGTH,
                "restore site {index} has an invalid length"
            );
            let mut bytes = [0u8; MAXIMUM_SITE_LENGTH];
            bytes.copy_from_slice(&data[base + 16..base + V1_SITE_SIZE]);
            sites.push(RestoreSite {
                kind,
                offset,
                bytes,
                length,
            });
        }
        cursor = sites_end;

        let mut caves = Vec::with_capacity(cave_count);
        for index in 0..cave_count {
            let header = get_slice(data, cursor, V1_CAVE_HEADER_SIZE)
                .with_context(|| format!("restore record is truncated at cave {index}"))?;
            let offset = read_u64(header, 0)?;
            let size = read_u64(header, 8)?;
            let pattern_len = usize::try_from(read_u32(header, 16)?)?;
            ensure!(
                pattern_len > 0,
                "restore cave {index} has an empty padding pattern"
            );
            cursor += V1_CAVE_HEADER_SIZE;
            let padding_pattern = get_slice(data, cursor, pattern_len)
                .with_context(|| format!("restore record is truncated in cave {index} pattern"))?
                .to_vec();
            cursor += pattern_len;
            caves.push(RestoreCave {
                offset,
                size,
                padding_pattern,
            });
        }

        ensure!(
            cursor == data.len(),
            "restore record has {} trailing bytes",
            data.len() - cursor
        );

        Ok(Self {
            e_machine,
            content_sha256,
            original_content_len,
            container_state,
            sites,
            caves,
            capsule_offset,
        })
    }

    /// Undo the injection on the *decompressed* image, without cutting the
    /// capsule out: the caller owns the container layout.
    ///
    /// Every patched instruction has to still differ from the recorded bytes,
    /// which is what makes restoring an unpatched or half-patched image fail
    /// instead of corrupting it.
    #[allow(dead_code)]
    pub fn apply(&self, content: &mut [u8]) -> Result<()> {
        for site in &self.sites {
            ensure!(
                !site.is_intact(content)?,
                "the image is already restored: site 0x{:x} still holds its original bytes",
                site.offset
            );
            site.write(content)?;
        }
        for cave in &self.caves {
            cave.apply(content)?;
        }
        Ok(())
    }

    /// The checks that do not depend on the container: the restored image has
    /// the recorded length and digests to the recorded SHA-256.
    #[allow(dead_code)]
    pub fn verify(&self, content: &[u8]) -> Result<()> {
        let expected = usize::try_from(self.original_content_len)?;
        ensure!(
            content.len() == expected,
            "restored image is 0x{:x} bytes, the record says 0x{expected:x}",
            content.len()
        );
        let digest = sha256_bytes(content);
        ensure!(
            digest == self.content_sha256,
            "restored image does not match the recorded SHA-256"
        );
        Ok(())
    }
}

/// What a restore did, in the order the CLI prints it.
#[allow(dead_code)]
#[derive(Debug)]
pub struct RestoreReport {
    pub arch: &'static ArchDescriptor,
    pub capsule_offset: usize,
    pub capsule_size: usize,
    pub patched_sites: usize,
    pub patched_caves: usize,
    pub original_content_len: u64,
    pub details: Vec<(&'static str, String)>,
}

/// The restored kernel block, ready to be put back into the boot image.
#[allow(dead_code)]
#[derive(Debug)]
pub struct RestoredImage {
    pub image: Vec<u8>,
    pub report: RestoreReport,
}

impl std::fmt::Display for RestoreReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(
            f,
            "- Architecture: {} ({})",
            self.arch.name, self.arch.container_name
        )?;
        writeln!(
            f,
            "- Capsule: offset 0x{:x}, {} bytes removed",
            self.capsule_offset, self.capsule_size
        )?;
        writeln!(
            f,
            "- Undone: {} patched instructions, {} bootstrap {}",
            self.patched_sites,
            self.patched_caves,
            if self.patched_caves == 1 {
                "cave"
            } else {
                "caves"
            }
        )?;
        writeln!(
            f,
            "- Kernel image: 0x{:x} bytes, SHA-256 matches the original",
            self.original_content_len
        )?;
        for (label, value) in &self.details {
            if label.is_empty() {
                writeln!(f, "- {value}")?;
            } else {
                writeln!(f, "- {label}: {value}")?;
            }
        }
        Ok(())
    }
}

/// A previous injection that was undone, ready to be patched again.
#[derive(Debug)]
pub struct Undone {
    /// The image as it was before that injection.
    pub content: Vec<u8>,
    pub replaced: ReplacedInjection,
    /// The opaque container state bytes the previous record carried.
    pub original_container_state: Vec<u8>,
}

/// What `boot-patch-v2` had to undo before it could patch again.
#[derive(Clone, Copy, Debug)]
pub struct ReplacedInjection {
    pub capsule_offset: usize,
    pub capsule_size: usize,
    pub patched_sites: usize,
}

impl Undone {
    pub fn new(content: Vec<u8>, patched: &PatchedImage) -> Self {
        Self {
            content,
            replaced: ReplacedInjection {
                capsule_offset: patched.capsule_offset,
                capsule_size: patched.capsule_size,
                patched_sites: patched.record.sites.len(),
            },
            original_container_state: patched.record.container_state.clone(),
        }
    }
}

/// The capsule and the record inside it, located in a decompressed image.
#[derive(Debug)]
pub struct PatchedImage {
    pub capsule_offset: usize,
    pub capsule_size: usize,
    pub record: RestoreRecord,
}

/// Find the capsule in `content` and parse the restore record it carries,
/// returning both the [`PatchedImage`] and its parsed [`CapsuleView`].
pub fn open_injection_with_capsule(
    content: &[u8],
    e_machine: u16,
) -> Result<Option<(PatchedImage, CapsuleView)>> {
    let scan = scan_capsules(content);
    let mut found: Option<(PatchedImage, CapsuleView)> = None;
    let mut without_record = false;
    let mut invalid_record: Option<String> = None;
    for capsule in scan.capsules {
        // The bootstrap object embeds the header constants as literals, which
        // look exactly like a capsule header; the record is what tells the two
        // apart.
        let Some(restore) = capsule.restore.clone() else {
            without_record = true;
            continue;
        };
        let record = match RestoreRecord::parse(&content[restore], e_machine) {
            Ok(record) => record,
            Err(error) => {
                invalid_record = Some(error.to_string());
                continue;
            }
        };
        ensure!(
            record.capsule_offset == u64::try_from(capsule.offset)?,
            "restore record points at capsule 0x{:x}, the capsule is at 0x{:x}",
            record.capsule_offset,
            capsule.offset
        );
        ensure!(
            found.is_none(),
            "the image contains more than one capsule (0x{:x} and 0x{:x})",
            found
                .as_ref()
                .map_or(0, |(patched, _)| patched.capsule_offset),
            capsule.offset
        );
        found = Some((
            PatchedImage {
                capsule_offset: capsule.offset,
                capsule_size: capsule.size,
                record,
            },
            capsule,
        ));
    }
    if found.is_none() {
        if let Some(message) = invalid_record {
            return Err(Error::InvalidRestoreRecord(message).into());
        }
        if let Some(err) = scan.corrupt_v3 {
            return Err(err);
        }
        if let Some(legacy) = scan.legacy_v2 {
            return Err(Error::LegacyCapsule(format!(
                "the kernel image carries a legacy v{} capsule at 0x{:x} without a restore record; re-flash or repatch from the stock kernel image",
                legacy.version, legacy.offset
            ))
            .into());
        }
        if without_record {
            return Err(Error::LegacyCapsule(
                "the kernel image is patched by an older boot-patch-v2 without a restore record; re-patch the stock image instead of updating this one"
                    .to_owned(),
            )
            .into());
        }
    }
    Ok(found)
}

/// Find the capsule in `content` and parse the restore record it carries, if
/// the image carries one at all.
pub fn open_injection(content: &[u8], e_machine: u16) -> Result<Option<PatchedImage>> {
    Ok(open_injection_with_capsule(content, e_machine)?.map(|(patched, _)| patched))
}

/// [`open_injection`], but an image without a capsule is an error.
pub fn open_patched_image(
    content: &[u8],
    e_machine: u16,
    _container: &str,
) -> Result<PatchedImage> {
    open_injection(content, e_machine)?.ok_or_else(|| anyhow::Error::new(Error::NotPatched))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{EM_AARCH64, EM_X86_64};

    fn sample_container_x86(syssize: u32, init_size: u32) -> Vec<u8> {
        let mut state = Vec::with_capacity(8);
        state.extend_from_slice(&syssize.to_le_bytes());
        state.extend_from_slice(&init_size.to_le_bytes());
        state
    }

    fn sample_record() -> RestoreRecord {
        RestoreRecord::new(
            EM_X86_64,
            b"the original decompressed image",
            sample_container_x86(0x1234, 0x5678_9abc),
            vec![
                RestoreSite::new(RestoreSiteKind::DirectCall, 0x10, &[0xe8, 1, 2, 3, 4]).unwrap(),
                RestoreSite::new(
                    RestoreSiteKind::Immediate,
                    0x1000,
                    &[0x48, 0x81, 0xee, 0, 0, 0, 0],
                )
                .unwrap(),
            ],
            vec![RestoreCave::single_byte(0x2000, 0x40, 0xcc).unwrap()],
            0x3000,
        )
        .unwrap()
    }

    #[test]
    fn records_round_trip() {
        let multi_cave = RestoreRecord::new(
            243,
            b"riscv image",
            vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10],
            vec![
                RestoreSite::new(
                    RestoreSiteKind::DirectCall,
                    0x40,
                    &[0x97, 0, 0, 0, 0xe7, 0, 0, 0],
                )
                .unwrap(),
                RestoreSite::new(RestoreSiteKind::Custom, 0x80, &[0x13, 0x00]).unwrap(),
            ],
            vec![
                RestoreCave::new(0x1000, 12, vec![0x13, 0x00, 0x00, 0x00]).unwrap(),
                RestoreCave::new(0x2000, 8, vec![0x01, 0x00]).unwrap(),
            ],
            0x30_0040,
        )
        .unwrap();

        for record in [
            sample_record(),
            RestoreRecord::new(
                EM_AARCH64,
                b"image",
                0x30_0000_u64.to_le_bytes().to_vec(),
                vec![
                    RestoreSite::new(RestoreSiteKind::DirectCall, 0x40, &[0x94, 0, 0, 1]).unwrap(),
                ],
                vec![RestoreCave::single_byte(0x1000, 0x80, 0).unwrap()],
                0x30_0040,
            )
            .unwrap(),
            multi_cave,
        ] {
            let encoded = record.encode().unwrap();
            assert_eq!(encoded.len(), record.encoded_len().unwrap());
            assert_eq!(read_u16(&encoded, 4).unwrap(), RESTORE_VERSION);
            let parsed = RestoreRecord::parse(&encoded, record.e_machine).unwrap();
            assert_eq!(parsed, record);
        }
    }

    #[test]
    fn rejects_unusable_records() {
        let encoded = sample_record().encode().unwrap();
        let mut unknown_version = encoded.clone();
        unknown_version[4..6].copy_from_slice(&(RESTORE_VERSION + 1).to_le_bytes());
        let mut no_magic = encoded.clone();
        no_magic[0] = b'X';

        for (label, bytes, arch, expected) in [
            (
                "unknown version",
                unknown_version,
                EM_X86_64,
                "is not supported",
            ),
            (
                "another architecture",
                encoded.clone(),
                EM_AARCH64,
                "different architecture",
            ),
            (
                "truncated",
                encoded[..V1_HEADER_SIZE - 1].to_vec(),
                EM_X86_64,
                "truncated",
            ),
            ("no magic", no_magic, EM_X86_64, "magic"),
        ] {
            let error = RestoreRecord::parse(&bytes, arch).unwrap_err();
            assert!(error.to_string().contains(expected), "{label}: {error}");
        }
    }

    /// Put the recorded bytes and multi-byte/multi-cave padding back, then
    /// prove the result matches the recorded SHA-256.
    #[test]
    fn apply_restores_the_recorded_bytes_and_multi_caves() {
        let mut original = (0..0x4000u32)
            .map(|index| (index % 251) as u8)
            .collect::<Vec<u8>>();
        let pattern = [0x13u8, 0x00, 0x00, 0x00];
        for chunk in original[0x2000..0x2040].chunks_mut(pattern.len()) {
            chunk.copy_from_slice(&pattern);
        }
        original[0x2800..0x2820].fill(0xcc);
        let record = RestoreRecord::new(
            EM_X86_64,
            &original,
            sample_container_x86(1, 2),
            vec![
                RestoreSite::new(RestoreSiteKind::DirectCall, 0x10, &original[0x10..0x15]).unwrap(),
                RestoreSite::new(
                    RestoreSiteKind::Immediate,
                    0x1000,
                    &original[0x1000..0x1007],
                )
                .unwrap(),
            ],
            vec![
                RestoreCave::new(0x2000, 0x40, pattern.to_vec()).unwrap(),
                RestoreCave::single_byte(0x2800, 0x20, 0xcc).unwrap(),
            ],
            0x3000,
        )
        .unwrap();

        let mut patched = original.clone();
        patched[0x10..0x15].copy_from_slice(&[0xe8, 9, 9, 9, 9]);
        patched[0x1000..0x1007].copy_from_slice(&[0x48, 0x81, 0xee, 7, 7, 7, 7]);
        patched[0x2000..0x2040].fill(0x90);
        patched[0x2800..0x2820].fill(0x90);
        patched.resize(original.len() + 0x10, 0);

        record.apply(&mut patched).unwrap();
        assert_eq!(patched[..original.len()], original);
        record.verify(&patched[..original.len()]).unwrap();

        // Applying it again would write the same bytes back, which is reported
        // rather than silently redone.
        let error = record.apply(&mut patched).unwrap_err();
        assert!(error.to_string().contains("already restored"), "{error}");
    }

    #[test]
    fn verify_rejects_a_modified_image() {
        let record = sample_record();
        let mut content = vec![0u8; record.original_content_len as usize];
        let error = record.verify(&content).unwrap_err();
        assert!(error.to_string().contains("SHA-256"), "{error}");
        content.push(0);
        let error = record.verify(&content).unwrap_err();
        assert!(error.to_string().contains("bytes"), "{error}");
    }

    #[test]
    fn open_patched_image_rejects_legacy_v2_and_corrupt_v3_and_clean_images() {
        // Clean image -> Error::NotPatched
        let clean = vec![0u8; 0x200];
        let err = open_patched_image(&clean, EM_X86_64, "bzImage").unwrap_err();
        assert!(matches!(
            err.downcast_ref::<Error>(),
            Some(Error::NotPatched)
        ));

        // Legacy v2 capsule -> Error::LegacyCapsule
        let mut legacy = vec![0u8; 0x200];
        legacy[0x80..0x88].copy_from_slice(crate::payload::capsule::CAPSULE_MAGIC);
        write_u32(
            &mut legacy,
            0x88,
            crate::payload::capsule::LEGACY_V2_CAPSULE_VERSION,
        )
        .unwrap();
        write_u32(
            &mut legacy,
            0x8c,
            crate::payload::capsule::LEGACY_V2_CAPSULE_HEADER_SIZE as u32,
        )
        .unwrap();
        write_u64(&mut legacy, 0x90, 0x100).unwrap();
        let err = open_patched_image(&legacy, EM_X86_64, "bzImage").unwrap_err();
        assert!(
            matches!(err.downcast_ref::<Error>(), Some(Error::LegacyCapsule(_))),
            "{err}"
        );

        // Corrupted v3 payload -> SHA-256 error, NOT NotPatched
        let record = sample_record().encode().unwrap();
        let capsule = crate::payload::capsule::build_capsule_at(
            0x1000,
            0x1000,
            &[crate::payload::capsule::CapsuleModuleInput {
                module: b"module-payload",
                fixup_bytes: &[],
                fixup_count: 0,
                params: "",
                optional: false,
            }],
            Some(&record),
        )
        .unwrap();
        let mut image = vec![0u8; 0x1000];
        image.extend_from_slice(&capsule.data);
        let view = crate::payload::capsule::open_capsule(&image, 0x1000).unwrap();
        image[view.modules[0].module_offset] ^= 0xff;
        let err = open_patched_image(&image, EM_X86_64, "bzImage").unwrap_err();
        assert!(err.to_string().contains("SHA-256"), "{err}");
    }
}
