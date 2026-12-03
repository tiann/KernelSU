//!
//! The main injection flow.  Six strongly-typed stages chain together:
//!
//! ```text
//! UnpackedKernel -> KernelAnalysis -> PreparedModules -> HookPlan -> LinkedPayload -> PatchOutput
//! ```
//!
//! The top-level [`patch`] just wires them together; each stage owns the data
//! the next one needs, so the sequence reads as the pipeline it is.

use anyhow::{Context, Result, ensure};

use crate::arch::{
    ArchBackend, ContainerSession, PatchPlan, PreparedImage, all_symbols, detect_arch,
    detect_backend, is_arch_supported,
};
use crate::error::Error;
use crate::kernel::btf::KernelBtf;
use crate::kernel::symbols::{
    GkiAbi, RecoveredKallsyms, RecoveredKernelMetadata, RequiredSymbols, SymbolMap,
    recover_gki_abi, recover_kernel_metadata,
};
use crate::payload::bootstrap::{
    BootstrapObject, CommonBootstrapParams, LinkedBootstrap, bootstrap_printk_address,
    common_bootstrap_definitions,
};
use crate::payload::capsule::{Capsule, CapsuleModuleInput, build_capsule_at};
use crate::payload::elf::{
    ExportedSymbolMap, ModuleExports, ModuleFixupAnalysis, analyze_module_exports_and_fixups,
    pack_fixups,
};
use crate::payload::modinfo::override_module_vermagic;
use crate::payload::restore_record::{ReplacedInjection, RestoreRecord, Undone, open_injection};
use crate::types::{
    Arch, ArchDescriptor, ModuleInput, PatchOptions, PatchOutput, PatchedModuleSummary,
    ReportDetails, VermagicRewrite,
};

// ---------------------------------------------------------------------------
// Internal injection report (used only by this flow)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct BtfReport {
    file_offset: usize,
    size: usize,
    type_count: usize,
}

#[derive(Clone, Debug)]
struct ModuleInjectionReport {
    index: usize,
    name: String,
    size: usize,
    args: String,
    optional: bool,
    vermagic: Option<VermagicRewrite>,
    fixup_count: usize,
    chained_symbols: Vec<(String, String)>,
    unresolved: Vec<String>,
}

#[derive(Debug)]
struct ImageInjectionReport {
    arch: &'static ArchDescriptor,
    kernel_release: String,
    btf: Option<BtfReport>,
    replaced: Option<ReplacedInjection>,
    kallsyms_layout: &'static str,
    kallsyms_count: usize,
    capsule_offset: usize,
    capsule_size: usize,
    bootstrap_offset: usize,
    bootstrap_size: usize,
    modules: Vec<ModuleInjectionReport>,
    details: ReportDetails,
}

/// One module entry of the chain, as prepared for injection.
struct ModuleData {
    name: String,
    args: String,
    optional: bool,
    rewritten: Vec<u8>,
    fixup_bytes: Vec<u8>,
    fixup_analysis: ModuleFixupAnalysis,
    vermagic: Option<VermagicRewrite>,
}

