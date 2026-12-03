//!
//! Shared high-level orchestration for `boot-patch-v2` injection,
//! rollback-before-repatch, and `boot-restore-v2` restoration.

use anyhow::{Context, Result, bail, ensure};

use crate::Error;

use super::backend::{ArchBackend, ContainerSession, PreparedImage};
use super::bootstrap::{
    BootstrapObject, CommonBootstrapParams, bootstrap_printk_address, common_bootstrap_definitions,
};
use super::btf::KernelBtf;
use super::capsule::{CapsuleModuleInput, build_capsule_at};
use super::elf::{
    ExportedSymbolMap, ModuleExports, ModuleFixupAnalysis, collect_module_fixups,
    extract_module_exports, pack_fixups,
};
use super::modinfo::override_module_vermagic;
use super::restore::{
    PatchedImage, ReplacedInjection, RestoreRecord, RestoreReport, RestoredImage, Undone,
    open_injection, open_patched_image,
};
use super::symbols::{
    GkiAbi, RecoveredKallsyms, RecoveredKernelMetadata, RequiredSymbols, SymbolMap,
    recover_gki_abi, recover_kernel_metadata,
};
use super::{BtfReport, ImageInjectionReport, ModuleInjectionReport, VermagicRewrite};

/// One module entry passed to [`inject_image_chain`].
#[derive(Clone, Debug)]
pub struct ChainModuleInput<'a> {
    pub name: String,
    pub bytes: &'a [u8],
    pub load_args: String,
    pub optional: bool,
}

/// Undo any prior injection recorded inside `content`.
pub fn undo_injection(backend: &dyn ArchBackend, content: &[u8]) -> Result<Option<Undone>> {
    let desc = backend.descriptor();
    match open_injection(content, desc.e_machine)? {
        Some(patched) => {
            let restored = backend.undo_capsule_from_content(content, &patched)?;
            Ok(Some(Undone::new(restored, &patched)))
        }
        None => Ok(None),
    }
}

/// Static check that no earlier module has an unresolved symbol exported by a
/// later module in the chain (which would fail at boot due to load order).
pub fn validate_chain_order(
    module_names: &[String],
    fixup_analyses: &[ModuleFixupAnalysis],
    per_module_exports: &[ModuleExports],
) -> Result<()> {
    for (i, analysis) in fixup_analyses.iter().enumerate() {
        for sym in &analysis.unresolved {
            for (j, later_exports) in per_module_exports.iter().enumerate().skip(i + 1) {
                if later_exports.contains_key(sym) {
                    bail!(
                        "module '{}' (#{i}) references unresolved symbol '{sym}' exported by later module '{}' (#{j}); reorder --module so '{}' comes before '{}'",
                        module_names[i],
                        module_names[j],
                        module_names[j],
                        module_names[i]
                    );
                }
            }
        }
    }
    Ok(())
}

/// Unpacked and analyzed kernel ready for module chain resolution and injection.
///
/// Splitting unpacking + `linux_banner` recovery from module loading lets the
/// caller resolve KMI from the decompressed `linux_banner` (necessary for
/// compressed containers such as x86-64 `bzImage`) before loading `@bundled`.
pub struct PreparedInjection<'a> {
    backend: &'a dyn ArchBackend,
    session: Box<dyn ContainerSession>,
    content: Vec<u8>,
    replaced: Option<ReplacedInjection>,
    original_container_state: Option<Vec<u8>>,
    prepared: PreparedImage,
    symbols: SymbolMap,
    kallsyms_layout: &'static str,
    kallsyms_count: usize,
    kernel_btf: Option<KernelBtf>,
    required: RequiredSymbols,
    image_base: u64,
    kernel_release: String,
    abi: GkiAbi,
}

