#![allow(clippy::similar_names)]

use std::collections::BTreeSet;
#[cfg(any(test, feature = "arch-x86_64"))]
use std::collections::{BTreeMap, HashMap};
use std::fmt;
#[cfg(any(test, feature = "arch-x86_64"))]
use std::sync::OnceLock;

use anyhow::{Result, ensure};

use crate::bytes;

const BTF_MAGIC: u16 = 0xeb9f;
const BTF_VERSION: u8 = 1;
const BTF_HEADER_SIZE: usize = 24;
const BTF_MAGIC_BYTES: &[u8; 4] = b"\x9f\xeb\x01\x00";

pub(crate) const BTF_KIND_INT: u8 = 1;
pub(crate) const BTF_KIND_PTR: u8 = 2;
const BTF_KIND_ARRAY: u8 = 3;
pub(crate) const BTF_KIND_STRUCT: u8 = 4;
#[cfg(test)]
pub(crate) const BTF_INT_SIGNED: u32 = 1;
const BTF_KIND_UNION: u8 = 5;
const BTF_KIND_ENUM: u8 = 6;
const BTF_KIND_FWD: u8 = 7;
const BTF_KIND_TYPEDEF: u8 = 8;
const BTF_KIND_VOLATILE: u8 = 9;
const BTF_KIND_CONST: u8 = 10;
const BTF_KIND_RESTRICT: u8 = 11;
const BTF_KIND_FUNC: u8 = 12;
const BTF_KIND_FUNC_PROTO: u8 = 13;
const BTF_KIND_VAR: u8 = 14;
const BTF_KIND_DATASEC: u8 = 15;
const BTF_KIND_FLOAT: u8 = 16;
const BTF_KIND_DECL_TAG: u8 = 17;
const BTF_KIND_TYPE_TAG: u8 = 18;
const BTF_KIND_ENUM64: u8 = 19;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct LoadInfoLayout {
    pub structure_size: u64,
    pub hdr_offset: u64,
    pub len_offset: u64,
}

#[cfg(any(test, feature = "arch-x86_64"))]
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct BtfStructField {
    pub offset: u64,
    pub size: Option<u64>,
}

#[cfg(any(test, feature = "arch-x86_64"))]
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct BtfStructLayout {
    pub size: u64,
    pub fields: BTreeMap<String, BtfStructField>,
}

#[cfg(any(test, feature = "arch-x86_64"))]
#[derive(Clone)]
pub(crate) struct CachedBtfIndex {
    strings_start: usize,
    strings_end: usize,
    types: Vec<BtfType>,
    structs_by_name: HashMap<String, Vec<usize>>,
}

#[cfg(any(test, feature = "arch-x86_64"))]
impl CachedBtfIndex {
    fn from_candidate(candidate: &BtfCandidate<'_>, base_offset: usize) -> Self {
        let mut types = Vec::with_capacity(candidate.types.len());
        let mut structs_by_name: HashMap<String, Vec<usize>> = HashMap::new();
        for (index, &btf_type) in candidate.types.iter().enumerate() {
            if btf_type.kind == BTF_KIND_STRUCT
                && let Some(name) = candidate.string(btf_type.name_offset)
                && !name.is_empty()
            {
                structs_by_name
                    .entry(name.to_owned())
                    .or_default()
                    .push(index);
            }
            types.push(BtfType {
                payload_offset: btf_type.payload_offset - base_offset,
                ..btf_type
            });
        }
        Self {
            strings_start: candidate.strings_start - base_offset,
            strings_end: candidate.strings_end - base_offset,
            types,
            structs_by_name,
        }
    }
}

#[derive(Clone, Default)]
pub struct KernelBtf {
    pub file_offset: usize,
    pub size: usize,
    pub type_count: usize,
    pub load_info: Option<LoadInfoLayout>,
    #[cfg(any(test, feature = "arch-x86_64"))]
    pub pointer_size: u64,
    #[cfg(any(test, feature = "arch-x86_64"))]
    pub blob: Vec<u8>,
    #[cfg(any(test, feature = "arch-x86_64"))]
    pub(crate) cached_index: OnceLock<Option<CachedBtfIndex>>,
}

impl fmt::Debug for KernelBtf {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut dbg = f.debug_struct("KernelBtf");
        dbg.field("file_offset", &self.file_offset)
            .field("size", &self.size)
            .field("type_count", &self.type_count)
            .field("load_info", &self.load_info);
        #[cfg(any(test, feature = "arch-x86_64"))]
        dbg.field("pointer_size", &self.pointer_size)
            .field("blob_len", &self.blob.len());
        dbg.finish()
    }
}

