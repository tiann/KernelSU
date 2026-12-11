#![allow(clippy::similar_names)]

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, bail, ensure};

use crate::arch::{
    ARM64_DESCRIPTOR, ArchBackend, ArchBootstrapBindings, ArchDescriptor, ContainerOutput,
    InjectionTarget, PatchPlan, UnpackedContainer,
};
use crate::bytes::{align_up, get_slice, get_slice_mut, read_u32, write_u32, write_u64};
use crate::error::Error;
use crate::kernel::btf::KernelBtf;
use crate::kernel::contract::KernelSymbolSpec;
use crate::kernel::scan::{check_non_overlapping, is_branch, write_branch};
use crate::kernel::symbols::{GkiAbi, RequiredSymbols, SymbolMap};
use crate::payload::bootstrap::{
    BootstrapLayoutSpec, BootstrapObject, BootstrapRelocator, LinkedBootstrap, RelocationContext,
};
use crate::payload::capsule::Capsule;
use crate::payload::elf::{
    R_AARCH64_ABS32, R_AARCH64_ABS64, R_AARCH64_ADD_ABS_LO12_NC, R_AARCH64_ADR_PREL_PG_HI21,
    R_AARCH64_CALL26, R_AARCH64_JUMP26,
};
use crate::payload::restore_record::{PatchedImage, RestoreCave, RestoreSite, RestoreSiteKind};
use crate::types::ReportDetails;

use super::EXTRA_SYMBOLS;
use super::container::{
    ARM64_HEADER_MIN_LEN, ARM64_IMAGE_SIZE_OFFSET, Arm64Session, decode_arm64_container_state,
    is_arm64_image, parse_arm64_image_size, validate_arm64_trailing_bytes,
};
use super::isa::{BlBranch, encode_bl, is_arm64_kernel_address};
use super::layout::IdentityLayout;
use super::sites::{
    TEXT_PADDING_BYTE, analyze_patch_sites, find_init_tail_cave, find_text_tail_cave,
};

#[cfg(test)]
use super::sites::PatchSites;
#[cfg(test)]
use crate::payload::bootstrap::{CommonBootstrapParams, common_bootstrap_definitions};

pub struct Arm64Relocator;
pub static ARM64_RELOCATOR: Arm64Relocator = Arm64Relocator;

impl BootstrapRelocator for Arm64Relocator {
    fn relocation_width(&self, relocation_type: u32) -> Result<usize> {
        match relocation_type {
            R_AARCH64_ABS64 => Ok(8),
            R_AARCH64_ABS32
            | R_AARCH64_CALL26
            | R_AARCH64_JUMP26
            | R_AARCH64_ADR_PREL_PG_HI21
            | R_AARCH64_ADD_ABS_LO12_NC => Ok(4),
            _ => bail!("unsupported AArch64 bootstrap relocation {relocation_type}"),
        }
    }

