//!
//! The main injection / verification / restore flow.
//!
//! # Flow
//!
//! The `patch` path is six strongly-typed stages:
//!
//! ```text
//!   UnpackedKernel -> KernelAnalysis -> PreparedModules -> HookPlan -> LinkedPayload -> PatchOutput
//! ```
//!
//! 1. `UnpackedKernel`  - detect the architecture, unpack the container and
//!    undo any prior injection.
//! 2. `KernelAnalysis`  - recover kallsyms + BTF, resolve the required kernel
//!    symbols, recover the release string and the GKI `load_info` ABI.
//! 3. `PreparedModules` - rewrite each module for the target kernel, compute
//!    export/fixup tables and validate the chain order.
//! 4. `HookPlan`        - analyze the hook sites and plan the patch, build the
//!    capsule and the restore record, and reserve the capsule extension.
//! 5. `LinkedPayload`   - assemble the common + architecture link definitions
//!    and relocate the bootstrap.
//! 6. `PatchOutput`     - write the bootstrap and capsule into the image and
//!    repack the container.
//!
//! `inspect` is the read-only probe (`inspect_module` / `inspect`), and
//! `verify`/`restore` share one unpack of the patched image to check its
//! integrity and restore it to the original bytes.

pub(crate) mod inspect;
pub(crate) mod patch;
pub(crate) mod restore;

pub use inspect::{inspect, inspect_module, resolve_module_selector};
pub use patch::patch;
pub use restore::{restore, verify};

#[cfg(test)]
mod tests {
    use super::patch::{validate_chain_optional_dependencies, validate_chain_order};
    use crate::payload::elf::{ModuleExports, ModuleFixupAnalysis};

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

    #[test]
    fn rejects_required_module_depending_on_optional_exporter() {
        let names = vec!["opt_a".to_owned(), "req_b".to_owned()];
        let mut exports_a = ModuleExports::new();
        exports_a.insert("sym_from_opt".to_owned(), Some(0x1111_2222));
        let per_module_exports = vec![exports_a, ModuleExports::new()];
        let analyses = vec![
            ModuleFixupAnalysis::default(),
            ModuleFixupAnalysis {
                fixups: Vec::new(),
                unresolved: Vec::new(),
                chained_symbols: vec![("sym_from_opt".to_owned(), "opt_a".to_owned())],
            },
        ];

        // optional=true -> optional=false must be rejected.
        let err = validate_chain_optional_dependencies(
            &names,
            &[true, false],
            &analyses,
            &per_module_exports,
        )
        .unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("sym_from_opt"), "{msg}");
        assert!(msg.contains("opt_a"), "{msg}");

        // optional=true -> optional=true is allowed.
        validate_chain_optional_dependencies(&names, &[true, true], &analyses, &per_module_exports)
            .unwrap();

        // When an earlier required module exports the same symbol, it shadows
        // the later optional exporter and is allowed.
        let names_three = vec!["req_0".to_owned(), "opt_1".to_owned(), "req_2".to_owned()];
        let mut exports_req = ModuleExports::new();
        exports_req.insert("sym_from_opt".to_owned(), Some(0x1111_2222));
        let mut exports_opt = ModuleExports::new();
        exports_opt.insert("sym_from_opt".to_owned(), Some(0x1111_2222));
        let per_three = vec![exports_req, exports_opt, ModuleExports::new()];
        let analyses_three = vec![
            ModuleFixupAnalysis::default(),
            ModuleFixupAnalysis::default(),
            ModuleFixupAnalysis {
                fixups: Vec::new(),
                unresolved: Vec::new(),
                chained_symbols: vec![("sym_from_opt".to_owned(), "req_0".to_owned())],
            },
        ];
        validate_chain_optional_dependencies(
            &names_three,
            &[false, true, false],
            &analyses_three,
            &per_three,
        )
        .unwrap();
    }
}
