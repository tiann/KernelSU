//!
//! The `KSULKM1` capsule: chained module payloads, per-module fixup tables,
//! contiguous `args_pool` for `load_module()` params, and the self-contained
//! restore record, appended to the kernel image.

#[cfg(test)]
use anyhow::bail;
use anyhow::{Context, Result, ensure};

use crate::bytes::{
    checked_align_up, find_subslice, get_slice, read_u32, read_u64, sha256_bytes, write_u32,
    write_u64,
};

pub const CAPSULE_MAGIC: &[u8; 8] = b"KSULKM1\0";

/// Capsule v3 supports chained multi-module loading (`a.ko -> b.ko -> ...`)
/// with a 128-byte global header followed by `module_count` 64-byte
/// `ModuleEntry` records and a contiguous read-only `args_pool`.
pub const CAPSULE_VERSION: u32 = 3;

pub const CAPSULE_ALIGNMENT: usize = 4096;
pub const CAPSULE_HEADER_SIZE: usize = 128;
pub const MODULE_ENTRY_SIZE: usize = 64;
pub const LEGACY_V2_CAPSULE_VERSION: u32 = 2;
pub const LEGACY_V2_CAPSULE_HEADER_SIZE: usize = 112;

pub const CAPSULE_FLAG_SHN_ABS_FIXUPS: u64 = 1;
/// The capsule carries a [`crate::payload::restore_record::RestoreRecord`].
pub const CAPSULE_FLAG_RESTORE_RECORD: u64 = 2;

/// ModuleEntry flag: continue the chain if loading this module fails.
pub const MOD_FLAG_OPTIONAL: u64 = 1 << 0;
/// ModuleEntry flag: this module carries `SHN_ABS` fixups.
pub const MOD_FLAG_SHN_ABS_FIXUPS: u64 = 1 << 1;

/// Upper bound of one module's `load_module()` params string, excluding the
/// NUL terminator.
pub const MAX_MODULE_PARAMS_SIZE: usize = 4096;

// v3 header offsets
const V3_MODULES_OFFSET_OFFSET: usize = 24;
const V3_MODULE_COUNT_OFFSET: usize = 32;
const V3_MODULE_ENTRY_SIZE_OFFSET: usize = 36;
const V3_FLAGS_OFFSET: usize = 40;
const V3_ARGS_REGION_OFFSET_OFFSET: usize = 48;
const V3_ARGS_REGION_SIZE_OFFSET: usize = 56;
const V3_CHAIN_SHA_OFFSET: usize = 64;
const V3_CHAIN_SHA_SIZE: usize = 32;
const V3_RESTORE_OFFSET_OFFSET: usize = 96;
const V3_RESTORE_SIZE_OFFSET: usize = 104;

// v3 ModuleEntry offsets (64 bytes per entry)
const ENTRY_MODULE_OFFSET: usize = 0;
const ENTRY_MODULE_SIZE: usize = 8;
const ENTRY_FIXUP_OFFSET: usize = 16;
const ENTRY_FIXUP_COUNT: usize = 24;
const ENTRY_ARGS_OFFSET: usize = 32;
const ENTRY_FLAGS_OFFSET: usize = 40;

/// Input descriptor for a single module placed into a v3 capsule.
#[derive(Clone, Copy, Debug)]
pub struct CapsuleModuleInput<'a> {
    pub module: &'a [u8],
    pub fixup_bytes: &'a [u8],
    pub fixup_count: usize,
    pub params: &'a str,
    pub optional: bool,
}

/// File/relative layout offsets for one module inside a built [`Capsule`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CapsuleModuleLayout {
    pub module_offset: usize,
    pub module_size: usize,
    pub fixup_offset: usize,
    pub fixup_count: usize,
    pub args_offset: usize,
    pub flags: u64,
}

#[derive(Debug)]
pub struct Capsule {
    pub data: Vec<u8>,
    pub file_offset: usize,
    #[allow(dead_code)]
    pub image_size: usize,
    pub args_region_offset: usize,
    pub args_region_size: usize,
    #[allow(dead_code)]
    pub modules: Vec<CapsuleModuleLayout>,
}

struct ChainDigestEntry<'a> {
    module: &'a [u8],
    fixup_bytes: &'a [u8],
    fixup_count: usize,
    params: &'a [u8],
    optional: bool,
}

