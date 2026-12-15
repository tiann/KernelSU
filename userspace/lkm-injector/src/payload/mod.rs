//!
//! Module, wire-format and linker payload: ELF access, .modinfo, the capsule,
//! the restore record, and the bootstrap ET_REL linker.

pub(crate) mod bootstrap;
pub(crate) mod capsule;
pub(crate) mod elf;
pub(crate) mod modinfo;
pub(crate) mod restore_record;