impl PreparedInjection<'_> {
    /// Inject an ordered chain of modules into this prepared kernel.
    pub fn inject(
        self,
        modules: &[ChainModuleInput<'_>],
        override_vermagic: bool,
    ) -> Result<(Vec<u8>, ImageInjectionReport)> {
        ensure!(
            !modules.is_empty(),
            "at least one kernel module is required"
        );
        let PreparedInjection {
            backend,
            session,
            content,
            replaced,
            original_container_state,
            prepared,
            symbols,
            kallsyms_layout,
            kallsyms_count,
            kernel_btf,
            required,
            image_base,
            kernel_release,
            abi,
        } = self;
        let desc = backend.descriptor();

        let mut rewritten_modules: Vec<Vec<u8>> = Vec::with_capacity(modules.len());
        let mut fixup_tables: Vec<Vec<u8>> = Vec::with_capacity(modules.len());
        let mut per_module_exports: Vec<ModuleExports> = Vec::with_capacity(modules.len());
        let mut fixup_analyses: Vec<ModuleFixupAnalysis> = Vec::with_capacity(modules.len());
        let mut vermagics: Vec<Option<VermagicRewrite>> = Vec::with_capacity(modules.len());
        let mut prior_exports = ExportedSymbolMap::new();

        for input in modules {
            let (rewritten, vermagic) = override_module_vermagic(
                input.bytes,
                desc.e_machine,
                &kernel_release,
                override_vermagic,
            )?;
            let exports = extract_module_exports(&rewritten, desc.e_machine)?;
            let analysis = collect_module_fixups(
                &rewritten,
                &symbols,
                image_base,
                prepared.fixup_bounds_size,
                desc.e_machine,
                &prior_exports,
            )?;
            let fixup_bytes = pack_fixups(&analysis.fixups)?;

            for (sym, crc) in &exports {
                prior_exports
                    .entry(sym.clone())
                    .or_insert_with(|| (input.name.clone(), *crc));
            }

            rewritten_modules.push(rewritten);
            fixup_tables.push(fixup_bytes);
            per_module_exports.push(exports);
            fixup_analyses.push(analysis);
            vermagics.push(vermagic);
        }

        let module_names: Vec<String> = modules.iter().map(|m| m.name.clone()).collect();
        validate_chain_order(&module_names, &fixup_analyses, &per_module_exports)?;

        let bootstrap_object = BootstrapObject::parse(desc.bootstrap_object, desc.e_machine)
            .with_context(|| format!("cannot parse the embedded {} LKM bootstrap", desc.name))?;
        let plan = prepared.target.analyze_and_plan(
            &content,
            &symbols,
            &required,
            bootstrap_object.layout_spec(),
            kernel_btf.as_ref(),
        )?;

        let container_state = match original_container_state {
            Some(state) => state,
            None => session.default_container_state()?,
        };
        let restore_record = RestoreRecord::new(
            desc.e_machine,
            &plan.original_content,
            container_state,
            plan.sites.clone(),
            plan.caves.clone(),
            plan.capsule_offset,
        )?;
        let restore_bytes = restore_record.encode()?;

        let capsule_inputs: Vec<CapsuleModuleInput<'_>> = (0..modules.len())
            .map(|i| CapsuleModuleInput {
                module: &rewritten_modules[i],
                fixup_bytes: &fixup_tables[i],
                fixup_count: fixup_analyses[i].fixups.len(),
                params: &modules[i].load_args,
                optional: modules[i].optional,
            })
            .collect();

        let capsule = build_capsule_at(
            plan.capsule_offset,
            plan.original_content.len(),
            &capsule_inputs,
            Some(&restore_bytes),
        )?;
        let reserve_extension = prepared
            .target
            .reserve_extension(&required, capsule.file_offset + capsule.data.len())?;

        let printk_address = bootstrap_printk_address(
            &required,
            &bootstrap_object,
            plan.code_address,
            plan.init_code_address,
        )?;
        let mut definitions = common_bootstrap_definitions(&CommonBootstrapParams {
            required: &required,
            abi: &abi,
            async_synchronize_full_address: plan.async_synchronize_full_address,
            strndup_user_address: plan.strndup_user_address,
            memblock_reserve_address: plan.memblock_reserve_address,
            printk_address,
            capsule_file_offset: capsule.file_offset,
            capsule_size: capsule.data.len(),
            module_count: modules.len(),
            capsule_args_offset: capsule
                .args_region_offset
                .saturating_sub(capsule.file_offset),
            capsule_args_size: capsule.args_region_size,
            reserve_extension,
        });
        for &(key, value) in &plan.extra_definitions {
            definitions.insert(key, value);
        }

        let bootstrap = if let Some(init_address) = plan.init_code_address {
            bootstrap_object.link_split(
                plan.code_address,
                init_address,
                &definitions,
                backend.relocator(),
            )
        } else {
            bootstrap_object.link(plan.code_address, &definitions, backend.relocator())
        }
        .with_context(|| format!("cannot relocate the embedded {} LKM bootstrap", desc.name))?;
        let expected_entry_address = plan.init_code_address.unwrap_or(plan.code_address);
        ensure!(
            bootstrap.entry_address == expected_entry_address,
            "linked bootstrap address does not match the selected text cave"
        );
        ensure!(
            bootstrap.data.len() <= plan.code_cave_size,
            "code cave needs 0x{:x} bytes, cave has 0x{:x}",
            bootstrap.data.len(),
            plan.code_cave_size
        );
        if let (Some(init_data), Some(init_cave_size)) =
            (&bootstrap.init_data, plan.init_code_cave_size)
        {
            ensure!(
                init_data.len() <= init_cave_size,
                "init code cave needs 0x{:x} bytes, cave has 0x{:x}",
                init_data.len(),
                init_cave_size
            );
        }

        let bootstrap_size =
            bootstrap.data.len() + bootstrap.init_data.as_ref().map_or(0, Vec::len);
        let (rebuilt, details) = prepared.target.apply_and_repack(
            content,
            &plan,
            &bootstrap,
            &capsule,
            &abi,
            reserve_extension,
        )?;

        let module_reports = (0..modules.len())
            .map(|i| {
                let analysis = &mut fixup_analyses[i];
                ModuleInjectionReport {
                    index: i,
                    name: modules[i].name.clone(),
                    size: rewritten_modules[i].len(),
                    args: modules[i].load_args.clone(),
                    optional: modules[i].optional,
                    vermagic: vermagics[i].take(),
                    fixup_count: analysis.fixups.len(),
                    chained_symbols: std::mem::take(&mut analysis.chained_symbols),
                    unresolved: std::mem::take(&mut analysis.unresolved),
                }
            })
            .collect();

        Ok((
            rebuilt,
            ImageInjectionReport {
                arch: desc,
                kernel_release,
                replaced,
                btf: kernel_btf.map(|btf| BtfReport {
                    file_offset: btf.file_offset,
                    size: btf.size,
                    type_count: btf.type_count,
                }),
                kallsyms_layout,
                kallsyms_count,
                capsule_offset: capsule.file_offset,
                capsule_size: capsule.data.len(),
                bootstrap_offset: plan.code_offset,
                bootstrap_size,
                modules: module_reports,
                details,
            },
        ))
    }
}