fn chain_sha256_entries(entries: &[ChainDigestEntry<'_>]) -> Result<[u8; 32]> {
    let mut material = Vec::new();
    material.extend_from_slice(&u32::try_from(entries.len())?.to_le_bytes());
    for entry in entries {
        material.extend_from_slice(&u64::try_from(entry.module.len())?.to_le_bytes());
        material.extend_from_slice(&sha256_bytes(entry.module));
        material.extend_from_slice(&u64::try_from(entry.fixup_count)?.to_le_bytes());
        material.extend_from_slice(&sha256_bytes(entry.fixup_bytes));
        material.extend_from_slice(&u64::try_from(entry.params.len())?.to_le_bytes());
        material.extend_from_slice(entry.params);
        material.push(u8::from(entry.optional));
    }
    Ok(sha256_bytes(&material))
}

struct PlannedModule {
    rel_module_offset: usize,
    rel_fixup_offset: usize,
    rel_args_offset: usize,
    flags: u64,
}

/// Build the `KSULKM1` v3 capsule at an explicit image offset.
///
/// `image_size` is the size the caller's kernel image (arm64 `Image`, or the
/// decompressed x86-64 payload) will have once the capsule is installed; it is
/// only used to compute the reported capsule end.
pub fn build_capsule_at(
    capsule_offset: usize,
    image_size: usize,
    modules: &[CapsuleModuleInput<'_>],
    restore_record: Option<&[u8]>,
) -> Result<Capsule> {
    ensure!(!modules.is_empty(), "capsule requires at least one module");
    let _ = image_size;

    let module_count = u32::try_from(modules.len()).context("module count overflow")?;
    let table_size = modules
        .len()
        .checked_mul(MODULE_ENTRY_SIZE)
        .context("capsule module table overflow")?;
    let mut cursor = CAPSULE_HEADER_SIZE
        .checked_add(table_size)
        .context("capsule header overflow")?;

    let mut planned = Vec::with_capacity(modules.len());
    let mut args_pool = Vec::new();
    let mut any_fixups = false;

    for (index, entry) in modules.iter().enumerate() {
        ensure!(
            entry.fixup_bytes.len() == entry.fixup_count.saturating_mul(16),
            "module #{index} fixup table length does not match its entry count"
        );
        ensure!(
            !entry.params.as_bytes().contains(&0),
            "module #{index} params must not contain a NUL byte"
        );
        ensure!(
            entry.params.len() <= MAX_MODULE_PARAMS_SIZE,
            "module #{index} params are {} bytes, the limit is {MAX_MODULE_PARAMS_SIZE}",
            entry.params.len()
        );

        let rel_module_offset = checked_align_up(cursor, 16)?;
        let module_end = rel_module_offset
            .checked_add(entry.module.len())
            .context("capsule module offset overflow")?;
        let rel_fixup_offset = checked_align_up(module_end, 16)?;
        let fixup_end = rel_fixup_offset
            .checked_add(entry.fixup_bytes.len())
            .context("capsule fixup offset overflow")?;
        cursor = fixup_end;

        let mut flags = 0u64;
        if entry.optional {
            flags |= MOD_FLAG_OPTIONAL;
        }
        if entry.fixup_count > 0 {
            flags |= MOD_FLAG_SHN_ABS_FIXUPS;
            any_fixups = true;
        }

        planned.push(PlannedModule {
            rel_module_offset,
            rel_fixup_offset,
            rel_args_offset: 0,
            flags,
        });
    }

    // Place all module parameter strings contiguously inside `args_pool`,
    // each NUL-terminated.
    let args_region_relative_offset = checked_align_up(cursor, 16)?;
    for (index, entry) in modules.iter().enumerate() {
        let rel_in_pool = args_pool.len();
        let rel_args_offset = args_region_relative_offset
            .checked_add(rel_in_pool)
            .context("capsule args offset overflow")?;
        planned[index].rel_args_offset = rel_args_offset;
        args_pool.extend_from_slice(entry.params.as_bytes());
        args_pool.push(0);
    }
    let args_region_size = args_pool.len();
    let args_region_end = args_region_relative_offset
        .checked_add(args_region_size)
        .context("capsule args region overflow")?;

    let restore_relative_offset = checked_align_up(args_region_end, 8)?;
    let content_end = restore_relative_offset
        .checked_add(restore_record.map_or(0, <[u8]>::len))
        .context("capsule restore record offset overflow")?;
    let new_image_size = checked_align_up(
        capsule_offset
            .checked_add(content_end)
            .context("capsule image size overflow")?,
        CAPSULE_ALIGNMENT,
    )?;
    let capsule_size = new_image_size - capsule_offset;

    let mut global_flags = if any_fixups {
        CAPSULE_FLAG_SHN_ABS_FIXUPS
    } else {
        0
    };
    if restore_record.is_some() {
        global_flags |= CAPSULE_FLAG_RESTORE_RECORD;
    }

    let mut data = vec![0u8; capsule_size];
    data[..8].copy_from_slice(CAPSULE_MAGIC);
    write_u32(&mut data, 8, CAPSULE_VERSION)?;
    write_u32(&mut data, 12, u32::try_from(CAPSULE_HEADER_SIZE)?)?;
    write_u64(&mut data, 16, u64::try_from(capsule_size)?)?;
    write_u64(
        &mut data,
        V3_MODULES_OFFSET_OFFSET,
        u64::try_from(CAPSULE_HEADER_SIZE)?,
    )?;
    write_u32(&mut data, V3_MODULE_COUNT_OFFSET, module_count)?;
    write_u32(
        &mut data,
        V3_MODULE_ENTRY_SIZE_OFFSET,
        u32::try_from(MODULE_ENTRY_SIZE)?,
    )?;
    write_u64(&mut data, V3_FLAGS_OFFSET, global_flags)?;
    write_u64(
        &mut data,
        V3_ARGS_REGION_OFFSET_OFFSET,
        u64::try_from(args_region_relative_offset)?,
    )?;
    write_u64(
        &mut data,
        V3_ARGS_REGION_SIZE_OFFSET,
        u64::try_from(args_region_size)?,
    )?;
    let digest_entries: Vec<ChainDigestEntry<'_>> = modules
        .iter()
        .map(|entry| ChainDigestEntry {
            module: entry.module,
            fixup_bytes: entry.fixup_bytes,
            fixup_count: entry.fixup_count,
            params: entry.params.as_bytes(),
            optional: entry.optional,
        })
        .collect();
    data[V3_CHAIN_SHA_OFFSET..V3_CHAIN_SHA_OFFSET + V3_CHAIN_SHA_SIZE]
        .copy_from_slice(&chain_sha256_entries(&digest_entries)?);

    let mut layouts = Vec::with_capacity(modules.len());
    for (index, (entry, plan)) in modules.iter().zip(planned.iter()).enumerate() {
        let entry_offset = CAPSULE_HEADER_SIZE + index * MODULE_ENTRY_SIZE;
        write_u64(
            &mut data,
            entry_offset + ENTRY_MODULE_OFFSET,
            u64::try_from(plan.rel_module_offset)?,
        )?;
        write_u64(
            &mut data,
            entry_offset + ENTRY_MODULE_SIZE,
            u64::try_from(entry.module.len())?,
        )?;
        write_u64(
            &mut data,
            entry_offset + ENTRY_FIXUP_OFFSET,
            u64::try_from(plan.rel_fixup_offset)?,
        )?;
        write_u64(
            &mut data,
            entry_offset + ENTRY_FIXUP_COUNT,
            u64::try_from(entry.fixup_count)?,
        )?;
        write_u64(
            &mut data,
            entry_offset + ENTRY_ARGS_OFFSET,
            u64::try_from(plan.rel_args_offset)?,
        )?;
        write_u64(&mut data, entry_offset + ENTRY_FLAGS_OFFSET, plan.flags)?;

        data[plan.rel_module_offset..plan.rel_module_offset + entry.module.len()]
            .copy_from_slice(entry.module);
        data[plan.rel_fixup_offset..plan.rel_fixup_offset + entry.fixup_bytes.len()]
            .copy_from_slice(entry.fixup_bytes);

        layouts.push(CapsuleModuleLayout {
            module_offset: capsule_offset + plan.rel_module_offset,
            module_size: entry.module.len(),
            fixup_offset: capsule_offset + plan.rel_fixup_offset,
            fixup_count: entry.fixup_count,
            args_offset: capsule_offset + plan.rel_args_offset,
            flags: plan.flags,
        });
    }

    data[args_region_relative_offset..args_region_relative_offset + args_region_size]
        .copy_from_slice(&args_pool);

    if let Some(record) = restore_record {
        ensure!(
            !record.is_empty(),
            "an empty restore record cannot be restored from"
        );
        write_u64(
            &mut data,
            V3_RESTORE_OFFSET_OFFSET,
            u64::try_from(restore_relative_offset)?,
        )?;
        write_u64(
            &mut data,
            V3_RESTORE_SIZE_OFFSET,
            u64::try_from(record.len())?,
        )?;
        data[restore_relative_offset..restore_relative_offset + record.len()]
            .copy_from_slice(record);
    }

    Ok(Capsule {
        data,
        file_offset: capsule_offset,
        image_size: new_image_size,
        args_region_offset: capsule_offset + args_region_relative_offset,
        args_region_size,
        modules: layouts,
    })
}

/// Parsed metadata for one module entry inside a [`CapsuleView`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapsuleModuleView {
    pub module_offset: usize,
    pub module_size: usize,
    pub fixup_offset: usize,
    pub fixup_count: usize,
    pub args_offset: usize,
    pub flags: u64,
}

/// A parsed capsule header, plus where its restore record lives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapsuleView {
    /// Offset of the capsule inside the decompressed kernel image.
    pub offset: usize,
    /// Length of the capsule, i.e. how many bytes have to be cut back out.
    pub size: usize,
    pub version: u32,
    pub header_size: usize,
    pub flags: u64,
    pub args_region_offset: usize,
    pub args_region_size: usize,
    pub modules: Vec<CapsuleModuleView>,
    /// Absolute range of the restore record inside the image, when present.
    pub restore: Option<std::ops::Range<usize>>,
}