/// Static check that no earlier module has an unresolved symbol exported by a
/// later module in the chain (which would fail at boot due to load order).
pub(crate) fn validate_chain_order(
    module_names: &[String],
    fixup_analyses: &[ModuleFixupAnalysis],
    per_module_exports: &[ModuleExports],
) -> Result<()> {
    for (i, analysis) in fixup_analyses.iter().enumerate() {
        for sym in &analysis.unresolved {
            for (j, later_exports) in per_module_exports.iter().enumerate().skip(i + 1) {
                if later_exports.contains_key(sym) {
                    anyhow::bail!(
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

/// Reject any required (`optional = false`) module that depends on a symbol
/// whose effective exporter earlier in the chain is marked `optional = true`.
pub(crate) fn validate_chain_optional_dependencies(
    module_names: &[String],
    module_optional: &[bool],
    fixup_analyses: &[ModuleFixupAnalysis],
    per_module_exports: &[ModuleExports],
) -> Result<()> {
    for (i, analysis) in fixup_analyses.iter().enumerate() {
        if module_optional[i] {
            continue;
        }
        for (sym, _) in &analysis.chained_symbols {
            if let Some((j, exporter_name)) =
                per_module_exports[..i]
                    .iter()
                    .enumerate()
                    .find_map(|(idx, exports)| {
                        exports
                            .contains_key(sym)
                            .then_some((idx, module_names[idx].as_str()))
                    })
                && module_optional[j]
            {
                anyhow::bail!(
                    "required module '{}' (#{i}) depends on symbol '{sym}' exported by optional module '{exporter_name}' (#{j}); mark '{exporter_name}' as required or '{}' as optional",
                    module_names[i],
                    module_names[i]
                );
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Stage 1: UnpackedKernel
// ---------------------------------------------------------------------------

/// Detect the architecture, unpack the container and undo any prior injection.
struct UnpackedKernel {
    arch: Arch,
    backend: &'static dyn ArchBackend,
    desc: &'static ArchDescriptor,
    session: Box<dyn ContainerSession>,
    content: Vec<u8>,
    replaced: Option<ReplacedInjection>,
    original_container_state: Option<Vec<u8>>,
    prepared: PreparedImage,
}

impl UnpackedKernel {
    fn unpack(arch: Arch, backend: &'static dyn ArchBackend, kernel: &[u8]) -> Result<Self> {
        let desc = backend.descriptor();
        let unpacked = backend.unpack(kernel)?;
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
        Ok(Self {
            arch,
            backend,
            desc,
            session: unpacked.session,
            content,
            replaced,
            original_container_state,
            prepared,
        })
    }

    fn analyze(self) -> Result<KernelAnalysis> {
        let arities = crate::arch::all_arities(self.backend);
        let RecoveredKernelMetadata {
            kallsyms:
                RecoveredKallsyms {
                    symbols,
                    layout: kallsyms_layout,
                    count: kallsyms_count,
                },
            btf: kernel_btf,
        } = recover_kernel_metadata(
            &*self.prepared.layout,
            &self.content,
            self.prepared.kernel_total_size,
            self.desc.container_name,
            u64::from(self.desc.pointer_size),
            self.backend.kernel_address_validator(),
            self.backend.image_span_policy(),
            &arities,
        )?;
        let symbols = self.backend.refine_symbols(&self.content, symbols)?;
        let specs = all_symbols(self.backend);
        let required = RequiredSymbols::resolve(&specs, &symbols)?;
        self.prepared.target.validate_symbols(&required)?;
        let image_base = required.image_base();
        let (kernel_release, abi) = recover_gki_abi(
            &*self.prepared.layout,
            &self.content,
            image_base,
            required.get("linux_banner"),
            kernel_btf.as_ref(),
        )?;
        Ok(KernelAnalysis {
            arch: self.arch,
            backend: self.backend,
            desc: self.desc,
            session: self.session,
            content: self.content,
            replaced: self.replaced,
            original_container_state: self.original_container_state,
            prepared: self.prepared,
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
}

fn undo_injection(backend: &dyn ArchBackend, content: &[u8]) -> Result<Option<Undone>> {
    let desc = backend.descriptor();
    match open_injection(content, desc.e_machine)? {
        Some(patched) => {
            let restored = backend.undo_capsule_from_content(content, &patched)?;
            Ok(Some(Undone::new(restored, &patched)))
        }
        None => Ok(None),
    }
}

// ---------------------------------------------------------------------------
// Stage 2: KernelAnalysis
// ---------------------------------------------------------------------------

/// Recovered kernel metadata: symbols, kallsyms layout, BTF, release and ABI.
struct KernelAnalysis {
    arch: Arch,
    backend: &'static dyn ArchBackend,
    desc: &'static ArchDescriptor,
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

impl KernelAnalysis {
    fn prepare_modules(
        self,
        modules: &[ModuleInput],
        override_vermagic: bool,
    ) -> Result<PreparedModules> {
        let desc = self.desc;
        let mut prepared_modules = Vec::with_capacity(modules.len());
        let mut per_module_exports = ExportedSymbolMap::new();
        let mut module_names = Vec::with_capacity(modules.len());
        let mut module_optional = Vec::with_capacity(modules.len());
        let mut fixup_analyses = Vec::with_capacity(modules.len());
        let mut module_exports = Vec::with_capacity(modules.len());

        for module in modules {
            let name = module_display_name(module);
            let map_module_err = |err: anyhow::Error| -> anyhow::Error {
                if err.downcast_ref::<Error>().is_some() {
                    err
                } else {
                    Error::InvalidModule(format!("module '{name}': {err}")).into()
                }
            };
            let (rewritten, vermagic) = override_module_vermagic(
                &module.bytes,
                desc.e_machine,
                &self.kernel_release,
                override_vermagic,
            )
            .map_err(map_module_err)?;
            let (exports, analysis) = analyze_module_exports_and_fixups(
                &rewritten,
                &self.symbols,
                self.image_base,
                self.prepared.fixup_bounds_size,
                desc.e_machine,
                &per_module_exports,
            )
            .map_err(map_module_err)?;
            let fixup_bytes = pack_fixups(&analysis.fixups)?;

            for (sym, crc) in &exports {
                per_module_exports
                    .entry(sym.clone())
                    .or_insert_with(|| (name.clone(), *crc));
            }

            module_names.push(name.clone());
            module_optional.push(module.optional);
            fixup_analyses.push(ordering_view(&analysis));
            module_exports.push(exports);
            prepared_modules.push(ModuleData {
                name,
                args: module.args.clone(),
                optional: module.optional,
                rewritten,
                fixup_bytes,
                fixup_analysis: analysis,
                vermagic,
            });
        }

        validate_chain_order(&module_names, &fixup_analyses, &module_exports)?;
        validate_chain_optional_dependencies(
            &module_names,
            &module_optional,
            &fixup_analyses,
            &module_exports,
        )?;
        Ok(PreparedModules {
            analysis: self,
            modules: prepared_modules,
        })
    }
}

/// A cheap projection of the fields the chain-order check reads.
fn ordering_view(analysis: &ModuleFixupAnalysis) -> ModuleFixupAnalysis {
    ModuleFixupAnalysis {
        fixups: Vec::new(),
        unresolved: analysis.unresolved.clone(),
        chained_symbols: analysis.chained_symbols.clone(),
    }
}

fn module_display_name(module: &ModuleInput) -> String {
    if let Some(label) = &module.label
        && !label.is_empty()
    {
        return label.clone();
    }
    crate::payload::modinfo::read_module_name(&module.bytes).unwrap_or_else(|| "module".to_owned())
}

// ---------------------------------------------------------------------------
// Stage 3: PreparedModules
// ---------------------------------------------------------------------------

/// Modules rewritten for the target kernel with their fixup tables computed.
struct PreparedModules {
    analysis: KernelAnalysis,
    modules: Vec<ModuleData>,
}

impl PreparedModules {
    fn plan_hooks(self) -> Result<HookPlan> {
        let desc = self.analysis.desc;
        let bootstrap_object = BootstrapObject::parse(desc.bootstrap_object, desc.e_machine)
            .with_context(|| format!("cannot parse the embedded {} LKM bootstrap", desc.name))?;
        let plan = self.analysis.prepared.target.analyze_and_plan(
            &self.analysis.content,
            &self.analysis.symbols,
            &self.analysis.required,
            bootstrap_object.layout_spec(),
            self.analysis.kernel_btf.as_ref(),
        )?;

        let container_state = match &self.analysis.original_container_state {
            Some(state) => state.clone(),
            None => self.analysis.session.default_container_state()?,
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

        let capsule_inputs: Vec<CapsuleModuleInput<'_>> = self
            .modules
            .iter()
            .map(|module| CapsuleModuleInput {
                module: &module.rewritten,
                fixup_bytes: &module.fixup_bytes,
                fixup_count: module.fixup_analysis.fixups.len(),
                params: &module.args,
                optional: module.optional,
            })
            .collect();

        let capsule = build_capsule_at(
            plan.capsule_offset,
            plan.original_content.len(),
            &capsule_inputs,
            Some(&restore_bytes),
        )?;
        let reserve_extension = self.analysis.prepared.target.reserve_extension(
            &self.analysis.required,
            capsule.file_offset + capsule.data.len(),
        )?;

        Ok(HookPlan {
            analysis: self.analysis,
            modules: self.modules,
            bootstrap_object,
            plan,
            capsule,
            reserve_extension,
        })
    }
}

// ---------------------------------------------------------------------------
// Stage 4: HookPlan
// ---------------------------------------------------------------------------

/// The analysed patch plan plus the built capsule and the parsed bootstrap.
struct HookPlan {
    analysis: KernelAnalysis,
    modules: Vec<ModuleData>,
    bootstrap_object: BootstrapObject<'static>,
    plan: PatchPlan,
    capsule: Capsule,
    reserve_extension: usize,
}

impl HookPlan {
    fn link(self) -> Result<LinkedPayload> {
        let HookPlan {
            analysis,
            modules,
            bootstrap_object,
            plan,
            capsule,
            reserve_extension,
        } = self;

        let printk_address =
            bootstrap_printk_address(&analysis.required, &bootstrap_object, plan.code_address)?;
        let mut definitions = common_bootstrap_definitions(&CommonBootstrapParams {
            required: &analysis.required,
            abi: &analysis.abi,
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
        let bindings = analysis.prepared.target.arch_bootstrap_definitions(
            &plan,
            &bootstrap_object,
            plan.code_address,
        )?;
        for (key, value) in bindings.definitions {
            definitions.insert(key, value);
        }

        let bootstrap: LinkedBootstrap = bootstrap_object
            .link(
                plan.code_address,
                &definitions,
                analysis.backend.relocator(),
            )
            .with_context(|| {
                format!(
                    "cannot relocate the embedded {} LKM bootstrap",
                    analysis.desc.name
                )
            })?;
        ensure!(
            bootstrap.entry_address == plan.code_address,
            "linked bootstrap address does not match the selected text cave"
        );
        ensure!(
            bootstrap.strndup_adapter_address == bindings.strndup_adapter_address,
            "linked strndup adapter address does not match the pre-link layout"
        );
        ensure!(
            bootstrap.data.len() <= plan.code_cave_size,
            "code cave needs 0x{:x} bytes, cave has 0x{:x}",
            bootstrap.data.len(),
            plan.code_cave_size
        );

        Ok(LinkedPayload {
            analysis,
            modules,
            plan,
            capsule,
            reserve_extension,
            bootstrap,
        })
    }
}

// ---------------------------------------------------------------------------
// Stage 5: LinkedPayload
// ---------------------------------------------------------------------------

/// The relocated bootstrap and the capsule ready to be written into the image.
struct LinkedPayload {
    analysis: KernelAnalysis,
    modules: Vec<ModuleData>,
    plan: PatchPlan,
    capsule: Capsule,
    reserve_extension: usize,
    bootstrap: LinkedBootstrap,
}

impl LinkedPayload {
    fn finish(self) -> Result<PatchOutput> {
        let LinkedPayload {
            mut analysis,
            mut modules,
            plan,
            capsule,
            reserve_extension,
            bootstrap,
        } = self;

        let content = std::mem::take(&mut analysis.content);
        let (rebuilt, details) = analysis.prepared.target.apply_and_repack(
            content,
            &plan,
            &bootstrap,
            &capsule,
            &analysis.abi,
            reserve_extension,
        )?;

        let module_reports = modules
            .iter_mut()
            .enumerate()
            .map(|(index, module)| ModuleInjectionReport {
                index,
                name: module.name.clone(),
                size: module.rewritten.len(),
                args: module.args.clone(),
                optional: module.optional,
                vermagic: module.vermagic.take(),
                fixup_count: module.fixup_analysis.fixups.len(),
                chained_symbols: std::mem::take(&mut module.fixup_analysis.chained_symbols),
                unresolved: std::mem::take(&mut module.fixup_analysis.unresolved),
            })
            .collect();

        let report = ImageInjectionReport {
            arch: analysis.desc,
            kernel_release: analysis.kernel_release.clone(),
            replaced: analysis.replaced,
            btf: analysis.kernel_btf.as_ref().map(|btf| BtfReport {
                file_offset: btf.file_offset,
                size: btf.size,
                type_count: btf.type_count,
            }),
            kallsyms_layout: analysis.kallsyms_layout,
            kallsyms_count: analysis.kallsyms_count,
            capsule_offset: capsule.file_offset,
            capsule_size: capsule.data.len(),
            bootstrap_offset: plan.code_offset,
            bootstrap_size: bootstrap.data.len(),
            modules: module_reports,
            details,
        };
        Ok(patch_output_from_report(analysis.arch, report, rebuilt))
    }
}

fn patch_output_from_report(
    arch: Arch,
    report: ImageInjectionReport,
    patched_kernel: Vec<u8>,
) -> PatchOutput {
    let arch = Arch::from_elf_machine(report.arch.e_machine).unwrap_or(arch);
    let (repatched, replaced_capsule_offset, replaced_capsule_size, replaced_sites) =
        match report.replaced.as_ref() {
            Some(replaced) => (
                true,
                Some(replaced.capsule_offset),
                Some(replaced.capsule_size),
                Some(replaced.patched_sites),
            ),
            None => (false, None, None, None),
        };
    let btf = report.btf.map(|btf| crate::types::BtfInfo {
        file_offset: btf.file_offset,
        size: btf.size,
        type_count: btf.type_count,
    });
    PatchOutput {
        arch,
        kernel_release: report.kernel_release,
        repatched,
        replaced_capsule_offset,
        replaced_capsule_size,
        replaced_sites,
        btf,
        kallsyms_layout: report.kallsyms_layout,
        kallsyms_count: report.kallsyms_count,
        capsule_offset: report.capsule_offset,
        capsule_size: report.capsule_size,
        bootstrap_offset: report.bootstrap_offset,
        bootstrap_size: report.bootstrap_size,
        modules: report
            .modules
            .into_iter()
            .map(|module| PatchedModuleSummary {
                index: module.index,
                name: module.name,
                size: module.size,
                args: module.args,
                optional: module.optional,
                vermagic: module.vermagic,
                fixup_count: module.fixup_count,
                chained_symbols: module.chained_symbols,
                unresolved: module.unresolved,
            })
            .collect(),
        details: report
            .details
            .iter()
            .map(|(label, value)| ((*label).to_owned(), value.clone()))
            .collect(),
        patched_kernel,
    }
}

/// Inject one or more kernel modules into a raw kernel image.
pub fn patch(
    kernel: &[u8],
    modules: &[ModuleInput],
    options: &PatchOptions,
) -> crate::Result<PatchOutput> {
    let arch = detect_arch(kernel).ok_or(Error::UnrecognizedKernel)?;
    if !is_arch_supported(arch) {
        return Err(Error::UnsupportedArchitecture(arch));
    }
    let backend = detect_backend(kernel).map_err(|_| Error::UnrecognizedKernel)?;
    if modules.is_empty() {
        return Err(Error::Other(anyhow::anyhow!(
            "at least one kernel module is required"
        )));
    }
    for (index, module) in modules.iter().enumerate() {
        let machine = crate::flow::inspect::module_elf_machine(&module.bytes).ok_or_else(|| {
            Error::InvalidModule(format!(
                "module #{index} is not a little-endian ELF64 object"
            ))
        })?;
        if machine != arch.elf_machine() {
            return Err(Error::InvalidModule(format!(
                "module #{index} has ELF machine {} instead of {arch}",
                crate::types::arch_label(machine)
            )));
        }
    }
    let unpacked = UnpackedKernel::unpack(arch, backend, kernel)?;
    if !options.allow_repatch && unpacked.replaced.is_some() {
        return Err(Error::AlreadyPatched);
    }
    let analysis = unpacked.analyze()?;
    let prepared = analysis.prepare_modules(modules, options.override_vermagic)?;
    let hook = prepared.plan_hooks()?;
    let linked = hook.link()?;
    let output = linked.finish()?;

    if options.verify_after_patch {
        crate::flow::restore::verify_and_restore_content(backend, &output.patched_kernel)?;
    }

    Ok(output)
}