    fn apply_relocation(&self, ctx: &mut RelocationContext<'_>) -> Result<()> {
        let value = i128::from(ctx.symbol_value) + i128::from(ctx.addend);
        let output_offset = ctx.output_offset;
        let place_address = ctx.place_address;
        let relocation_type = ctx.relocations[ctx.relocation_index].relocation_type;
        match relocation_type {
            R_AARCH64_ABS64 => {
                ensure!(
                    output_offset.is_multiple_of(8),
                    "unaligned ABS64 relocation"
                );
                write_u64(
                    ctx.output,
                    output_offset,
                    u64::try_from(value).context("ABS64 relocation overflow")?,
                )
            }
            R_AARCH64_ABS32 => {
                ensure!(
                    output_offset.is_multiple_of(4),
                    "unaligned ABS32 relocation"
                );
                write_u32(
                    ctx.output,
                    output_offset,
                    u32::try_from(value).context("ABS32 relocation overflow")?,
                )
            }
            R_AARCH64_CALL26 | R_AARCH64_JUMP26 => {
                let delta = value - i128::from(place_address);
                ensure!(delta % 4 == 0, "branch target is not instruction-aligned");
                let immediate = delta / 4;
                ensure!(
                    (-(1i128 << 25)..(1i128 << 25)).contains(&immediate),
                    "branch target is outside the AArch64 26-bit range"
                );
                let instruction = read_u32(ctx.output, output_offset)?;
                let opcode = if relocation_type == R_AARCH64_CALL26 {
                    0x9400_0000
                } else {
                    0x1400_0000
                };
                ensure!(
                    instruction & 0xfc00_0000 == opcode,
                    "branch relocation does not target the expected instruction"
                );
                let encoded = u32::try_from((immediate as i64 as u64) & 0x03ff_ffff)?;
                write_u32(ctx.output, output_offset, opcode | encoded)
            }
            R_AARCH64_ADR_PREL_PG_HI21 => {
                let target = u64::try_from(value).context("ADRP relocation overflow")?;
                let page_delta =
                    (i128::from(target & !0xfff) - i128::from(place_address & !0xfff)) / 4096;
                ensure!(
                    (-(1i128 << 20)..(1i128 << 20)).contains(&page_delta),
                    "ADRP target is outside the AArch64 21-bit page range"
                );
                let instruction = read_u32(ctx.output, output_offset)?;
                ensure!(
                    instruction & 0x9f00_0000 == 0x9000_0000,
                    "ADRP relocation does not target an ADRP instruction"
                );
                let immediate = (page_delta as i64 as u64) & 0x1f_ffff;
                let immlo = u32::try_from((immediate & 0x3) << 29)?;
                let immhi = u32::try_from(((immediate >> 2) & 0x7_ffff) << 5)?;
                write_u32(
                    ctx.output,
                    output_offset,
                    (instruction & !0x60ff_ffe0) | immlo | immhi,
                )
            }
            R_AARCH64_ADD_ABS_LO12_NC => {
                let target = u64::try_from(value).context("ADD relocation overflow")?;
                let instruction = read_u32(ctx.output, output_offset)?;
                ensure!(
                    instruction & 0x7fc0_0000 == 0x1100_0000,
                    "ADD relocation does not target an unshifted ADD-immediate instruction"
                );
                let immediate = u32::try_from((target & 0xfff) << 10)?;
                write_u32(
                    ctx.output,
                    output_offset,
                    (instruction & !0x003f_fc00) | immediate,
                )
            }
            _ => bail!("unsupported AArch64 bootstrap relocation {relocation_type}"),
        }
    }
}

pub struct Arm64Backend;
pub static ARM64_BACKEND: Arm64Backend = Arm64Backend;

pub(crate) struct Arm64Target {
    pub(crate) image_size: usize,
    pub(crate) used_init_cave: AtomicBool,
}

impl ArchBackend for Arm64Backend {
    fn descriptor(&self) -> &'static ArchDescriptor {
        &ARM64_DESCRIPTOR
    }

    fn probe_raw_kernel(&self, data: &[u8]) -> bool {
        is_arm64_image(data)
    }

    fn relocator(&self) -> &'static dyn BootstrapRelocator {
        &ARM64_RELOCATOR
    }

    fn extra_symbols(&self) -> &'static [KernelSymbolSpec] {
        EXTRA_SYMBOLS
    }

    /// Linux 6.18 has a second, unrelated static `load_module` symbol besides
    /// the real module loader. Only the loader calls `strndup_user`, which is
    /// also the call this injector patches, so keep that variant and drop the
    /// rest. The disambiguation itself lives in `kernel_compat` and is shared
    /// with x86-64, parameterised over the branch encoding.
    fn refine_symbols(&self, content: &[u8], symbols: SymbolMap) -> Result<SymbolMap> {
        if symbols.variants("load_module").len() <= 1 {
            return Ok(symbols);
        }
        let layout = IdentityLayout::new(content.len());
        crate::kernel::scan::refine_load_module_variants::<BlBranch>(&layout, content, symbols)
    }

    fn kernel_address_validator(&self) -> fn(u64) -> bool {
        is_arm64_kernel_address
    }

    fn unpack(&self, raw_kernel: &[u8]) -> Result<UnpackedContainer> {
        let image_size = parse_arm64_image_size(raw_kernel)?;
        validate_arm64_trailing_bytes(raw_kernel, image_size)?;
        Ok(UnpackedContainer {
            content: raw_kernel.to_vec(),
            session: Box::new(Arm64Session { image_size }),
        })
    }

    fn verify_patched_site(&self, content: &[u8], site: &RestoreSite) -> Result<()> {
        let range = site.range()?;
        match site.kind {
            RestoreSiteKind::DirectCall => {
                if !is_branch::<BlBranch>(content, range.start) {
                    return Err(Error::NotPatched.into());
                }
            }
            RestoreSiteKind::Immediate | RestoreSiteKind::Custom => {
                if site.is_intact(content)? {
                    return Err(Error::NotPatched.into());
                }
            }
        }
        Ok(())
    }

    fn undo_capsule_from_content(&self, image: &[u8], patched: &PatchedImage) -> Result<Vec<u8>> {
        let record = &patched.record;
        let original_len = usize::try_from(record.original_content_len)?;
        ensure!(
            original_len >= ARM64_HEADER_MIN_LEN,
            "restore record original_content_len (0x{original_len:x}) is smaller than the ARM64 header"
        );
        let image_size = decode_arm64_container_state(&record.container_state)?;
        let image_size_usize = usize::try_from(image_size)
            .context("restore record ARM64 image_size does not fit this host")?;
        ensure!(
            image_size != 0,
            "restore record ARM64 image_size is 0; unsupported input"
        );
        ensure!(
            patched.capsule_offset >= original_len,
            "the capsule starts inside the original image"
        );
        ensure!(
            original_len <= image.len(),
            "the recorded image is 0x{original_len:x} bytes, the input only has 0x{:x}",
            image.len()
        );

        let mut content = image[..original_len].to_vec();
        for site in &record.sites {
            self.verify_patched_site(&content, site)?;
        }
        record.apply(&mut content)?;
        write_u64(&mut content, ARM64_IMAGE_SIZE_OFFSET, image_size)?;
        validate_arm64_trailing_bytes(&content, image_size_usize)?;
        record.verify(&content)?;
        Ok(content)
    }
}