fn parse_restore_range(
    offset: usize,
    size: usize,
    flags: u64,
    header: &[u8],
    restore_offset_slot: usize,
    restore_size_slot: usize,
) -> Result<Option<std::ops::Range<usize>>> {
    if flags & CAPSULE_FLAG_RESTORE_RECORD == 0 {
        return Ok(None);
    }
    let restore_offset = usize::try_from(read_u64(header, restore_offset_slot)?)?;
    let restore_size = usize::try_from(read_u64(header, restore_size_slot)?)?;
    ensure!(
        restore_size > 0
            && restore_offset
                .checked_add(restore_size)
                .is_some_and(|end| end <= size),
        "capsule restore record is outside the capsule"
    );
    Ok(Some(
        offset + restore_offset..offset + restore_offset + restore_size,
    ))
}

fn open_capsule_multi(
    content: &[u8],
    offset: usize,
    size: usize,
    header: &[u8],
) -> Result<CapsuleView> {
    let modules_offset = usize::try_from(read_u64(header, V3_MODULES_OFFSET_OFFSET)?)?;
    ensure!(
        modules_offset == CAPSULE_HEADER_SIZE,
        "capsule modules_offset {modules_offset} != {CAPSULE_HEADER_SIZE}"
    );
    let module_count = usize::try_from(read_u32(header, V3_MODULE_COUNT_OFFSET)?)?;
    ensure!(module_count >= 1, "capsule module_count must be >= 1");
    let module_entry_size = usize::try_from(read_u32(header, V3_MODULE_ENTRY_SIZE_OFFSET)?)?;
    ensure!(
        module_entry_size == MODULE_ENTRY_SIZE,
        "capsule module_entry_size {module_entry_size} != {MODULE_ENTRY_SIZE}"
    );
    let table_end = modules_offset
        .checked_add(
            module_count
                .checked_mul(MODULE_ENTRY_SIZE)
                .context("capsule module table overflow")?,
        )
        .context("capsule module table end overflow")?;
    ensure!(
        table_end <= size,
        "capsule module table extends past capsule end"
    );

    let flags = read_u64(header, V3_FLAGS_OFFSET)?;
    let args_region_offset = usize::try_from(read_u64(header, V3_ARGS_REGION_OFFSET_OFFSET)?)?;
    let args_region_size = usize::try_from(read_u64(header, V3_ARGS_REGION_SIZE_OFFSET)?)?;
    let args_region_end = args_region_offset
        .checked_add(args_region_size)
        .context("capsule args region overflow")?;
    ensure!(
        args_region_size >= 1 && args_region_end <= size,
        "capsule args_pool is outside the capsule"
    );

    let mut modules = Vec::with_capacity(module_count);
    let mut digest_entries = Vec::with_capacity(module_count);
    for index in 0..module_count {
        let entry_off = offset + modules_offset + index * MODULE_ENTRY_SIZE;
        let entry = get_slice(content, entry_off, MODULE_ENTRY_SIZE)?;
        let module_offset = usize::try_from(read_u64(entry, ENTRY_MODULE_OFFSET)?)?;
        let module_size = usize::try_from(read_u64(entry, ENTRY_MODULE_SIZE)?)?;
        let fixup_offset = usize::try_from(read_u64(entry, ENTRY_FIXUP_OFFSET)?)?;
        let fixup_count = usize::try_from(read_u64(entry, ENTRY_FIXUP_COUNT)?)?;
        let args_offset = usize::try_from(read_u64(entry, ENTRY_ARGS_OFFSET)?)?;
        let entry_flags = read_u64(entry, ENTRY_FLAGS_OFFSET)?;

        ensure!(
            module_offset
                .checked_add(module_size)
                .is_some_and(|end| end <= size),
            "capsule module #{index} is outside the capsule"
        );
        let fixup_bytes_len = fixup_count
            .checked_mul(16)
            .context("capsule module fixup size overflow")?;
        ensure!(
            fixup_offset
                .checked_add(fixup_bytes_len)
                .is_some_and(|end| end <= size),
            "capsule module #{index} fixups are outside the capsule"
        );
        ensure!(
            args_offset >= args_region_offset && args_offset < args_region_end,
            "capsule module #{index} args_offset is outside args_pool"
        );
        let args_tail = get_slice(content, offset + args_offset, args_region_end - args_offset)?;
        let nul_pos = args_tail
            .iter()
            .position(|&byte| byte == 0)
            .with_context(|| {
                format!(
                    "capsule module #{index} args string is not NUL-terminated inside args_pool"
                )
            })?;

        let module_slice = get_slice(content, offset + module_offset, module_size)?;
        let fixup_slice = get_slice(content, offset + fixup_offset, fixup_bytes_len)?;
        digest_entries.push(ChainDigestEntry {
            module: module_slice,
            fixup_bytes: fixup_slice,
            fixup_count,
            params: &args_tail[..nul_pos],
            optional: (entry_flags & MOD_FLAG_OPTIONAL) != 0,
        });

        modules.push(CapsuleModuleView {
            module_offset: offset + module_offset,
            module_size,
            fixup_offset: offset + fixup_offset,
            fixup_count,
            args_offset: offset + args_offset,
            flags: entry_flags,
        });
    }

    let restore = parse_restore_range(
        offset,
        size,
        flags,
        header,
        V3_RESTORE_OFFSET_OFFSET,
        V3_RESTORE_SIZE_OFFSET,
    )?;

    let expected_sha = &header[V3_CHAIN_SHA_OFFSET..V3_CHAIN_SHA_OFFSET + V3_CHAIN_SHA_SIZE];
    let actual_sha = chain_sha256_entries(&digest_entries)?;
    ensure!(
        actual_sha == expected_sha,
        "capsule at 0x{offset:x} failed chain SHA-256 verification"
    );

    Ok(CapsuleView {
        offset,
        size,
        version: CAPSULE_VERSION,
        header_size: CAPSULE_HEADER_SIZE,
        flags,
        args_region_offset: offset + args_region_offset,
        args_region_size,
        modules,
        restore,
    })
}

