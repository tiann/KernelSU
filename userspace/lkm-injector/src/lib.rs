//!
//! A standalone multi-architecture injector for KernelSU LKM capsules in raw
//! kernel images (`Image` / `bzImage`).
//!
//! The crate carries no KernelSU-specific policy: it turns a raw kernel image
//! plus one or more `.ko` modules into a patched image (and back) while
//! recording everything the bootstrap needs in a self-contained capsule.
//!
//! This file is the single public facade. The data contracts live in
//! [`types`], the error type in [`error`], the architecture probes in
//! [`arch`], and the orchestration in [`flow`]; everything else is internal.

mod arch;
mod bytes;
mod error;
mod flow;
mod kernel;
mod payload;
mod types;

pub use arch::{detect_arch, is_arch_supported, supported_arches};
pub use error::{Error, Result};
pub use flow::{inspect, inspect_module, patch, resolve_module_selector, restore, verify};
pub use types::{
    Arch, BtfInfo, KernelStatus, ModuleInfo, ModuleInput, ModuleSelectorCandidate, PatchOptions,
    PatchOutput, PatchedModuleSummary, RestoreOutput, VerifyReport, VermagicRewrite,
};
