#![allow(clippy::too_many_arguments)]

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, bail, ensure};

use crate::arch::{
    ArchBackend, ArchBootstrapBindings, ArchDescriptor, ContainerOutput, InjectionTarget,
    PatchPlan, UnpackedContainer, X86_64_DESCRIPTOR,
};
use crate::bytes::{get_slice, get_slice_mut, write_u32, write_u64};
use crate::error::Error;
use crate::kernel::btf::KernelBtf;
use crate::kernel::contract::KernelSymbolSpec;
use crate::kernel::layout::{BranchCodec, ImageLayout};
use crate::kernel::scan::{check_non_overlapping, is_branch, write_branch};
use crate::kernel::symbols::{GkiAbi, ImageSpanPolicy, RequiredSymbols, SymbolMap};
use crate::payload::bootstrap::{
    BootstrapLayoutSpec, BootstrapObject, BootstrapRelocator, LinkedBootstrap, RelocationContext,
};
use crate::payload::capsule::Capsule;
use crate::payload::elf::{
    R_X86_64_32, R_X86_64_32S, R_X86_64_64, R_X86_64_PC32, R_X86_64_PC64, R_X86_64_PLT32,
};
use crate::payload::restore_record::{PatchedImage, RestoreCave, RestoreSite, RestoreSiteKind};

use super::EXTRA_SYMBOLS;
use super::boot_patched::BootPatchedRanges;
use super::container::{
    BzImageBuildRequest, BzImageHeader, PayloadFormat, TEXT_PADDING_BYTE, X86_64Session,
    build_bz_image_with_request, compress_payload, decompress_payload, detect_payload_format,
    is_x86_bz_image, relocation_table_range,
};
use super::isa::{CallRel32, is_x86_64_kernel_address};
use super::layout::KernelImageLayout;
use super::sites::{
    analyze_patch_sites, capsule_offset, find_x86_etext_zero_tail_cave, find_x86_init_tail_cave,
    find_x86_padding_cave, reservation_extension,
};

#[cfg(test)]
use crate::payload::bootstrap::{CommonBootstrapParams, common_bootstrap_definitions};

/// The x86-64 specific invariants on top of
/// [`RequiredSymbols::validate_image_bounds`]: the reservation has to stay
/// inside `[_text, _end]` and `.text` has to be a real range.
pub fn validate_symbols(required: &RequiredSymbols, layout: &KernelImageLayout) -> Result<()> {
    required.validate_image_bounds_with(
        usize::try_from(layout.kernel_total_size)
            .context("kernel image size does not fit this host")?,
        ImageSpanPolicy::AllowTrailingMetadata,
    )?;
    let reserve_end = required.get("__end_of_kernel_reserve");
    ensure!(
        reserve_end.address >= required.image_base() && reserve_end.address <= required.image_end(),
        "__end_of_kernel_reserve is outside the kernel image"
    );
    ensure!(
        required.get("_etext").address > required.get("_stext").address,
        "_etext is not above _stext"
    );
    Ok(())
}

// --- bzImage (x86 boot protocol) constants ---------------------------------
pub struct X86_64Relocator;
pub static X86_64_RELOCATOR: X86_64Relocator = X86_64Relocator;

impl BootstrapRelocator for X86_64Relocator {
    fn relocation_width(&self, relocation_type: u32) -> Result<usize> {
        match relocation_type {
            R_X86_64_64 | R_X86_64_PC64 => Ok(8),
            R_X86_64_PC32 | R_X86_64_PLT32 | R_X86_64_32 | R_X86_64_32S => Ok(4),
            _ => bail!("unsupported x86-64 bootstrap relocation {relocation_type}"),
        }
    }