/// Detected legacy v2 capsule that cannot be restored or updated in-place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LegacyCapsuleHit {
    pub offset: usize,
    pub size: usize,
    pub version: u32,
}

/// Result of scanning a decompressed image for capsule headers.
#[derive(Debug, Default)]
pub struct CapsuleScan {
    pub capsules: Vec<CapsuleView>,
    pub legacy_v2: Option<LegacyCapsuleHit>,
    pub corrupt_v3: Option<anyhow::Error>,
}

/// Read the capsule header at `offset`, checking that every field it claims
/// stays inside the image. Supports the v3 multi-module capsule.
#[cfg(test)]
pub fn open_capsule(content: &[u8], offset: usize) -> Result<CapsuleView> {
    let prefix = get_slice(content, offset, 24)
        .with_context(|| format!("capsule header at 0x{offset:x} is outside the image"))?;
    ensure!(
        &prefix[..8] == CAPSULE_MAGIC,
        "capsule magic at 0x{offset:x} is missing"
    );
    let version = read_u32(prefix, 8)?;
    let header_size = usize::try_from(read_u32(prefix, 12)?)?;
    let size = usize::try_from(read_u64(prefix, 16)?)?;
    if version == LEGACY_V2_CAPSULE_VERSION && header_size == LEGACY_V2_CAPSULE_HEADER_SIZE {
        ensure!(
            size >= LEGACY_V2_CAPSULE_HEADER_SIZE,
            "legacy v2 capsule size is too small"
        );
        let end = offset.checked_add(size).context("capsule end overflow")?;
        ensure!(
            end <= content.len(),
            "legacy v2 capsule at 0x{offset:x} ends at 0x{end:x}, past the 0x{:x} byte image",
            content.len()
        );
        return Err(crate::error::Error::LegacyCapsule(format!(
            "the kernel image carries a legacy v2 capsule at 0x{offset:x} without a restore record; re-flash or repatch from the stock kernel image"
        ))
        .into());
    }
    ensure!(
        header_size == CAPSULE_HEADER_SIZE,
        "capsule header is {header_size} bytes, this build understands {CAPSULE_HEADER_SIZE}"
    );
    ensure!(size >= CAPSULE_HEADER_SIZE, "capsule size is too small");
    let end = offset.checked_add(size).context("capsule end overflow")?;
    ensure!(
        end <= content.len(),
        "capsule at 0x{offset:x} ends at 0x{end:x}, past the 0x{:x} byte image",
        content.len()
    );
    let header = get_slice(content, offset, CAPSULE_HEADER_SIZE)
        .with_context(|| format!("capsule header at 0x{offset:x} is outside the image"))?;

    match version {
        CAPSULE_VERSION => open_capsule_multi(content, offset, size, header),
        _ => bail!(
            "capsule version {version} is not supported (this build understands v{CAPSULE_VERSION})"
        ),
    }
}