impl KernelBtf {
    /// Query a named struct's size and byte offsets for the requested fields.
    #[cfg(any(test, feature = "arch-x86_64"))]
    pub fn struct_layout(&self, name: &str, fields: &[&str]) -> Option<BtfStructLayout> {
        let index = self
            .cached_index
            .get_or_init(|| {
                if self.blob.is_empty() || self.pointer_size == 0 {
                    return None;
                }
                let candidate = BtfCandidate::parse_unchecked(&self.blob, 0)?;
                Some(CachedBtfIndex::from_candidate(&candidate, 0))
            })
            .as_ref()?;
        let indices = index.structs_by_name.get(name)?;
        let table = BtfTypeTable {
            data: &self.blob,
            strings_start: index.strings_start,
            strings_end: index.strings_end,
            types: &index.types,
        };
        table.struct_layout_for_indices(indices, fields, self.pointer_size)
    }
}

#[derive(Clone, Copy, Debug)]
struct BtfType {
    kind: u8,
    vlen: u16,
    kind_flag: bool,
    name_offset: u32,
    size_or_type: u32,
    payload_offset: usize,
}

#[derive(Debug)]
pub struct BtfCandidate<'a> {
    data: &'a [u8],
    file_offset: usize,
    blob_end: usize,
    strings_start: usize,
    strings_end: usize,
    types: Vec<BtfType>,
}

#[derive(Clone, Copy)]
struct BtfTypeTable<'a> {
    data: &'a [u8],
    strings_start: usize,
    strings_end: usize,
    types: &'a [BtfType],
}

fn ranges_overlap(
    left_start: usize,
    left_end: usize,
    right_start: usize,
    right_end: usize,
) -> bool {
    left_start.max(right_start) < left_end.min(right_end)
}

fn read_string(data: &[u8], strings_start: usize, strings_end: usize, offset: u32) -> Option<&str> {
    let start = strings_start.checked_add(usize::try_from(offset).ok()?)?;
    if start >= strings_end {
        return None;
    }
    let tail = data.get(start..strings_end)?;
    let length = tail.iter().position(|byte| *byte == 0)?;
    std::str::from_utf8(tail.get(..length)?).ok()
}

fn payload_size(kind: u8, vlen: u16) -> Option<usize> {
    let vlen = usize::from(vlen);
    match kind {
        BTF_KIND_INT | BTF_KIND_VAR | BTF_KIND_DECL_TAG => Some(4),
        BTF_KIND_PTR | BTF_KIND_FWD | BTF_KIND_TYPEDEF | BTF_KIND_VOLATILE | BTF_KIND_CONST
        | BTF_KIND_RESTRICT | BTF_KIND_FUNC | BTF_KIND_FLOAT | BTF_KIND_TYPE_TAG => Some(0),
        BTF_KIND_ARRAY => Some(12),
        BTF_KIND_STRUCT | BTF_KIND_UNION | BTF_KIND_DATASEC | BTF_KIND_ENUM64 => {
            vlen.checked_mul(12)
        }
        BTF_KIND_ENUM | BTF_KIND_FUNC_PROTO => vlen.checked_mul(8),
        _ => None,
    }
}

impl<'a> BtfCandidate<'a> {
    fn parse(data: &'a [u8], file_offset: usize) -> Option<Self> {
        let parsed = Self::parse_unchecked(data, file_offset)?;
        parsed.validate_references().then_some(parsed)
    }