impl InjectionTarget for Arm64Target {
    fn validate_symbols(&self, required: &RequiredSymbols) -> Result<()> {
        required.validate_image_bounds(self.image_size)
    }

    fn analyze_and_plan(
        &self,
        content: &[u8],
        symbols: &SymbolMap,
        required: &RequiredSymbols,
        bootstrap_spec: BootstrapLayoutSpec,
        _kernel_btf: Option<&KernelBtf>,
    ) -> Result<PatchPlan> {
        let image_base = required.image_base();
        let sites = analyze_patch_sites(content, symbols, required)?;
        let (code_offset, code_cave_size, used_init) = match find_init_tail_cave(
            content,
            self.image_size,
            symbols,
            image_base,
            &sites,
            bootstrap_spec.total_size,
            TEXT_PADDING_BYTE,
        ) {
            Ok((offset, size)) => {
                log::info!("using ARM64 init tail cave at offset 0x{offset:x} (0x{size:x} bytes)");
                (offset, size, true)
            }
            Err(err) => {
                log::info!(
                    "ARM64 init tail cave unavailable ({err:#}); falling back to .text tail cave"
                );
                let (offset, size) = find_text_tail_cave(
                    content,
                    self.image_size,
                    symbols,
                    image_base,
                    required.get("_stext"),
                    required.get("_etext"),
                    bootstrap_spec.total_size,
                    TEXT_PADDING_BYTE,
                )?;
                (offset, size, false)
            }
        };
        self.used_init_cave.store(used_init, Ordering::Relaxed);
        let code_address = image_base
            .checked_add(code_offset as u64)
            .context("bootstrap address overflow")?;
        let capsule_offset = align_up(self.image_size.max(content.len()), 16);
        let original_content = content.to_vec();
        ensure!(
            code_offset
                .checked_add(code_cave_size)
                .is_some_and(|end| end <= original_content.len())
                && code_offset
                    .checked_add(bootstrap_spec.total_size)
                    .is_some_and(|end| end <= original_content.len()),
            "ARM64 bootstrap cave exceeds original file length"
        );

        // Only two instructions are patched *offline* (kernel_init ->
        // async_synchronize_full and arm64_memblock_init -> memblock_reserve).
        // load_module()'s strndup_user call is redirected at runtime by the
        // bootstrap and restored immediately after the capsule loop, so it must
        // not be recorded as a static restore site.
        let mut patched_sites = Vec::with_capacity(2);
        for site in [sites.async_call, sites.memblock_reserve_call] {
            patched_sites.push(RestoreSite::new(
                RestoreSiteKind::DirectCall,
                site.offset,
                get_slice(&original_content, site.offset, site.len)?,
            )?);
        }
        let orig_async_insn = read_u32(&original_content, sites.async_call.offset)?;
        let strndup_original_insn = get_slice(
            &original_content,
            sites.strndup_call.offset,
            sites.strndup_call.len,
        )?
        .to_vec();

        Ok(PatchPlan {
            capsule_offset,
            original_content,
            sites: patched_sites,
            caves: vec![RestoreCave::single_byte(
                code_offset,
                code_cave_size,
                TEXT_PADDING_BYTE,
            )?],
            code_offset,
            code_cave_size,
            code_address,
            async_synchronize_full_address: sites.async_call.target,
            strndup_user_address: sites.strndup_call.target,
            memblock_reserve_address: sites.memblock_reserve_call.target,
            strndup_site_address: sites.strndup_call.address,
            strndup_original_insn,
            extra_definitions: vec![
                (
                    "ksu_ext_memstart_addr",
                    required.get("memstart_addr").address,
                ),
                (
                    "ksu_ext_kimage_voffset",
                    required.get("kimage_voffset").address,
                ),
                ("ksu_page_offset", sites.page_offset),
                // Runtime self-restoring strndup hook inputs: the call site VA
                // and the runtime text patcher (call & instruction constants
                // are supplied by strndup_patch_definitions()).
                (
                    "ksu_ext_load_module_strndup_site",
                    sites.strndup_call.address,
                ),
                (
                    "ksu_ext_text_patch_fn",
                    required.get("aarch64_insn_patch_text_nosync").address,
                ),
                ("ksu_ext_kernel_init_site", sites.async_call.address),
                ("ksu_kernel_init_orig_insn", u64::from(orig_async_insn)),
            ],
        })
    }

