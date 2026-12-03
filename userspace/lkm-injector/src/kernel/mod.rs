//!
//! Stage 2 of the injection flow: read-only kernel analysis and the
//! cross-architecture Linux kernel contract.

pub(crate) mod btf;
pub(crate) mod contract;
pub(crate) mod layout;
pub(crate) mod scan;
pub(crate) mod symbols;