/// Scan a decompressed image for valid v3 capsules, legacy v2 capsules, and
/// structurally recognizable but corrupted v3 capsules.
///
/// Scanning for the magic is not enough on its own: the bootstrap object embeds
/// the capsule's own header constants as literals (that is how the stub compares
/// against them), and they happen to spell out a valid magic prefix.
pub fn scan_capsules(content: &[u8]) -> CapsuleScan {
    let mut scan = CapsuleScan::default();
    let mut start = 0;
    while let Some(position) = find_subslice(content, CAPSULE_MAGIC, start) {
        start = position + 1;
        let Ok(prefix) = get_slice(content, position, 24) else {
            continue;
        };
        let Ok(version) = read_u32(prefix, 8) else {
            continue;
        };
        let Ok(header_size) = read_u32(prefix, 12).and_then(|v| Ok(usize::try_from(v)?)) else {
            continue;
        };
        let Ok(size) = read_u64(prefix, 16).and_then(|v| Ok(usize::try_from(v)?)) else {
            continue;
        };
        if version == LEGACY_V2_CAPSULE_VERSION && header_size == LEGACY_V2_CAPSULE_HEADER_SIZE {
            if size >= LEGACY_V2_CAPSULE_HEADER_SIZE
                && position
                    .checked_add(size)
                    .is_some_and(|end| end <= content.len())
            {
                scan.legacy_v2.get_or_insert(LegacyCapsuleHit {
                    offset: position,
                    size,
                    version,
                });
            }
            continue;
        }
        if version == CAPSULE_VERSION
            && header_size == CAPSULE_HEADER_SIZE
            && size >= CAPSULE_HEADER_SIZE
            && position
                .checked_add(size)
                .is_some_and(|end| end <= content.len())
        {
            let Ok(header) = get_slice(content, position, CAPSULE_HEADER_SIZE) else {
                continue;
            };
            match open_capsule_multi(content, position, size, header) {
                Ok(view) => scan.capsules.push(view),
                Err(error) => {
                    if read_u64(header, V3_MODULES_OFFSET_OFFSET).ok()
                        == Some(CAPSULE_HEADER_SIZE as u64)
                        && read_u32(header, V3_MODULE_ENTRY_SIZE_OFFSET).ok()
                            == Some(MODULE_ENTRY_SIZE as u32)
                    {
                        scan.corrupt_v3.get_or_insert(error);
                    }
                }
            }
        }
    }
    scan
}