    fn apply_relocation(&self, ctx: &mut RelocationContext<'_>) -> Result<()> {
        let value = i128::from(ctx.symbol_value) + i128::from(ctx.addend);
        let output_offset = ctx.output_offset;
        let place_address = ctx.place_address;
        let relocation_type = ctx.relocations[ctx.relocation_index].relocation_type;
        match relocation_type {
            R_X86_64_64 => {
                ensure!(
                    output_offset.is_multiple_of(8),
                    "unaligned R_X86_64_64 relocation"
                );
                write_u64(
                    ctx.output,
                    output_offset,
                    u64::try_from(value).context("R_X86_64_64 relocation overflow")?,
                )
            }
            R_X86_64_PC32 | R_X86_64_PLT32 => {
                let delta = value - i128::from(place_address);
                let encoded = i32::try_from(delta).context("R_X86_64_PC32 relocation overflow")?;
                write_u32(ctx.output, output_offset, encoded as u32)
            }
            R_X86_64_32 => {
                // `R_X86_64_32` zero extends, so the full unsigned range is valid;
                // `R_X86_64_32S` sign extends and only allows the signed half.
                // Constants like 0x8000_0000 are reachable through `movl`.
                let encoded = u32::try_from(value).context("R_X86_64_32 relocation overflow")?;
                write_u32(ctx.output, output_offset, encoded)
            }
            R_X86_64_32S => {
                let encoded = i32::try_from(value).context("R_X86_64_32S relocation overflow")?;
                write_u32(ctx.output, output_offset, encoded as u32)
            }
            R_X86_64_PC64 => {
                let delta = value - i128::from(place_address);
                write_u64(
                    ctx.output,
                    output_offset,
                    u64::try_from(delta).context("R_X86_64_PC64 relocation overflow")?,
                )
            }
            _ => bail!("unsupported x86-64 bootstrap relocation {relocation_type}"),
        }
    }
}

pub struct X86_64Backend;
pub static X86_64_BACKEND: X86_64Backend = X86_64Backend;

pub(crate) struct X86_64Target {
    pub(crate) original: Vec<u8>,
    pub(crate) header: BzImageHeader,
    pub(crate) format: PayloadFormat,
    pub(crate) layout: KernelImageLayout,
    pub(crate) unpacked_content_len: usize,
    pub(crate) content_len: usize,
    pub(crate) old_tail_padding: usize,
    pub(crate) used_init_cave: AtomicBool,
}