    fn table(&self) -> BtfTypeTable<'_> {
        BtfTypeTable {
            data: self.data,
            strings_start: self.strings_start,
            strings_end: self.strings_end,
            types: &self.types,
        }
    }

    fn parse_unchecked(data: &'a [u8], file_offset: usize) -> Option<Self> {
        let magic = bytes::read_u16(data, file_offset).ok()?;
        let version = *data.get(file_offset.checked_add(2)?)?;
        let flags = *data.get(file_offset.checked_add(3)?)?;
        let header_length =
            usize::try_from(bytes::read_u32(data, file_offset.checked_add(4)?).ok()?).ok()?;
        if magic != BTF_MAGIC
            || version != BTF_VERSION
            || flags != 0
            || header_length < BTF_HEADER_SIZE
        {
            return None;
        }

        let header_end = file_offset.checked_add(header_length)?;
        let type_offset =
            usize::try_from(bytes::read_u32(data, file_offset.checked_add(8)?).ok()?).ok()?;
        let type_length =
            usize::try_from(bytes::read_u32(data, file_offset.checked_add(12)?).ok()?).ok()?;
        let strings_offset =
            usize::try_from(bytes::read_u32(data, file_offset.checked_add(16)?).ok()?).ok()?;
        let strings_length =
            usize::try_from(bytes::read_u32(data, file_offset.checked_add(20)?).ok()?).ok()?;
        let types_start = header_end.checked_add(type_offset)?;
        let types_end = types_start.checked_add(type_length)?;
        let strings_start = header_end.checked_add(strings_offset)?;
        let strings_end = strings_start.checked_add(strings_length)?;
        if header_end > data.len()
            || types_start < header_end
            || strings_start < header_end
            || types_end > data.len()
            || strings_end > data.len()
            || strings_length == 0
            || ranges_overlap(types_start, types_end, strings_start, strings_end)
            || data.get(strings_start).copied() != Some(0)
            || data.get(strings_end.checked_sub(1)?).copied() != Some(0)
        {
            return None;
        }

        let mut types = Vec::new();
        let mut position = types_start;
        while position < types_end {
            let header_end = position.checked_add(12)?;
            if header_end > types_end {
                return None;
            }
            let name_offset = bytes::read_u32(data, position).ok()?;
            let info = bytes::read_u32(data, position.checked_add(4)?).ok()?;
            let size_or_type = bytes::read_u32(data, position.checked_add(8)?).ok()?;
            let kind = u8::try_from((info >> 24) & 0x1f).ok()?;
            let vlen = u16::try_from(info & 0xffff).ok()?;
            let payload_length = payload_size(kind, vlen)?;
            let next = header_end.checked_add(payload_length)?;
            if next > types_end {
                return None;
            }
            read_string(data, strings_start, strings_end, name_offset)?;
            types.push(BtfType {
                kind,
                vlen,
                kind_flag: info >> 31 != 0,
                name_offset,
                size_or_type,
                payload_offset: header_end,
            });
            position = next;
        }
        if position != types_end {
            return None;
        }

        Some(Self {
            data,
            file_offset,
            blob_end: strings_end.max(types_end),
            strings_start,
            strings_end,
            types,
        })
    }

    #[cfg(any(test, feature = "arch-x86_64"))]
    fn string(&self, offset: u32) -> Option<&'a str> {
        read_string(self.data, self.strings_start, self.strings_end, offset)
    }

    fn validate_references(&self) -> bool {
        self.table().validate_references()
    }

    pub const fn file_offset(&self) -> usize {
        self.file_offset
    }

    pub const fn size(&self) -> usize {
        self.blob_end - self.file_offset
    }

    pub fn to_kernel_btf(
        &self,
        pointer_size: u64,
        expected_arities: &[(&str, u16)],
    ) -> Result<KernelBtf> {
        let table = self.table();
        let load_info = table.load_info_layout(pointer_size)?;
        table.validate_function_abis(expected_arities)?;
        #[cfg(any(test, feature = "arch-x86_64"))]
        {
            let cached_index = OnceLock::new();
            let _ = cached_index.set(Some(CachedBtfIndex::from_candidate(self, self.file_offset)));
            Ok(KernelBtf {
                file_offset: self.file_offset,
                size: self.size(),
                type_count: self.types.len(),
                load_info,
                pointer_size,
                blob: self.data[self.file_offset..self.blob_end].to_vec(),
                cached_index,
            })
        }
        #[cfg(not(any(test, feature = "arch-x86_64")))]
        {
            let _ = pointer_size;
            Ok(KernelBtf {
                file_offset: self.file_offset,
                size: self.size(),
                type_count: self.types.len(),
                load_info,
            })
        }
    }
}