/// Unpack `raw_kernel`, undo any prior v2 injection, and recover kernel
/// metadata and `linux_banner` release string before loading modules.
pub fn prepare_injection<'a>(
    backend: &'a dyn ArchBackend,
    raw_kernel: &[u8],
) -> Result<PreparedInjection<'a>> {
    let desc = backend.descriptor();
    let unpacked = backend.unpack(raw_kernel)?;
    let (content, replaced, original_container_state) =
        match undo_injection(backend, &unpacked.content)? {
            Some(undone) => (
                undone.content,
                Some(undone.replaced),
                Some(undone.original_container_state),
            ),
            None => (unpacked.content, None, None),
        };

    let prepared = unpacked
        .session
        .prepare_image(&content, original_container_state.as_deref())?;
    let RecoveredKernelMetadata {
        kallsyms:
            RecoveredKallsyms {
                symbols,
                layout: kallsyms_layout,
                count: kallsyms_count,
            },
        btf: kernel_btf,
    } = recover_kernel_metadata(
        &*prepared.layout,
        &content,
        prepared.kernel_total_size,
        desc.container_name,
        u64::from(desc.pointer_size),
        backend.kernel_address_validator(),
    )?;
    let required = RequiredSymbols::resolve(backend.required_symbols(), &symbols)?;
    prepared.target.validate_symbols(&required)?;
    let image_base = required.image_base();
    let (kernel_release, abi) = recover_gki_abi(
        &*prepared.layout,
        &content,
        image_base,
        required.get("linux_banner"),
        kernel_btf.as_ref(),
    )?;

    Ok(PreparedInjection {
        backend,
        session: unpacked.session,
        content,
        replaced,
        original_container_state,
        prepared,
        symbols,
        kallsyms_layout,
        kallsyms_count,
        kernel_btf,
        required,
        image_base,
        kernel_release,
        abi,
    })
}