impl ArchBackend for X86_64Backend {
    fn descriptor(&self) -> &'static ArchDescriptor {
        &X86_64_DESCRIPTOR
    }

    fn probe_raw_kernel(&self, data: &[u8]) -> bool {
        is_x86_bz_image(data)
    }

    fn relocator(&self) -> &'static dyn BootstrapRelocator {
        &X86_64_RELOCATOR
    }

    fn extra_symbols(&self) -> &'static [KernelSymbolSpec] {
        EXTRA_SYMBOLS
    }

    /// Linux 6.18 keeps a second, unrelated static `load_module` symbol next to
    /// the real module loader. The loader is the one whose body contains the
    /// `call strndup_user` this injector patches, so drop every other variant.
    /// The disambiguation lives in `kernel_compat` and is shared with arm64.
    fn refine_symbols(&self, content: &[u8], symbols: SymbolMap) -> Result<SymbolMap> {
        if symbols.variants("load_module").len() <= 1 {
            return Ok(symbols);
        }
        let Ok(layout) = KernelImageLayout::parse(content) else {
            return Ok(symbols);
        };
        crate::kernel::scan::refine_load_module_variants::<CallRel32>(&layout, content, symbols)
    }

    fn image_span_policy(&self) -> ImageSpanPolicy {
        ImageSpanPolicy::AllowTrailingMetadata
    }

    fn kernel_address_validator(&self) -> fn(u64) -> bool {
        is_x86_64_kernel_address
    }

    fn unpack(&self, raw_kernel: &[u8]) -> Result<UnpackedContainer> {
        let header = BzImageHeader::parse(raw_kernel)?;
        let payload = get_slice(raw_kernel, header.payload_start(), header.payload_length)?;
        let format = detect_payload_format(payload)?;
        let content =
            decompress_payload(format, payload).context("cannot decompress the kernel payload")?;
        let unpacked_content_len = content.len();
        Ok(UnpackedContainer {
            content,
            session: Box::new(X86_64Session {
                original: raw_kernel.to_vec(),
                header,
                format,
                unpacked_content_len,
            }),
        })
    }

    fn verify_patched_site(&self, content: &[u8], site: &RestoreSite) -> Result<()> {
        let range = site.range()?;
        match site.kind {
            RestoreSiteKind::DirectCall => {
                if !is_branch::<CallRel32>(content, range.start) {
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

    fn undo_capsule_from_content(&self, content: &[u8], patched: &PatchedImage) -> Result<Vec<u8>> {
        let record = &patched.record;
        for site in &record.sites {
            self.verify_patched_site(content, site)?;
        }

        let mut restored = content.to_vec();
        record.apply(&mut restored)?;

        // Removing the capsule has to leave exactly the recorded payload behind:
        // the kernel relocation table stays at the very end of the image, so the
        // tail behind the capsule is its original self.
        let capsule_end = patched
            .capsule_offset
            .checked_add(patched.capsule_size)
            .context("capsule end overflow")?;
        let original_len = usize::try_from(record.original_content_len)?;
        let table_length = restored
            .len()
            .checked_sub(capsule_end)
            .context("capsule ends past the decompressed image")?;
        let relocation_start = original_len
            .checked_sub(table_length)
            .context("the recorded image is shorter than its relocation table")?;
        ensure!(
            relocation_start <= patched.capsule_offset,
            "the capsule overlaps the kernel relocation table"
        );
        let mut image = Vec::with_capacity(original_len);
        image.extend_from_slice(&restored[..relocation_start]);
        image.extend_from_slice(&restored[capsule_end..]);
        ensure!(
            image.len() == original_len,
            "restored image is 0x{:x} bytes, the record says 0x{original_len:x}",
            image.len()
        );
        let (recovered_relocation_start, _) = relocation_table_range(&image)?;
        ensure!(
            recovered_relocation_start == relocation_start,
            "the restored image does not end with the kernel relocation table"
        );
        record.verify(&image)?;
        Ok(image)
    }
}

impl InjectionTarget for X86_64Target {
    fn validate_symbols(&self, required: &RequiredSymbols) -> Result<()> {
        validate_symbols(required, &self.layout)
    }

    fn analyze_and_plan(
        &self,
        content: &[u8],
        symbols: &SymbolMap,
        required: &RequiredSymbols,
        bootstrap_spec: BootstrapLayoutSpec,
        kernel_btf: Option<&KernelBtf>,
    ) -> Result<PatchPlan> {
        let image_base = required.image_base();
        let (relocation_start, _) = relocation_table_range(content)?;
        let capsule_offset = capsule_offset(&self.layout, required, relocation_start)?;
        let sites = analyze_patch_sites(&self.layout, content, symbols, required)?;

        let text_start =
            self.layout
                .offset_of(required.get("_stext").address, image_base, 0, "_stext")?;
        let text_end =
            self.layout
                .offset_of(required.get("_etext").address, image_base, 0, "_etext")?;
        ensure!(
            text_start < text_end && text_end <= content.len(),
            "cannot establish a permanent text range"
        );
        let boot_patched =
            BootPatchedRanges::collect(&self.layout, content, symbols, image_base, kernel_btf);

        // Cave priority:
        // 1) .init.text tail padding (0x00 on 5.10-6.12, 0xcc on 6.18) -> freed by free_initmem(),
        //    leaving 0 bytes of permanent .text occupied after boot;
        // 2) .text internal int3 padding cave;
        // 3) [_etext, PFN_ALIGN(_etext)) zero-filled tail of the last text page.
        let call_sites = [
            sites.bootstrap_call.address,
            sites.memblock_reserve_call.address,
            sites.strndup_call.address,
        ];
        let (code_offset, code_cave_size, code_padding, used_init) = if let Some((
            offset,
            size,
            fill,
        )) = find_x86_init_tail_cave(
            &self.layout,
            content,
            symbols,
            &boot_patched,
            image_base,
            bootstrap_spec.total_size,
            &call_sites,
        ) {
            log::info!(
                "using x86-64 init tail cave at offset 0x{offset:x} (0x{size:x} bytes, fill 0x{fill:02x})"
            );
            (offset, size, fill, true)
        } else if let Some((offset, size)) = find_x86_padding_cave(
            &self.layout,
            content,
            symbols,
            &boot_patched,
            image_base,
            text_start,
            text_end,
            bootstrap_spec.total_size,
            false,
            None,
        ) {
            log::info!(
                "x86-64 init tail cave unavailable; falling back to .text padding cave at offset 0x{offset:x} (0x{size:x} bytes)"
            );
            (offset, size, TEXT_PADDING_BYTE, false)
        } else if let Some((offset, size)) = find_x86_etext_zero_tail_cave(
            &self.layout,
            content,
            symbols,
            image_base,
            bootstrap_spec.total_size,
        ) {
            log::info!(
                "x86-64 init/.text padding caves unavailable; falling back to _etext zero tail cave at offset 0x{offset:x} (0x{size:x} bytes)"
            );
            (offset, size, 0x00, false)
        } else {
            bail!("cannot find an executable cave for the x86-64 bootstrap");
        };
        self.used_init_cave.store(used_init, Ordering::Relaxed);
        let code_address = self
            .layout
            .address_of(code_offset, image_base)
            .context("bootstrap cave is not backed by the decompressed image")?;
        let caves = vec![RestoreCave::single_byte(
            code_offset,
            code_cave_size,
            code_padding,
        )?];

        // Only two instructions are patched offline (kernel_init ->
        // async_synchronize_full and the kernel-image memblock_reserve call).
        // load_module()'s strndup_user call is redirected at runtime and
        // restored after the capsule loop, so it is not a static restore site.
        let mut original_sites = Vec::with_capacity(2);
        for (offset, length) in [
            (sites.bootstrap_call.offset, sites.bootstrap_call.len),
            (
                sites.memblock_reserve_call.offset,
                sites.memblock_reserve_call.len,
            ),
        ] {
            original_sites.push(RestoreSite::new(
                RestoreSiteKind::DirectCall,
                offset,
                get_slice(content, offset, length)?,
            )?);
        }
        let bootstrap_original_word = pack_call_rel32_word(
            get_slice(
                content,
                sites.bootstrap_call.offset,
                sites.bootstrap_call.len,
            )?,
            "kernel_init",
        )?;
        let strndup_original_insn =
            get_slice(content, sites.strndup_call.offset, sites.strndup_call.len)?.to_vec();

        Ok(PatchPlan {
            capsule_offset,
            original_content: content.to_vec(),
            sites: original_sites,
            caves,
            code_offset,
            code_cave_size,
            code_address,
            async_synchronize_full_address: sites.bootstrap_call.target,
            strndup_user_address: sites.strndup_call.target,
            memblock_reserve_address: sites.memblock_reserve_call.target,
            strndup_site_address: sites.strndup_call.address,
            strndup_original_insn,
            extra_definitions: vec![
                ("ksu_image_base", image_base),
                (
                    "ksu_page_offset_base",
                    required.get("page_offset_base").address,
                ),
                ("ksu_phys_base", required.get("phys_base").address),
                // Runtime self-restoring hook inputs (strndup_user + kernel_init).
                (
                    "ksu_ext_load_module_strndup_site",
                    sites.strndup_call.address,
                ),
                (
                    "ksu_ext_text_patch_fn",
                    required.get("text_poke_early").address,
                ),
                ("ksu_ext_kernel_init_site", sites.bootstrap_call.address),
                ("ksu_kernel_init_orig_insn_word", bootstrap_original_word),
            ],
        })
    }

    fn reserve_extension(&self, required: &RequiredSymbols, capsule_end: usize) -> Result<usize> {
        reservation_extension(required, capsule_end)
    }

    fn strndup_patch_definitions(
        &self,
        original: &[u8],
        site_address: u64,
        adapter_address: u64,
    ) -> Result<Vec<(&'static str, u64)>> {
        let orig_word = pack_call_rel32_word(original, "strndup")?;
        let patched = <CallRel32 as BranchCodec>::encode(site_address, adapter_address)?;
        let patched_word = pack_call_rel32_word(&patched, "patched strndup")?;
        Ok(vec![
            ("ksu_strndup_orig_insn_word", orig_word),
            ("ksu_strndup_patched_insn_word", patched_word),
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
        mut patched: Vec<u8>,
        plan: &PatchPlan,
        bootstrap: &LinkedBootstrap,
        capsule: &Capsule,
        _abi: &GkiAbi,
        reserve_extension: usize,
    ) -> Result<ContainerOutput> {
        let (relocation_start, _) = relocation_table_range(&patched)?;
        let image_base = plan
            .extra_definitions
            .iter()
            .find(|(key, _)| *key == "ksu_image_base")
            .map(|(_, value)| *value)
            .context("missing x86-64 image base")?;

        let mut ranges = vec![(
            plan.code_offset,
            plan.code_offset + bootstrap.data.len(),
            "bootstrap cave",
        )];
        for site in &plan.sites {
            let range = site.range()?;
            ranges.push((range.start, range.end, "patch site"));
        }
        check_non_overlapping(&ranges)?;

        get_slice_mut(&mut patched, plan.code_offset, bootstrap.data.len())?
            .copy_from_slice(&bootstrap.data);

        // Only the async and memblock sites are patched offline here.
        let call_targets = [bootstrap.entry_address, bootstrap.reserve_wrapper_address];
        ensure!(
            plan.sites.len() == call_targets.len(),
            "unexpected number of x86-64 patch sites ({})",
            plan.sites.len()
        );
        for (site, &target_address) in plan.sites.iter().zip(&call_targets) {
            let offset = usize::try_from(site.offset)?;
            match site.kind {
                RestoreSiteKind::DirectCall => {
                    let site_address = self
                        .layout
                        .address_of(offset, image_base)
                        .context("patch site is not backed by the decompressed image")?;
                    write_branch::<CallRel32>(&mut patched, offset, site_address, target_address)?;
                }
                RestoreSiteKind::Immediate | RestoreSiteKind::Custom => {
                    bail!("unexpected non-DirectCall restore site on x86-64");
                }
            }
        }

        ensure!(
            capsule.file_offset >= relocation_start,
            "capsule offset 0x{:x} precedes kernel relocation table 0x{relocation_start:x}",
            capsule.file_offset
        );
        // Insert the capsule before the kernel relocation table.
        let mut extended = Vec::with_capacity(patched.len() + capsule.data.len());
        extended.extend_from_slice(&patched[..relocation_start]);
        extended.resize(capsule.file_offset, 0);
        extended.extend_from_slice(&capsule.data);
        extended.extend_from_slice(&patched[relocation_start..]);

        let new_payload = compress_payload(self.format, &extended)?;
        let (rebuilt, repack_mode) = build_bz_image_with_request(&BzImageBuildRequest {
            original: &self.original,
            header: &self.header,
            format: self.format,
            old_content_length: self.unpacked_content_len,
            new_content: &extended,
            new_payload: &new_payload,
            old_tail_padding: self.old_tail_padding,
            restore_target: None,
        })?;
        let new_header = BzImageHeader::parse(&rebuilt)?;

        let details = vec![
            (
                "Capsule",
                format!(
                    "offset 0x{:x}, {} bytes, reservation extension 0x{reserve_extension:x}",
                    capsule.file_offset,
                    capsule.data.len()
                ),
            ),
            (
                "Bootstrap cave",
                format!(
                    "{} (offset 0x{:x}, {} B / 0x{:x} B)",
                    if self.used_init_cave.load(Ordering::Relaxed) {
                        "init"
                    } else {
                        "text"
                    },
                    plan.code_offset,
                    bootstrap.data.len(),
                    plan.code_cave_size,
                ),
            ),
            (
                "Payload",
                format!(
                    "0x{:x} -> 0x{:x} bytes ({:?}, {repack_mode})",
                    self.header.payload_length, new_header.payload_length, self.format
                ),
            ),
            (
                "Image",
                format!(
                    "0x{:x} -> 0x{:x} bytes (syssize 0x{:x} -> 0x{:x}, init_size 0x{:x} -> 0x{:x})",
                    self.content_len,
                    extended.len(),
                    self.header.syssize,
                    new_header.syssize,
                    self.header.init_size,
                    new_header.init_size,
                ),
            ),
        ];
        Ok((rebuilt, details))
    }
}

/// Everything the x86-64 link definitions are derived from.
#[cfg(test)]
pub struct BootstrapDefinitions<'a> {
    pub required: &'a RequiredSymbols,
    pub capsule_offset: usize,
    pub capsule_size: usize,
    pub module_count: usize,
    pub capsule_args_offset: usize,
    pub capsule_args_size: usize,
    pub reserve_extension: usize,
    pub abi: &'a GkiAbi,
    pub printk_address: u64,
}

/// The definitions the embedded x86-64 bootstrap object is linked against.
#[cfg(test)]
pub fn bootstrap_definitions(context: &BootstrapDefinitions<'_>) -> BTreeMap<&'static str, u64> {
    let mut definitions = common_bootstrap_definitions(&CommonBootstrapParams {
        required: context.required,
        abi: context.abi,
        async_synchronize_full_address: context.required.get("async_synchronize_full").address,
        strndup_user_address: context.required.get("strndup_user").address,
        memblock_reserve_address: context.required.get("memblock_reserve").address,
        printk_address: context.printk_address,
        capsule_file_offset: context.capsule_offset,
        capsule_size: context.capsule_size,
        module_count: context.module_count,
        capsule_args_offset: context.capsule_args_offset,
        capsule_args_size: context.capsule_args_size,
        reserve_extension: context.reserve_extension,
    });
    definitions.insert(
        "ksu_page_offset_base",
        context.required.get("page_offset_base").address,
    );
    definitions.insert("ksu_phys_base", context.required.get("phys_base").address);
    // Runtime self-restoring strndup hook inputs. The .quad buffers pack
    // [0xe8, rel32] into the low 5 bytes; the link test only needs values that
    // relocate cleanly.
    let base = context.required.image_base();
    let site = base + 0x8000;
    definitions.insert("ksu_ext_load_module_strndup_site", site);
    definitions.insert("ksu_ext_text_patch_fn", base + 0x9000);
    definitions.insert("ksu_ext_kernel_init_site", base + 0x7000);
    definitions.insert("ksu_kernel_init_orig_insn_word", 0xe8);
    definitions.insert("ksu_strndup_orig_insn_word", 0xe8);
    let patched = <CallRel32 as BranchCodec>::encode(site, base + 0xa000).unwrap();
    let patched_disp = u32::from_le_bytes(patched[1..5].try_into().unwrap());
    definitions.insert(
        "ksu_strndup_patched_insn_word",
        0xe8u64 | (u64::from(patched_disp) << 8),
    );
    definitions
}

/// Pack a 5-byte `call rel32` instruction (`[0xe8, rel32]`) into the low 5 bytes
/// of a `u64` suitable for `.quad` embedding in the bootstrap rodata.
fn pack_call_rel32_word(insn: &[u8], label: &str) -> Result<u64> {
    ensure!(
        insn.len() == 5 && insn[0] == 0xe8,
        "x86-64 {label} site must be a 5-byte call rel32"
    );
    let disp = u32::from_le_bytes(insn[1..5].try_into().expect("4 bytes"));
    Ok(0xe8u64 | (u64::from(disp) << 8))
}