    fn reserve_extension(&self, _required: &RequiredSymbols, capsule_end: usize) -> Result<usize> {
        capsule_end
            .checked_sub(self.image_size)
            .context("capsule did not extend the Image")
    }

    fn strndup_patch_definitions(
        &self,
        original: &[u8],
        site_address: u64,
        adapter_address: u64,
    ) -> Result<Vec<(&'static str, u64)>> {
        ensure!(
            original.len() == 4,
            "arm64 strndup site must be a 4-byte BL instruction"
        );
        let original_insn = u32::from_le_bytes(original.try_into().expect("4 bytes"));
        let patched_insn = encode_bl(site_address, adapter_address)?;
        Ok(vec![
            ("ksu_strndup_orig_insn", u64::from(original_insn)),
            ("ksu_strndup_patched_insn", u64::from(patched_insn)),
        ])
    }

    fn arch_bootstrap_definitions(
        &self,
        plan: &PatchPlan,
        bootstrap: &BootstrapObject<'_>,
        bootstrap_base: u64,
    ) -> Result<ArchBootstrapBindings> {
        let mut definitions: BTreeMap<&'static str, u64> =
            plan.extra_definitions.iter().copied().collect();
        let adapter = bootstrap.named_symbol_value_for(
            "ksu_strndup_user_adapter",
            bootstrap_base,
            &BTreeMap::new(),
        )?;
        for (key, value) in self.strndup_patch_definitions(
            &plan.strndup_original_insn,
            plan.strndup_site_address,
            adapter,
        )? {
            definitions.insert(key, value);
        }
        Ok(ArchBootstrapBindings {
            definitions,
            strndup_adapter_address: adapter,
        })
    }