impl<'a> BtfTypeTable<'a> {
    fn string(&self, offset: u32) -> Option<&'a str> {
        read_string(self.data, self.strings_start, self.strings_end, offset)
    }

    fn type_by_id(&self, type_id: u32) -> Option<&BtfType> {
        if type_id == 0 {
            return None;
        }
        self.types
            .get(usize::try_from(type_id).ok()?.checked_sub(1)?)
    }

    fn valid_type_id(&self, type_id: u32) -> bool {
        type_id == 0 || usize::try_from(type_id).is_ok_and(|id| id <= self.types.len())
    }

    fn validate_references(&self) -> bool {
        self.types.iter().all(|btf_type| {
            let valid_name = self.string(btf_type.name_offset).is_some();
            if !valid_name {
                return false;
            }
            let valid_base_reference = match btf_type.kind {
                BTF_KIND_PTR | BTF_KIND_TYPEDEF | BTF_KIND_VOLATILE | BTF_KIND_CONST
                | BTF_KIND_RESTRICT | BTF_KIND_FUNC | BTF_KIND_FUNC_PROTO | BTF_KIND_VAR
                | BTF_KIND_DECL_TAG | BTF_KIND_TYPE_TAG => {
                    self.valid_type_id(btf_type.size_or_type)
                }
                _ => true,
            };
            if !valid_base_reference {
                return false;
            }
            match btf_type.kind {
                BTF_KIND_ARRAY => {
                    let Some(element_type) =
                        bytes::read_u32(self.data, btf_type.payload_offset).ok()
                    else {
                        return false;
                    };
                    let Some(index_type) =
                        bytes::read_u32(self.data, btf_type.payload_offset + 4).ok()
                    else {
                        return false;
                    };
                    self.valid_type_id(element_type) && self.valid_type_id(index_type)
                }
                BTF_KIND_STRUCT | BTF_KIND_UNION => (0..usize::from(btf_type.vlen)).all(|index| {
                    let offset = btf_type.payload_offset + index * 12;
                    bytes::read_u32(self.data, offset)
                        .ok()
                        .is_some_and(|name| self.string(name).is_some())
                        && bytes::read_u32(self.data, offset + 4)
                            .ok()
                            .is_some_and(|type_id| self.valid_type_id(type_id))
                }),
                BTF_KIND_ENUM => (0..usize::from(btf_type.vlen)).all(|index| {
                    bytes::read_u32(self.data, btf_type.payload_offset + index * 8)
                        .ok()
                        .is_some_and(|name| self.string(name).is_some())
                }),
                BTF_KIND_FUNC => self
                    .type_by_id(btf_type.size_or_type)
                    .is_some_and(|prototype| prototype.kind == BTF_KIND_FUNC_PROTO),
                BTF_KIND_FUNC_PROTO => (0..usize::from(btf_type.vlen)).all(|index| {
                    let offset = btf_type.payload_offset + index * 8;
                    bytes::read_u32(self.data, offset)
                        .ok()
                        .is_some_and(|name| self.string(name).is_some())
                        && bytes::read_u32(self.data, offset + 4)
                            .ok()
                            .is_some_and(|type_id| self.valid_type_id(type_id))
                }),
                BTF_KIND_DATASEC => (0..usize::from(btf_type.vlen)).all(|index| {
                    bytes::read_u32(self.data, btf_type.payload_offset + index * 12)
                        .ok()
                        .and_then(|type_id| self.type_by_id(type_id))
                        .is_some_and(|variable| variable.kind == BTF_KIND_VAR)
                }),
                BTF_KIND_ENUM64 => (0..usize::from(btf_type.vlen)).all(|index| {
                    bytes::read_u32(self.data, btf_type.payload_offset + index * 12)
                        .ok()
                        .is_some_and(|name| self.string(name).is_some())
                }),
                _ => true,
            }
        })
    }

    fn strip_modifiers(&self, mut type_id: u32) -> Option<u32> {
        for _ in 0..self.types.len() {
            let Some(btf_type) = self.type_by_id(type_id) else {
                return (type_id == 0).then_some(0);
            };
            if matches!(
                btf_type.kind,
                BTF_KIND_TYPEDEF
                    | BTF_KIND_VOLATILE
                    | BTF_KIND_CONST
                    | BTF_KIND_RESTRICT
                    | BTF_KIND_TYPE_TAG
            ) {
                type_id = btf_type.size_or_type;
            } else {
                return Some(type_id);
            }
        }
        None
    }

    fn type_size(&self, type_id: u32, pointer_size: u64) -> Option<u64> {
        self.type_size_inner(type_id, pointer_size, 0)
    }

    fn type_size_inner(&self, type_id: u32, pointer_size: u64, depth: usize) -> Option<u64> {
        if depth > 64 {
            return None;
        }
        let type_id = self.strip_modifiers(type_id)?;
        let btf_type = self.type_by_id(type_id)?;
        match btf_type.kind {
            BTF_KIND_INT | BTF_KIND_STRUCT | BTF_KIND_UNION | BTF_KIND_ENUM | BTF_KIND_FLOAT
            | BTF_KIND_ENUM64 => Some(u64::from(btf_type.size_or_type)),
            BTF_KIND_PTR => Some(pointer_size),
            BTF_KIND_ARRAY => {
                let element_type = bytes::read_u32(self.data, btf_type.payload_offset).ok()?;
                let count = bytes::read_u32(self.data, btf_type.payload_offset + 8).ok()?;
                self.type_size_inner(element_type, pointer_size, depth + 1)?
                    .checked_mul(u64::from(count))
            }
            _ => None,
        }
    }

    fn points_to_named_struct(&self, type_id: u32, expected_name: &str) -> bool {
        let Some(type_id) = self.strip_modifiers(type_id) else {
            return false;
        };
        let Some(pointer) = self.type_by_id(type_id) else {
            return false;
        };
        if pointer.kind != BTF_KIND_PTR {
            return false;
        }
        let Some(pointee_id) = self.strip_modifiers(pointer.size_or_type) else {
            return false;
        };
        self.type_by_id(pointee_id).is_some_and(|pointee| {
            pointee.kind == BTF_KIND_STRUCT
                && self.string(pointee.name_offset) == Some(expected_name)
        })
    }

    fn member_offset(&self, structure: &BtfType, member_index: usize) -> Option<u64> {
        let raw =
            bytes::read_u32(self.data, structure.payload_offset + member_index * 12 + 8).ok()?;
        if structure.kind_flag && raw >> 24 != 0 {
            return None;
        }
        let bit_offset = if structure.kind_flag {
            raw & 0x00ff_ffff
        } else {
            raw
        };
        bit_offset
            .is_multiple_of(8)
            .then_some(u64::from(bit_offset / 8))
    }

    fn load_info_layout(&self, pointer_size: u64) -> Result<Option<LoadInfoLayout>> {
        let mut named_structs = 0usize;
        let mut layouts = BTreeSet::new();
        for structure in self.types.iter().filter(|btf_type| {
            btf_type.kind == BTF_KIND_STRUCT
                && self.string(btf_type.name_offset) == Some("load_info")
        }) {
            named_structs += 1;
            let mut hdr = None;
            let mut len = None;
            for index in 0..usize::from(structure.vlen) {
                let member_offset = structure.payload_offset + index * 12;
                let Ok(name_offset) = bytes::read_u32(self.data, member_offset) else {
                    continue;
                };
                let Some(name) = self.string(name_offset) else {
                    continue;
                };
                if !matches!(name, "hdr" | "len") {
                    continue;
                }
                let member_type = bytes::read_u32(self.data, member_offset + 4)
                    .ok()
                    .ok_or_else(|| anyhow::anyhow!("BTF load_info member type is truncated"))?;
                ensure!(
                    self.type_size(member_type, pointer_size) == Some(pointer_size),
                    "BTF struct load_info.{name} does not match {pointer_size}-byte pointer size"
                );
                let offset = self.member_offset(structure, index).ok_or_else(|| {
                    anyhow::anyhow!("BTF struct load_info.{name} is not byte-aligned")
                })?;
                if name == "hdr" {
                    hdr = Some(offset);
                } else {
                    len = Some(offset);
                }
            }
            let Some((hdr_offset, len_offset)) = hdr.zip(len) else {
                continue;
            };
            let structure_size = u64::from(structure.size_or_type);
            let hdr_end = hdr_offset.checked_add(pointer_size);
            let len_end = len_offset.checked_add(pointer_size);
            ensure!(
                hdr_end.is_some_and(|end| end <= structure_size)
                    && len_end.is_some_and(|end| end <= structure_size),
                "BTF struct load_info fields exceed the structure size"
            );
            layouts.insert(LoadInfoLayout {
                structure_size,
                hdr_offset,
                len_offset,
            });
        }
        if named_structs == 0 {
            return Ok(None);
        }
        ensure!(
            !layouts.is_empty(),
            "BTF contains struct load_info without usable hdr/len members"
        );
        ensure!(
            layouts.len() == 1,
            "BTF contains conflicting struct load_info layouts"
        );
        Ok(layouts.into_iter().next())
    }

    fn validate_function_abis(&self, expected_arities: &[(&str, u16)]) -> Result<()> {
        for &(name, expected_arity) in expected_arities {
            for function in self.types.iter().filter(|btf_type| {
                btf_type.kind == BTF_KIND_FUNC && self.string(btf_type.name_offset) == Some(name)
            }) {
                let prototype = self
                    .type_by_id(function.size_or_type)
                    .ok_or_else(|| anyhow::anyhow!("BTF function {name} has no prototype"))?;
                ensure!(
                    prototype.kind == BTF_KIND_FUNC_PROTO && prototype.vlen == expected_arity,
                    "BTF function {name} has {} parameters; expected {expected_arity}",
                    prototype.vlen
                );
                if name == "load_module" {
                    let first_parameter = bytes::read_u32(self.data, prototype.payload_offset + 4)
                        .ok()
                        .ok_or_else(|| anyhow::anyhow!("BTF load_module prototype is truncated"))?;
                    ensure!(
                        self.points_to_named_struct(first_parameter, "load_info"),
                        "BTF load_module first parameter is not struct load_info *"
                    );
                }
            }
        }
        Ok(())
    }

    #[cfg(any(test, feature = "arch-x86_64"))]
    fn collect_struct_fields(
        &self,
        structure: &BtfType,
        base_offset: u64,
        pointer_size: u64,
        requested: &[&str],
        depth: usize,
        out: &mut BTreeMap<String, BtfStructField>,
    ) {
        if depth > 8 {
            return;
        }
        for index in 0..usize::from(structure.vlen) {
            let member_offset = structure.payload_offset + index * 12;
            let Ok(name_offset) = bytes::read_u32(self.data, member_offset) else {
                continue;
            };
            let Ok(member_type) = bytes::read_u32(self.data, member_offset + 4) else {
                continue;
            };
            let Some(rel_offset) = self.member_offset(structure, index) else {
                continue;
            };
            let Some(abs_offset) = base_offset.checked_add(rel_offset) else {
                continue;
            };
            let Some(name) = self.string(name_offset) else {
                continue;
            };
            if name.is_empty() {
                if let Some(stripped) = self.strip_modifiers(member_type)
                    && let Some(inner) = self.type_by_id(stripped)
                    && matches!(inner.kind, BTF_KIND_STRUCT | BTF_KIND_UNION)
                {
                    self.collect_struct_fields(
                        inner,
                        abs_offset,
                        pointer_size,
                        requested,
                        depth + 1,
                        out,
                    );
                }
                continue;
            }
            if requested.contains(&name) {
                out.entry(name.to_owned())
                    .or_insert_with(|| BtfStructField {
                        offset: abs_offset,
                        size: self.type_size(member_type, pointer_size),
                    });
            }
        }
    }

    #[cfg(any(test, feature = "arch-x86_64"))]
    fn struct_layout_for_indices(
        &self,
        indices: &[usize],
        fields: &[&str],
        pointer_size: u64,
    ) -> Option<BtfStructLayout> {
        let mut layouts = BTreeSet::new();
        for &index in indices {
            let Some(structure) = self.types.get(index) else {
                continue;
            };
            let structure_size = u64::from(structure.size_or_type);
            let mut collected = BTreeMap::new();
            self.collect_struct_fields(structure, 0, pointer_size, fields, 0, &mut collected);
            if !fields.iter().all(|field| {
                collected.get(*field).is_some_and(|info| {
                    info.size.is_none_or(|sz| {
                        info.offset
                            .checked_add(sz)
                            .is_some_and(|e| e <= structure_size)
                    })
                })
            }) {
                continue;
            }
            layouts.insert(BtfStructLayout {
                size: structure_size,
                fields: collected,
            });
        }
        (layouts.len() == 1).then(|| layouts.into_iter().next().expect("checked len"))
    }
}