#[cfg(test)]
pub fn find_capsules(content: &[u8]) -> Vec<CapsuleView> {
    scan_capsules(content).capsules
}

/// The link definitions that describe the capsule wire format.
///
/// The bootstrap object compares these against the bytes [`build_capsule_at`]
/// wrote, so the two sides have to be derived from the same constants: when
/// they drifted apart the stub silently skipped the injection.
pub fn capsule_wire_definitions() -> [(&'static str, u64); 3] {
    [
        ("ksu_capsule_magic", u64::from_le_bytes(*CAPSULE_MAGIC)),
        ("ksu_capsule_version", u64::from(CAPSULE_VERSION)),
        ("ksu_capsule_header_size", CAPSULE_HEADER_SIZE as u64),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bytes::{align_up, read_u32, read_u64};
    use crate::payload::restore_record::{
        RestoreCave, RestoreRecord, RestoreSite, RestoreSiteKind,
    };

    fn lookup(definitions: &[(&str, u64)], key: &str) -> u64 {
        definitions
            .iter()
            .find(|(name, _)| *name == key)
            .unwrap_or_else(|| panic!("no definition for {key}"))
            .1
    }

    #[test]
    fn capsule_wire_definitions_match_the_written_capsule() {
        let capsule = build_capsule_at(
            0x20_0000,
            0x20_0000,
            &[CapsuleModuleInput {
                module: b"module",
                fixup_bytes: &[0; 16],
                fixup_count: 1,
                params: "",
                optional: false,
            }],
            None,
        )
        .unwrap();
        let definitions = capsule_wire_definitions();
        assert_eq!(
            read_u64(&capsule.data, 0).unwrap(),
            lookup(&definitions, "ksu_capsule_magic")
        );
        assert_eq!(
            u64::from(read_u32(&capsule.data, 8).unwrap()),
            lookup(&definitions, "ksu_capsule_version")
        );
        assert_eq!(
            u64::from(read_u32(&capsule.data, 12).unwrap()),
            lookup(&definitions, "ksu_capsule_header_size")
        );
    }

    #[test]
    fn capsule_layout_matches_wire_format_for_chained_modules() {
        let mod_a = b"module-alpha";
        let mod_b = b"module-beta-longer";
        let fixups_a: Vec<u8> = (0u8..16).collect();
        let image_size = 0x20_0003;
        let capsule_offset = align_up(image_size, 16);
        let record = RestoreRecord::new(
            crate::types::EM_AARCH64,
            b"the original image",
            (image_size as u64).to_le_bytes().to_vec(),
            vec![RestoreSite::new(RestoreSiteKind::DirectCall, 0x40, &[0x94, 0, 0, 1]).unwrap()],
            vec![RestoreCave::single_byte(0x1000, 0x80, 0).unwrap()],
            capsule_offset,
        )
        .unwrap();
        let record_bytes = record.encode().unwrap();

        let capsule = build_capsule_at(
            capsule_offset,
            image_size,
            &[
                CapsuleModuleInput {
                    module: mod_a,
                    fixup_bytes: &fixups_a,
                    fixup_count: 1,
                    params: "a=1",
                    optional: false,
                },
                CapsuleModuleInput {
                    module: mod_b,
                    fixup_bytes: &[],
                    fixup_count: 0,
                    params: "bundled=1 norc=1",
                    optional: true,
                },
            ],
            Some(&record_bytes),
        )
        .unwrap();

        assert_eq!(capsule.file_offset, capsule_offset);
        assert!(capsule.image_size.is_multiple_of(CAPSULE_ALIGNMENT));
        assert_eq!(&capsule.data[..8], CAPSULE_MAGIC);
        assert_eq!(read_u32(&capsule.data, 8).unwrap(), CAPSULE_VERSION);
        assert_eq!(
            read_u32(&capsule.data, 12).unwrap(),
            CAPSULE_HEADER_SIZE as u32
        );
        assert_eq!(
            read_u64(&capsule.data, 16).unwrap(),
            capsule.data.len() as u64
        );
        assert_eq!(read_u64(&capsule.data, 24).unwrap(), 128);
        assert_eq!(read_u32(&capsule.data, 32).unwrap(), 2);
        assert_eq!(read_u32(&capsule.data, 36).unwrap(), 64);
        assert_eq!(
            read_u64(&capsule.data, 40).unwrap(),
            CAPSULE_FLAG_SHN_ABS_FIXUPS | CAPSULE_FLAG_RESTORE_RECORD
        );

        let args_region_rel = usize::try_from(read_u64(&capsule.data, 48).unwrap()).unwrap();
        let args_region_size = usize::try_from(read_u64(&capsule.data, 56).unwrap()).unwrap();
        assert_eq!(args_region_rel, capsule.args_region_offset - capsule_offset);
        assert_eq!(args_region_size, capsule.args_region_size);
        assert_eq!(
            &capsule.data[args_region_rel..args_region_rel + args_region_size],
            b"a=1\0bundled=1 norc=1\0"
        );
        assert_ne!(&capsule.data[64..96], &[0u8; 32]);

        // Verify both 64-byte ModuleEntry records
        let e0 = CAPSULE_HEADER_SIZE;
        let m0_off = usize::try_from(read_u64(&capsule.data, e0).unwrap()).unwrap();
        let m0_sz = usize::try_from(read_u64(&capsule.data, e0 + 8).unwrap()).unwrap();
        let f0_off = usize::try_from(read_u64(&capsule.data, e0 + 16).unwrap()).unwrap();
        let f0_cnt = usize::try_from(read_u64(&capsule.data, e0 + 24).unwrap()).unwrap();
        let a0_off = usize::try_from(read_u64(&capsule.data, e0 + 32).unwrap()).unwrap();
        let fl0 = read_u64(&capsule.data, e0 + 40).unwrap();
        assert_eq!(m0_off % 16, 0);
        assert_eq!(f0_off % 16, 0);
        assert_eq!(&capsule.data[m0_off..m0_off + m0_sz], mod_a);
        assert_eq!(f0_cnt, 1);
        assert_eq!(
            &capsule.data[f0_off..f0_off + fixups_a.len()],
            fixups_a.as_slice()
        );
        assert_eq!(&capsule.data[a0_off..a0_off + 4], b"a=1\0");
        assert_eq!(fl0, MOD_FLAG_SHN_ABS_FIXUPS);

        let e1 = CAPSULE_HEADER_SIZE + MODULE_ENTRY_SIZE;
        let m1_off = usize::try_from(read_u64(&capsule.data, e1).unwrap()).unwrap();
        let m1_sz = usize::try_from(read_u64(&capsule.data, e1 + 8).unwrap()).unwrap();
        let a1_off = usize::try_from(read_u64(&capsule.data, e1 + 32).unwrap()).unwrap();
        let fl1 = read_u64(&capsule.data, e1 + 40).unwrap();
        assert_eq!(m1_off % 16, 0);
        assert_eq!(&capsule.data[m1_off..m1_off + m1_sz], mod_b);
        assert_eq!(&capsule.data[a1_off..a1_off + 17], b"bundled=1 norc=1\0");
        assert_eq!(fl1, MOD_FLAG_OPTIONAL);

        let restore_offset = usize::try_from(read_u64(&capsule.data, 96).unwrap()).unwrap();
        let restore_size = usize::try_from(read_u64(&capsule.data, 104).unwrap()).unwrap();
        assert_eq!(
            &capsule.data[restore_offset..restore_offset + restore_size],
            record_bytes.as_slice()
        );
        assert!(restore_offset >= args_region_rel + args_region_size);

        let mut image = vec![0u8; capsule_offset];
        image.extend_from_slice(&capsule.data);
        let view = find_capsules(&image).into_iter().next().unwrap();
        assert_eq!(view.offset, capsule_offset);
        assert_eq!(view.version, CAPSULE_VERSION);
        assert_eq!(view.modules.len(), 2);
        assert_eq!(
            view.restore,
            Some(capsule_offset + restore_offset..capsule_offset + restore_offset + restore_size)
        );
        assert_eq!(open_capsule(&image, capsule_offset).unwrap(), view);
    }

    #[test]
    fn capsule_rejects_invalid_params_and_empty_chain() {
        assert!(build_capsule_at(0x20_0000, 0x20_0000, &[], None).is_err());
        assert!(
            build_capsule_at(
                0x20_0000,
                0x20_0000,
                &[CapsuleModuleInput {
                    module: b"m",
                    fixup_bytes: &[],
                    fixup_count: 0,
                    params: "a\0b",
                    optional: false,
                }],
                None,
            )
            .is_err()
        );
        let long = "a".repeat(MAX_MODULE_PARAMS_SIZE + 1);
        assert!(
            build_capsule_at(
                0x20_0000,
                0x20_0000,
                &[CapsuleModuleInput {
                    module: b"m",
                    fixup_bytes: &[],
                    fixup_count: 0,
                    params: &long,
                    optional: false,
                }],
                None,
            )
            .is_err()
        );
        assert!(
            build_capsule_at(
                0x20_0000,
                0x20_0000,
                &[CapsuleModuleInput {
                    module: b"m",
                    fixup_bytes: &[],
                    fixup_count: 0,
                    params: &"a".repeat(MAX_MODULE_PARAMS_SIZE),
                    optional: false,
                }],
                None,
            )
            .is_ok()
        );
    }

    #[test]
    fn open_capsule_rejects_corrupted_chain_sha256() {
        let capsule_offset = 0x1000usize;
        let capsule = build_capsule_at(
            capsule_offset,
            capsule_offset,
            &[CapsuleModuleInput {
                module: b"module-payload-bytes",
                fixup_bytes: &[1u8; 16],
                fixup_count: 1,
                params: "foo=bar",
                optional: false,
            }],
            None,
        )
        .unwrap();

        let mut image = vec![0u8; capsule_offset];
        image.extend_from_slice(&capsule.data);

        let view = open_capsule(&image, capsule_offset).unwrap();
        let mod_off = view.modules[0].module_offset;
        image[mod_off] ^= 0x01;

        let err = open_capsule(&image, capsule_offset).unwrap_err();
        assert!(err.to_string().contains("SHA-256"), "{err}");

        let scan = scan_capsules(&image);
        assert!(scan.capsules.is_empty());
        assert!(
            scan.corrupt_v3
                .as_ref()
                .is_some_and(|e| e.to_string().contains("SHA-256"))
        );
    }

    #[test]
    fn scan_capsules_detects_legacy_v2_capsule() {
        let mut image = vec![0u8; 0x200];
        let off = 0x80usize;
        image[off..off + 8].copy_from_slice(CAPSULE_MAGIC);
        write_u32(&mut image, off + 8, LEGACY_V2_CAPSULE_VERSION).unwrap();
        write_u32(&mut image, off + 12, LEGACY_V2_CAPSULE_HEADER_SIZE as u32).unwrap();
        write_u64(&mut image, off + 16, 0x100).unwrap();

        let scan = scan_capsules(&image);
        assert!(scan.capsules.is_empty());
        assert_eq!(
            scan.legacy_v2,
            Some(LegacyCapsuleHit {
                offset: off,
                size: 0x100,
                version: LEGACY_V2_CAPSULE_VERSION,
            })
        );
        let err = open_capsule(&image, off).unwrap_err();
        assert!(err.downcast_ref::<crate::error::Error>().is_some());
    }

    #[test]
    fn build_capsule_at_rejects_offset_overflow() {
        let err = build_capsule_at(
            usize::MAX - 32,
            0,
            &[CapsuleModuleInput {
                module: b"m",
                fixup_bytes: &[],
                fixup_count: 0,
                params: "",
                optional: false,
            }],
            None,
        )
        .unwrap_err();
        assert!(err.to_string().contains("overflow"), "{err}");
    }
}