/// Verified decompressed kernel content and restore metadata before repacking.
pub struct VerifiedRestoreContent {
    pub session: Box<dyn ContainerSession>,
    pub restored_content: Vec<u8>,
    pub patched: PatchedImage,
    pub report: RestoreReport,
}

/// Undo and verify a `boot-patch-v2` injection in decompressed memory (sites
/// and SHA-256) without recompressing or repacking the container.
pub fn verify_and_restore_content(
    backend: &dyn ArchBackend,
    raw_kernel: &[u8],
) -> Result<VerifiedRestoreContent> {
    let desc = backend.descriptor();
    let unpacked = backend.unpack(raw_kernel)?;
    // A failure to open the patched image here means there is no usable
    // injection: keep the exact typed variant (`InvalidRestoreRecord` for a
    // corrupt record) and otherwise report `NotPatched`.
    let patched = open_patched_image(&unpacked.content, desc.e_machine, desc.container_name)
        .map_err(|error| error.downcast::<Error>().unwrap_or(Error::NotPatched))?;
    let restored_content = backend.undo_capsule_from_content(&unpacked.content, &patched)?;
    let report = RestoreReport {
        arch: desc,
        capsule_offset: patched.capsule_offset,
        capsule_size: patched.capsule_size,
        patched_sites: patched.record.sites.len(),
        patched_caves: patched.record.caves.len(),
        original_content_len: patched.record.original_content_len,
        details: Vec::new(),
    };
    Ok(VerifiedRestoreContent {
        session: unpacked.session,
        restored_content,
        patched,
        report,
    })
}

/// Undo a `boot-patch-v2` injection using the capsule's restore record.
pub fn restore_image(backend: &dyn ArchBackend, raw_kernel: &[u8]) -> Result<RestoredImage> {
    let VerifiedRestoreContent {
        session,
        restored_content,
        patched,
        mut report,
    } = verify_and_restore_content(backend, raw_kernel)?;
    let (image, details) = session.repack_restored(restored_content, &patched.record)?;
    report.details = details;
    Ok(RestoredImage { image, report })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_inverted_module_chain_order() {
        let names = vec!["b_test".to_owned(), "a_test".to_owned()];
        let analyses = vec![
            ModuleFixupAnalysis {
                fixups: Vec::new(),
                unresolved: vec!["exported_by_a".to_owned()],
                chained_symbols: Vec::new(),
            },
            ModuleFixupAnalysis::default(),
        ];
        let mut exports_a = ModuleExports::new();
        exports_a.insert("exported_by_a".to_owned(), Some(0x1234_5678));
        let per_module_exports = vec![ModuleExports::new(), exports_a];

        let err = validate_chain_order(&names, &analyses, &per_module_exports).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("exported_by_a"), "{msg}");
        assert!(msg.contains("reorder --module"), "{msg}");
    }
}