pub fn find_btf_candidates(image: &[u8]) -> Vec<BtfCandidate<'_>> {
    let mut candidates = Vec::new();
    let mut search_from = 0usize;
    while search_from <= image.len().saturating_sub(BTF_MAGIC_BYTES.len()) {
        let Some(relative) = image[search_from..]
            .windows(BTF_MAGIC_BYTES.len())
            .position(|window| window == BTF_MAGIC_BYTES)
        else {
            break;
        };
        let file_offset = search_from + relative;
        if let Some(candidate) = BtfCandidate::parse(image, file_offset) {
            candidates.push(candidate);
        }
        search_from = file_offset.saturating_add(1);
    }
    candidates
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Strings {
        data: Vec<u8>,
    }

    impl Strings {
        fn new() -> Self {
            Self { data: vec![0] }
        }

        fn add(&mut self, value: &str) -> u32 {
            let offset = u32::try_from(self.data.len()).unwrap();
            self.data.extend_from_slice(value.as_bytes());
            self.data.push(0);
            offset
        }
    }

    fn push_u32(output: &mut Vec<u8>, value: u32) {
        output.extend_from_slice(&value.to_le_bytes());
    }

    fn push_type(output: &mut Vec<u8>, name: u32, kind: u8, vlen: u16, size_or_type: u32) {
        push_u32(output, name);
        push_u32(output, (u32::from(kind) << 24) | u32::from(vlen));
        push_u32(output, size_or_type);
    }

    fn encode_btf(types: &[u8], strings: &Strings) -> Vec<u8> {
        let mut output = Vec::new();
        output.extend_from_slice(&BTF_MAGIC.to_le_bytes());
        output.push(BTF_VERSION);
        output.push(0);
        push_u32(&mut output, BTF_HEADER_SIZE as u32);
        push_u32(&mut output, 0);
        push_u32(&mut output, u32::try_from(types.len()).unwrap());
        push_u32(&mut output, u32::try_from(types.len()).unwrap());
        push_u32(&mut output, u32::try_from(strings.data.len()).unwrap());
        output.extend_from_slice(types);
        output.extend_from_slice(&strings.data);
        output
    }

    fn build_btf(
        load_info_layouts: &[(u32, u32, u32)],
        pointer_size: u32,
        extra_funcs: &[(&str, u16)],
        load_module_arity: Option<u16>,
    ) -> Vec<u8> {
        let mut strings = Strings::new();
        let unsigned_long = strings.add("unsigned long");
        let hdr = strings.add("hdr");
        let len = strings.add("len");
        let load_info = strings.add("load_info");
        let load_module = strings.add("load_module");
        let parameter = strings.add("parameter");

        let mut types = Vec::new();
        let mut next_id = 1u32;
        push_type(&mut types, unsigned_long, BTF_KIND_INT, 0, pointer_size);
        push_u32(&mut types, pointer_size * 8);
        let ulong_id = next_id;
        next_id += 1;

        push_type(&mut types, 0, BTF_KIND_PTR, 0, ulong_id);
        let ptr_ulong_id = next_id;
        next_id += 1;

        let mut first_load_info_id = None;
        for &(size, hdr_offset, len_offset) in load_info_layouts {
            push_type(&mut types, load_info, BTF_KIND_STRUCT, 2, size);
            push_u32(&mut types, hdr);
            push_u32(&mut types, ptr_ulong_id);
            push_u32(&mut types, hdr_offset * 8);
            push_u32(&mut types, len);
            push_u32(&mut types, ulong_id);
            push_u32(&mut types, len_offset * 8);
            first_load_info_id.get_or_insert(next_id);
            next_id += 1;
        }

        if let Some(arity) = load_module_arity {
            let first_param_target = first_load_info_id.map_or(ptr_ulong_id, |load_info_id| {
                push_type(&mut types, 0, BTF_KIND_PTR, 0, load_info_id);
                let ptr_id = next_id;
                next_id += 1;
                ptr_id
            });
            let prototype_id = next_id;
            push_type(&mut types, 0, BTF_KIND_FUNC_PROTO, arity, ulong_id);
            for index in 0..arity {
                push_u32(&mut types, parameter);
                push_u32(
                    &mut types,
                    if index == 0 {
                        first_param_target
                    } else {
                        ulong_id
                    },
                );
            }
            next_id += 1;
            push_type(&mut types, load_module, BTF_KIND_FUNC, 0, prototype_id);
            next_id += 1;
        }

        for &(name, arity) in extra_funcs {
            let func_name = strings.add(name);
            let prototype_id = next_id;
            push_type(&mut types, 0, BTF_KIND_FUNC_PROTO, arity, ulong_id);
            for _ in 0..arity {
                push_u32(&mut types, parameter);
                push_u32(&mut types, ulong_id);
            }
            next_id += 1;
            push_type(&mut types, func_name, BTF_KIND_FUNC, 0, prototype_id);
            next_id += 1;
        }

        encode_btf(&types, &strings)
    }

    fn expected_arities() -> Vec<(&'static str, u16)> {
        crate::kernel::contract::COMMON_SYMBOLS
            .iter()
            .flat_map(|spec| spec.expected_arities.iter().copied())
            .collect()
    }

    fn recover_single_btf(image: &[u8]) -> Result<KernelBtf> {
        recover_single_btf_with_ptr_size(image, 8)
    }

    fn recover_single_btf_with_ptr_size(image: &[u8], pointer_size: u64) -> Result<KernelBtf> {
        let candidates = find_btf_candidates(image);
        assert_eq!(candidates.len(), 1);
        candidates[0].to_kernel_btf(pointer_size, &expected_arities())
    }

    #[test]
    fn recovers_load_info_layout() {
        let blob = build_btf(&[(136, 16, 24)], 8, &[], Some(3));
        let mut image = vec![0xaa; 32];
        image.extend_from_slice(&blob);
        let btf = recover_single_btf(&image).unwrap();
        assert_eq!(btf.file_offset, 32);
        assert_eq!(btf.size, blob.len());
        assert_eq!(
            btf.load_info,
            Some(LoadInfoLayout {
                structure_size: 136,
                hdr_offset: 16,
                len_offset: 24,
            })
        );
    }

    #[test]
    fn recovers_load_info_with_parameterized_pointer_size() {
        let blob = build_btf(&[(68, 8, 12)], 4, &[], Some(3));
        let btf = recover_single_btf_with_ptr_size(&blob, 4).unwrap();
        assert_eq!(
            btf.load_info,
            Some(LoadInfoLayout {
                structure_size: 68,
                hdr_offset: 8,
                len_offset: 12,
            })
        );
        assert!(recover_single_btf_with_ptr_size(&blob, 8).is_err());
    }

    #[test]
    fn ignores_false_magic_before_valid_btf() {
        let mut image = BTF_MAGIC_BYTES.to_vec();
        image.extend_from_slice(&[0; 20]);
        image.extend_from_slice(&build_btf(&[(136, 16, 24)], 8, &[], Some(3)));
        assert_eq!(find_btf_candidates(&image).len(), 1);
    }

    #[test]
    fn returns_multiple_valid_btf_candidates() {
        let blob = build_btf(&[(136, 16, 24)], 8, &[], Some(3));
        let mut image = blob.clone();
        image.extend_from_slice(&blob);
        let candidates = find_btf_candidates(&image);
        assert_eq!(candidates.len(), 2);
        assert_eq!(candidates[0].file_offset(), 0);
        assert_eq!(candidates[1].file_offset(), blob.len());
    }

    #[test]
    fn malformed_btf_is_treated_as_unavailable() {
        assert!(find_btf_candidates(BTF_MAGIC_BYTES).is_empty());
    }

    #[test]
    fn rejects_conflicting_load_info_layouts() {
        let blob = build_btf(&[(136, 16, 24), (152, 24, 32)], 8, &[], Some(3));
        assert!(
            recover_single_btf(&blob)
                .unwrap_err()
                .to_string()
                .contains("conflicting struct load_info layouts")
        );
    }

    #[test]
    fn validates_all_expected_function_abis() {
        let valid = build_btf(
            &[(136, 16, 24)],
            8,
            &[
                ("vmalloc", 1),
                ("vmalloc_noprof", 1),
                ("memcpy", 3),
                ("kstrdup", 2),
                ("strndup_user", 2),
                ("memblock_reserve", 2),
                ("__memblock_reserve", 4),
            ],
            Some(3),
        );
        assert!(recover_single_btf(&valid).is_ok());

        let bad_vmalloc = build_btf(&[(136, 16, 24)], 8, &[("vmalloc", 2)], Some(3));
        assert!(
            recover_single_btf(&bad_vmalloc)
                .unwrap_err()
                .to_string()
                .contains("vmalloc has 2 parameters")
        );

        let bad_memblock = build_btf(&[(136, 16, 24)], 8, &[("memblock_reserve", 1)], Some(3));
        assert!(
            recover_single_btf(&bad_memblock)
                .unwrap_err()
                .to_string()
                .contains("memblock_reserve has 1 parameters")
        );

        let bad_renamed_memblock =
            build_btf(&[(136, 16, 24)], 8, &[("__memblock_reserve", 2)], Some(3));
        assert!(
            recover_single_btf(&bad_renamed_memblock)
                .unwrap_err()
                .to_string()
                .contains("__memblock_reserve has 2 parameters")
        );

        let bad_load_module_param = build_btf(&[], 8, &[], Some(3));
        assert!(
            recover_single_btf(&bad_load_module_param)
                .unwrap_err()
                .to_string()
                .contains("load_module first parameter is not struct load_info *")
        );
    }

    #[test]
    fn rejects_incompatible_load_module_arity() {
        let blob = build_btf(&[(136, 16, 24)], 8, &[], Some(2));
        assert!(
            recover_single_btf(&blob)
                .unwrap_err()
                .to_string()
                .contains("load_module has 2 parameters")
        );
    }

    #[test]
    fn missing_abi_records_use_callers_fallback() {
        let blob = build_btf(&[], 8, &[], None);
        let btf = recover_single_btf(&blob).unwrap();
        assert_eq!(btf.load_info, None);
    }

    #[test]
    fn queries_arbitrary_struct_layouts_with_embedded_anonymous_union() {
        let mut strings = Strings::new();
        let s32_name = strings.add("s32");
        let u8_name = strings.add("u8");
        let alt_name = strings.add("alt_instr");
        let instr_name = strings.add("instr_offset");
        let instrlen_name = strings.add("instrlen");
        let replen_name = strings.add("replacementlen");

        let mut types = Vec::new();
        // Type 1: s32 (4 bytes)
        push_type(&mut types, s32_name, BTF_KIND_INT, 0, 4);
        push_u32(&mut types, (BTF_INT_SIGNED << 24) | 32);
        // Type 2: u8 (1 byte)
        push_type(&mut types, u8_name, BTF_KIND_INT, 0, 1);
        push_u32(&mut types, 8);
        // Type 3: anonymous union containing instr_offset at +0
        push_type(&mut types, 0, BTF_KIND_UNION, 1, 4);
        push_u32(&mut types, instr_name);
        push_u32(&mut types, 1);
        push_u32(&mut types, 0);
        // Type 4: struct alt_instr (14 bytes) embedding anon union at +4
        push_type(&mut types, alt_name, BTF_KIND_STRUCT, 3, 14);
        push_u32(&mut types, 0);
        push_u32(&mut types, 3);
        push_u32(&mut types, 4 * 8);
        push_u32(&mut types, instrlen_name);
        push_u32(&mut types, 2);
        push_u32(&mut types, 12 * 8);
        push_u32(&mut types, replen_name);
        push_u32(&mut types, 2);
        push_u32(&mut types, 13 * 8);

        let blob = encode_btf(&types, &strings);
        let btf = recover_single_btf(&blob).unwrap();
        let layout = btf
            .struct_layout("alt_instr", &["instr_offset", "instrlen", "replacementlen"])
            .expect("alt_instr layout");
        assert_eq!(layout.size, 14);
        assert_eq!(layout.fields["instr_offset"].offset, 4);
        assert_eq!(layout.fields["instr_offset"].size, Some(4));
        assert_eq!(layout.fields["instrlen"].offset, 12);
        assert_eq!(layout.fields["replacementlen"].offset, 13);
        assert!(btf.struct_layout("alt_instr", &["missing"]).is_none());
        assert!(btf.struct_layout("nonexistent", &["a"]).is_none());

        // Manual KernelBtf construction lazily populates the index cache and
        // serves subsequent queries identically.
        let manual = KernelBtf {
            file_offset: 0,
            size: blob.len(),
            type_count: 4,
            pointer_size: 8,
            blob,
            ..Default::default()
        };
        let first = manual.struct_layout("alt_instr", &["instrlen"]).unwrap();
        let second = manual
            .struct_layout("alt_instr", &["replacementlen"])
            .unwrap();
        assert_eq!(first.fields["instrlen"].offset, 12);
        assert_eq!(second.fields["replacementlen"].offset, 13);
    }
}