    fn apply_and_repack(
        &self,
        mut image: Vec<u8>,
        plan: &PatchPlan,
        bootstrap: &LinkedBootstrap,
        capsule: &Capsule,
        abi: &GkiAbi,
        _reserve_extension: usize,
    ) -> Result<ContainerOutput> {
        let mut ranges = vec![(
            plan.code_offset,
            plan.code_offset + plan.code_cave_size,
            "code cave",
        )];
        for site in &plan.sites {
            let range = site.range()?;
            ranges.push((range.start, range.end, "patch site"));
        }
        check_non_overlapping(&ranges)?;

        get_slice_mut(&mut image, plan.code_offset, bootstrap.data.len())?
            .copy_from_slice(&bootstrap.data);
        // Only the async and memblock sites are patched offline; the strndup
        // site is patched and restored at runtime by the bootstrap.
        let site_targets = [bootstrap.entry_address, bootstrap.reserve_wrapper_address];
        ensure!(
            plan.sites.len() == site_targets.len(),
            "internal error: expected {} ARM64 patch sites, got {}",
            site_targets.len(),
            plan.sites.len()
        );
        let image_base = plan.code_address - plan.code_offset as u64;
        for (site, target_address) in plan.sites.iter().zip(site_targets) {
            let offset = usize::try_from(site.offset)?;
            write_branch::<BlBranch>(&mut image, offset, image_base + site.offset, target_address)?;
        }

        ensure!(
            capsule.file_offset == plan.capsule_offset,
            "internal error: capsule offset mismatch (0x{:x} vs 0x{:x})",
            capsule.file_offset,
            plan.capsule_offset
        );
        ensure!(
            image.len() <= plan.capsule_offset,
            "internal error: original image (0x{:x}) exceeds capsule offset (0x{:x})",
            image.len(),
            plan.capsule_offset
        );
        image.resize(plan.capsule_offset, 0);
        image.extend_from_slice(&capsule.data);
        ensure!(
            image.len() == capsule.image_size,
            "internal error: capsule length does not match new image_size"
        );
        write_u64(
            &mut image,
            ARM64_IMAGE_SIZE_OFFSET,
            capsule.image_size as u64,
        )?;

        let cave_kind = if self.used_init_cave.load(Ordering::Relaxed) {
            "init"
        } else {
            "text"
        };
        let memblock_reserve_call = plan.sites[1].offset;
        let page_offset = plan
            .extra_definitions
            .iter()
            .find(|(key, _)| *key == "ksu_page_offset")
            .map_or(0, |(_, value)| *value);
        let details: ReportDetails = vec![
            (
                "Load ABI",
                format!(
                    "load_info={}{} storage={} hdr={} len={}",
                    abi.load_info_structure_size
                        .map_or_else(|| "unknown".to_owned(), |size| size.to_string()),
                    if abi.load_info_structure_size.is_some() {
                        " (BTF)"
                    } else {
                        " (built-in)"
                    },
                    abi.load_info_storage_size,
                    abi.load_info_hdr_offset,
                    abi.load_info_len_offset,
                ),
            ),
            (
                "Bootstrap cave",
                format!(
                    "{cave_kind} (offset 0x{:x}, {} B / 0x{:x} B)",
                    plan.code_offset,
                    bootstrap.data.len(),
                    plan.code_cave_size
                ),
            ),
            (
                "Memblock patch",
                format!("offset 0x{memblock_reserve_call:x}"),
            ),
            ("PAGE_OFFSET", format!("0x{page_offset:x}")),
            ("Patched Image size", format!("0x{:x}", capsule.image_size)),
        ];
        Ok((image, details))
    }
}

/// Everything the arm64 link definitions are derived from.
#[cfg(test)]
pub struct BootstrapDefinitions<'a> {
    pub required: &'a RequiredSymbols,
    pub sites: &'a PatchSites,
    pub abi: &'a GkiAbi,
    pub capsule_file_offset: usize,
    pub capsule_data_len: usize,
    pub module_count: usize,
    pub capsule_args_offset: usize,
    pub capsule_args_size: usize,
    pub reserve_extension: usize,
    pub printk_address: u64,
}

/// The definitions the embedded arm64 bootstrap object is linked against.
#[cfg(test)]
pub fn bootstrap_definitions(context: &BootstrapDefinitions<'_>) -> BTreeMap<&'static str, u64> {
    let mut definitions = common_bootstrap_definitions(&CommonBootstrapParams {
        required: context.required,
        abi: context.abi,
        async_synchronize_full_address: context.sites.async_call.target,
        strndup_user_address: context.sites.strndup_call.target,
        memblock_reserve_address: context.sites.memblock_reserve_call.target,
        printk_address: context.printk_address,
        capsule_file_offset: context.capsule_file_offset,
        capsule_size: context.capsule_data_len,
        module_count: context.module_count,
        capsule_args_offset: context.capsule_args_offset,
        capsule_args_size: context.capsule_args_size,
        reserve_extension: context.reserve_extension,
    });
    definitions.insert(
        "ksu_ext_memstart_addr",
        context.required.get("memstart_addr").address,
    );
    definitions.insert(
        "ksu_ext_kimage_voffset",
        context.required.get("kimage_voffset").address,
    );
    definitions.insert("ksu_page_offset", context.sites.page_offset);
    // Runtime self-restoring strndup hook: site VA, text patcher and the two
    // BL instruction constants. The test only needs values that relocate cleanly.
    let base = context.required.image_base();
    definitions.insert(
        "ksu_ext_load_module_strndup_site",
        context.sites.strndup_call.address,
    );
    definitions.insert("ksu_ext_text_patch_fn", base + 0x10_000);
    definitions.insert("ksu_strndup_orig_insn", u64::from(0x9400_0000u32));
    definitions.insert(
        "ksu_strndup_patched_insn",
        u64::from(encode_bl(context.sites.strndup_call.address, base + 0x20_000).unwrap()),
    );
    definitions.insert("ksu_ext_kernel_init_site", context.sites.async_call.address);
    definitions.insert(
        "ksu_kernel_init_orig_insn",
        u64::from(
            encode_bl(
                context.sites.async_call.address,
                context.sites.async_call.target,
            )
            .unwrap_or(0x9400_0000),
        ),
    );
    definitions
}

// Focused format and analysis tests.
