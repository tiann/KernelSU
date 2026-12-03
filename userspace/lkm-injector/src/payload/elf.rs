//!
//! ELF64 constants, section/symbol access, module export/modversions parsing,
//! and module relocation fixups.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use anyhow::{Context, Result, ensure};

use crate::bytes::{get_slice, read_c_string, read_i64, read_u16, read_u32, read_u64};
use crate::kernel::symbols::SymbolMap;

#[cfg(feature = "arch-x86_64")]
pub const R_X86_64_64: u32 = 1;
#[cfg(feature = "arch-x86_64")]
pub const R_X86_64_PC32: u32 = 2;
#[cfg(feature = "arch-x86_64")]
pub const R_X86_64_PLT32: u32 = 4;
#[cfg(feature = "arch-x86_64")]
pub const R_X86_64_32: u32 = 10;
#[cfg(feature = "arch-x86_64")]
pub const R_X86_64_32S: u32 = 11;
#[cfg(feature = "arch-x86_64")]
pub const R_X86_64_PC64: u32 = 24;

pub const ET_REL: u16 = 1;
pub const SHT_PROGBITS: u32 = 1;
pub const SHT_SYMTAB: u32 = 2;
pub const SHT_STRTAB: u32 = 3;
pub const SHT_RELA: u32 = 4;
pub const SHT_NOTE: u32 = 7;
pub const SHT_NOBITS: u32 = 8;
pub const SHT_REL: u32 = 9;
pub const SHF_WRITE: u64 = 1;
pub const SHF_ALLOC: u64 = 2;
pub const SHF_EXECINSTR: u64 = 4;
pub const SHN_UNDEF: u16 = 0;
pub const SHN_ABS: u16 = 0xfff1;
pub const STT_SECTION: u8 = 3;
#[cfg(feature = "arch-arm64")]
pub const R_AARCH64_ABS64: u32 = 257;
#[cfg(feature = "arch-arm64")]
pub const R_AARCH64_ABS32: u32 = 258;
#[cfg(feature = "arch-arm64")]
pub const R_AARCH64_JUMP26: u32 = 282;
#[cfg(feature = "arch-arm64")]
pub const R_AARCH64_CALL26: u32 = 283;
#[cfg(feature = "arch-arm64")]
pub const R_AARCH64_ADR_PREL_PG_HI21: u32 = 275;
#[cfg(feature = "arch-arm64")]
pub const R_AARCH64_ADD_ABS_LO12_NC: u32 = 277;
pub const ELF64_SECTION_SIZE: usize = 64;
pub const ELF64_SYMBOL_SIZE: usize = 24;
pub const ELF64_RELA_SIZE: usize = 24;
pub const ELF64_REL_SIZE: usize = 16;
const MODVERSION_ENTRY_SIZE: usize = 64;

/// Symbols exported by one module: `symbol_name -> Option<crc>`.
pub type ModuleExports = BTreeMap<String, Option<u32>>;

/// Accumulated exports from preceding modules in the load chain:
/// `symbol_name -> (exporter_module_label, Option<crc>)`.
pub type ExportedSymbolMap = BTreeMap<String, (String, Option<u32>)>;

#[derive(Debug)]
pub struct Fixup {
    pub symbol_file_offset: usize,
    pub kernel_offset: u64,
}

#[derive(Debug, Default)]
pub struct ModuleFixupAnalysis {
    pub fixups: Vec<Fixup>,
    pub unresolved: Vec<String>,
    /// `(symbol_name, exporter_label)` pairs satisfied by an earlier module.
    pub chained_symbols: Vec<(String, String)>,
}

#[derive(Clone)]
struct ElfSection {
    name: String,
    section_type: u32,
    offset: usize,
    size: usize,
    link: usize,
    info: usize,
    entry_size: usize,
}

struct ElfSymbol {
    file_offset: usize,
    name: String,
    info: u8,
    section_index: u16,
    value: u64,
}

fn parse_elf_sections(module: &[u8], expected_machine: Option<u16>) -> Result<Vec<ElfSection>> {
    ensure!(
        module.len() >= 64 && module.starts_with(b"\x7fELF"),
        "module is not an ELF file"
    );
    ensure!(
        module[4] == 2 && module[5] == 1,
        "module must be little-endian ELF64"
    );
    ensure!(
        read_u16(module, 16)? == ET_REL,
        "module must be an ET_REL object"
    );
    if let Some(machine) = expected_machine {
        ensure!(
            read_u16(module, 18)? == machine,
            "module must be a {} ET_REL object",
            crate::types::arch_label(machine)
        );
    }

    let section_offset = usize::try_from(read_u64(module, 40)?)
        .context("ELF section offset does not fit this host")?;
    let section_entry_size = usize::from(read_u16(module, 58)?);
    let section_count = usize::from(read_u16(module, 60)?);
    let shstrndx = usize::from(read_u16(module, 62)?);
    ensure!(
        section_count > 0 && section_entry_size >= ELF64_SECTION_SIZE,
        "extended or malformed ELF section tables are unsupported"
    );
    let section_end = section_offset
        .checked_add(
            section_entry_size
                .checked_mul(section_count)
                .context("ELF section table size overflow")?,
        )
        .context("ELF section table offset overflow")?;
    ensure!(
        section_offset <= module.len() && section_end <= module.len(),
        "ELF section table is outside the module"
    );
    ensure!(
        shstrndx < section_count,
        "ELF section name table index is out of range"
    );

    let shstr_hdr = section_offset + shstrndx * section_entry_size;
    let shstr_off = usize::try_from(read_u64(module, shstr_hdr + 24)?)
        .context("ELF shstrtab offset does not fit this host")?;
    let shstr_size = usize::try_from(read_u64(module, shstr_hdr + 32)?)
        .context("ELF shstrtab size does not fit this host")?;
    let shstr =
        get_slice(module, shstr_off, shstr_size).context("ELF shstrtab is outside the module")?;

    let mut sections = Vec::with_capacity(section_count);
    for index in 0..section_count {
        let offset = section_offset + index * section_entry_size;
        let name_off = usize::try_from(read_u32(module, offset)?)?;
        let name = read_elf_string(shstr, name_off).unwrap_or("").to_owned();
        let data_offset = usize::try_from(read_u64(module, offset + 24)?)
            .context("ELF section data offset does not fit this host")?;
        let size = usize::try_from(read_u64(module, offset + 32)?)
            .context("ELF section size does not fit this host")?;
        sections.push(ElfSection {
            name,
            section_type: read_u32(module, offset + 4)?,
            offset: data_offset,
            size,
            link: usize::try_from(read_u32(module, offset + 40)?)?,
            info: usize::try_from(read_u32(module, offset + 44)?)?,
            entry_size: usize::try_from(read_u64(module, offset + 56)?)
                .context("ELF section entry size does not fit this host")?,
        });
    }
    Ok(sections)
}

fn parse_symtab(module: &[u8], sections: &[ElfSection]) -> Result<Vec<ElfSymbol>> {
    let Some(symtab) = sections.iter().find(|s| s.section_type == SHT_SYMTAB) else {
        return Ok(Vec::new());
    };
    ensure!(
        symtab.entry_size >= ELF64_SYMBOL_SIZE && symtab.size % symtab.entry_size == 0,
        "malformed ELF symbol table"
    );
    let strings_section = sections
        .get(symtab.link)
        .context("ELF symbol table has an invalid string table")?;
    let strings = get_slice(module, strings_section.offset, strings_section.size)
        .context("ELF string table is outside the module")?;

    let count = symtab.size / symtab.entry_size;
    let mut symbols = Vec::with_capacity(count);
    for index in 0..count {
        let file_offset = symtab
            .offset
            .checked_add(index * symtab.entry_size)
            .context("ELF symbol offset overflow")?;
        let raw = get_slice(module, file_offset, ELF64_SYMBOL_SIZE)
            .context("ELF symbol is outside the module")?;
        let name_offset = usize::try_from(read_u32(raw, 0)?)?;
        let name = read_c_string(strings, name_offset).unwrap_or_default();
        symbols.push(ElfSymbol {
            file_offset,
            name,
            info: raw[4],
            section_index: read_u16(raw, 6)?,
            value: read_u64(raw, 8)?,
        });
    }
    Ok(symbols)
}

#[derive(Clone)]
struct RelocEntry {
    offset: usize,
    sym_index: usize,
    addend: i64,
}

fn parse_relocs(module: &[u8], section: &ElfSection) -> Result<Vec<RelocEntry>> {
    let stride = match section.section_type {
        SHT_RELA => ELF64_RELA_SIZE,
        SHT_REL => ELF64_REL_SIZE,
        _ => return Ok(Vec::new()),
    };
    let entry_size = if section.entry_size == 0 {
        stride
    } else {
        section.entry_size
    };
    ensure!(
        entry_size >= stride && section.size.is_multiple_of(entry_size),
        "malformed ELF relocation section {}",
        section.name
    );
    let data = get_slice(module, section.offset, section.size)
        .context("ELF relocation section is outside the module")?;
    let count = section.size / entry_size;
    let mut out = Vec::with_capacity(count);
    for index in 0..count {
        let base = index * entry_size;
        let r_offset = usize::try_from(read_u64(data, base)?)?;
        let r_info = read_u64(data, base + 8)?;
        let sym_index = usize::try_from(r_info >> 32)?;
        let addend = if section.section_type == SHT_RELA {
            read_i64(data, base + 16)?
        } else {
            0
        };
        out.push(RelocEntry {
            offset: r_offset,
            sym_index,
            addend,
        });
    }
    out.sort_by_key(|entry| entry.offset);
    Ok(out)
}

fn is_ksymtab_strings_target(sym: &ElfSymbol, strings_shndx: Option<usize>) -> bool {
    sym.name == "__ksymtab_strings"
        || strings_shndx.is_some_and(|idx| {
            usize::from(sym.section_index) == idx && (sym.info & 0xf) == STT_SECTION
        })
}

fn is_kstrtab_symbol(sym: &ElfSymbol) -> bool {
    sym.name.starts_with("__kstrtab_")
}

fn is_namespace_reloc_target(sym: &ElfSymbol) -> bool {
    sym.name.starts_with("__kstrtabns_")
}

fn read_ksymtab_string(strings_data: &[u8], sym: &ElfSymbol, addend: i64) -> Option<String> {
    let base = i128::from(sym.value).checked_add(i128::from(addend))?;
    let offset = usize::try_from(base).ok()?;
    read_c_string(strings_data, offset).filter(|s| !s.is_empty())
}

fn deduce_ksymtab_stride(
    ksymtab_size: usize,
    kcrctab_len: Option<usize>,
    relocs: &[RelocEntry],
    symbols: &[ElfSymbol],
    strings_shndx: Option<usize>,
) -> Option<usize> {
    if ksymtab_size == 0 {
        return None;
    }
    if let Some(crc_bytes) = kcrctab_len
        && crc_bytes > 0
        && crc_bytes.is_multiple_of(4)
    {
        let count = crc_bytes / 4;
        if ksymtab_size.is_multiple_of(count) {
            let stride = ksymtab_size / count;
            if stride >= 8 {
                return Some(stride);
            }
        }
    }
    // Collect offsets of value-slot relocations (excluding name/namespace string relocs).
    let mut value_offsets = Vec::new();
    for rel in relocs {
        let Some(sym) = symbols.get(rel.sym_index) else {
            continue;
        };
        if is_ksymtab_strings_target(sym, strings_shndx)
            || is_kstrtab_symbol(sym)
            || is_namespace_reloc_target(sym)
        {
            continue;
        }
        value_offsets.push(rel.offset);
    }
    if value_offsets.len() >= 2 {
        let diff = value_offsets[1].saturating_sub(value_offsets[0]);
        if diff >= 8 && ksymtab_size.is_multiple_of(diff) {
            return Some(diff);
        }
    }
    Some(ksymtab_size)
}

/// Extract symbols exported by a kernel module via `EXPORT_SYMBOL` /
/// `EXPORT_SYMBOL_GPL` (supporting `.rela__ksymtab*` + `__kcrctab*`, as well
/// as `__ksymtab_*` / `__kstrtab_*` / `__crc_*` symbol table entries).
#[cfg(test)]
pub fn extract_module_exports(elf: &[u8], machine: u16) -> Result<ModuleExports> {
    let sections = parse_elf_sections(elf, Some(machine))?;
    let symbols = parse_symtab(elf, &sections)?;
    extract_module_exports_from_parsed(elf, &sections, &symbols)
}

fn extract_module_exports_from_parsed(
    elf: &[u8],
    sections: &[ElfSection],
    symbols: &[ElfSymbol],
) -> Result<ModuleExports> {
    let mut crc_by_sym: BTreeMap<String, u32> = BTreeMap::new();
    for sym in symbols {
        if sym.section_index == SHN_ABS
            && let Some(name) = sym.name.strip_prefix("__crc_")
            && !name.is_empty()
        {
            crc_by_sym.insert(name.to_owned(), sym.value as u32);
        }
    }

    let strings_pair = sections
        .iter()
        .enumerate()
        .find(|(_, s)| s.name == "__ksymtab_strings" && s.section_type != SHT_NOBITS);
    let strings_shndx = strings_pair.map(|(idx, _)| idx);
    let strings_data = strings_pair
        .map(|(_, s)| get_slice(elf, s.offset, s.size))
        .transpose()?;

    let mut exports = ModuleExports::new();

    for (symtab_sec_name, crctab_sec_name) in [
        ("__ksymtab", "__kcrctab"),
        ("__ksymtab_gpl", "__kcrctab_gpl"),
        ("__ksymtab_gpl_future", "__kcrctab_gpl_future"),
    ] {
        let Some((ksymtab_idx, ksymtab_sec)) = sections
            .iter()
            .enumerate()
            .find(|(_, s)| s.name == symtab_sec_name && s.section_type != SHT_NOBITS)
        else {
            continue;
        };
        if ksymtab_sec.size == 0 {
            continue;
        }
        // Ensure the ksymtab section itself lies within the ELF file.
        let _ = get_slice(elf, ksymtab_sec.offset, ksymtab_sec.size)
            .with_context(|| format!("{symtab_sec_name} is outside the module"))?;

        let rela_section = format!(".rela{symtab_sec_name}");
        let plain_reloc_section = format!(".rel{symtab_sec_name}");
        let reloc_sec = sections.iter().find(|s| {
            (s.section_type == SHT_RELA || s.section_type == SHT_REL)
                && (s.info == ksymtab_idx
                    || s.name == rela_section
                    || s.name == plain_reloc_section)
        });
        let relocs = if let Some(sec) = reloc_sec {
            parse_relocs(elf, sec)?
        } else {
            Vec::new()
        };

        let kcrctab_data = sections
            .iter()
            .find(|s| s.name == crctab_sec_name && s.section_type != SHT_NOBITS)
            .map(|s| get_slice(elf, s.offset, s.size))
            .transpose()?;

        if let Some(stride) = deduce_ksymtab_stride(
            ksymtab_sec.size,
            kcrctab_data.map(<[u8]>::len),
            &relocs,
            symbols,
            strings_shndx,
        ) {
            // 8/12-byte PREL32 ksymtab entries place name_offset at +4 (and
            // namespace_offset at +8 in 12-byte entries); 16/24-byte pointer
            // entries place name at +8 (and namespace at +16).
            let name_rel_off = match stride {
                8 | 12 => Some(4),
                16 | 24 => Some(8),
                _ => None,
            };
            let count = ksymtab_sec.size / stride;
            for entry_idx in 0..count {
                let start = entry_idx * stride;
                let end = start + stride;
                let mut value_name: Option<String> = None;
                let mut string_name: Option<String> = None;

                for rel in relocs
                    .iter()
                    .filter(|r| r.offset >= start && r.offset < end)
                {
                    let Some(sym) = symbols.get(rel.sym_index) else {
                        continue;
                    };
                    let rel_off = rel.offset - start;
                    if rel_off == 0 {
                        if !sym.name.is_empty()
                            && (sym.info & 0xf) != STT_SECTION
                            && !is_ksymtab_strings_target(sym, strings_shndx)
                            && !is_kstrtab_symbol(sym)
                        {
                            value_name = Some(sym.name.clone());
                        }
                    } else if Some(rel_off) == name_rel_off {
                        if let Some(sdata) = strings_data
                            && is_ksymtab_strings_target(sym, strings_shndx)
                        {
                            string_name = read_ksymtab_string(sdata, sym, rel.addend);
                        } else if let Some(stripped) = sym.name.strip_prefix("__kstrtab_")
                            && !stripped.is_empty()
                        {
                            string_name = Some(stripped.to_owned());
                        }
                    }
                }

                if let Some(name) = string_name.or(value_name) {
                    let crc = kcrctab_data
                        .and_then(|data| read_u32(data, entry_idx * 4).ok())
                        .or_else(|| crc_by_sym.get(&name).copied());
                    exports.insert(name, crc);
                }
            }
        }
    }

    // Fallback / supplement: explicit `__ksymtab_<sym>` and `__kstrtab_<sym>`
    // symbol table entries.
    for sym in symbols {
        if sym.section_index == SHN_UNDEF {
            continue;
        }
        if let Some(name) = sym.name.strip_prefix("__ksymtab_") {
            if matches!(name, "" | "strings" | "gpl" | "gpl_future") {
                continue;
            }
            exports
                .entry(name.to_owned())
                .or_insert_with(|| crc_by_sym.get(name).copied());
        } else if let Some(name) = sym.name.strip_prefix("__kstrtab_") {
            if name.is_empty() {
                continue;
            }
            exports
                .entry(name.to_owned())
                .or_insert_with(|| crc_by_sym.get(name).copied());
        }
    }

    Ok(exports)
}

/// Parse the module's `__versions` section (64-byte `modversion_info` entries:
/// 8-byte little-endian `u64` CRC followed by 56-byte NUL-terminated name).
#[cfg(test)]
pub fn extract_modversions(elf: &[u8]) -> Result<BTreeMap<String, u32>> {
    let sections = parse_elf_sections(elf, None)?;
    extract_modversions_from_sections(elf, &sections)
}

fn extract_modversions_from_sections(
    elf: &[u8],
    sections: &[ElfSection],
) -> Result<BTreeMap<String, u32>> {
    let Some(section) = sections
        .iter()
        .find(|s| s.name == "__versions" && s.section_type != SHT_NOBITS)
    else {
        return Ok(BTreeMap::new());
    };
    if section.size == 0 {
        return Ok(BTreeMap::new());
    }
    ensure!(
        section.size.is_multiple_of(MODVERSION_ENTRY_SIZE),
        "__versions section size {} is not a multiple of {MODVERSION_ENTRY_SIZE}",
        section.size
    );
    let data = get_slice(elf, section.offset, section.size)
        .context("__versions section is outside the module")?;
    let mut versions = BTreeMap::new();
    for chunk in data.as_chunks::<MODVERSION_ENTRY_SIZE>().0 {
        let crc = read_u64(chunk, 0)? as u32;
        let raw_name = &chunk[8..MODVERSION_ENTRY_SIZE];
        let end = raw_name
            .iter()
            .position(|&byte| byte == 0)
            .context("unterminated symbol name in __versions")?;
        if end == 0 {
            continue;
        }
        let name = std::str::from_utf8(&raw_name[..end])
            .context("__versions symbol name is not valid UTF-8")?;
        versions.insert(name.to_owned(), crc);
    }
    Ok(versions)
}

pub fn analyze_module_exports_and_fixups(
    module: &[u8],
    symbols: &SymbolMap,
    image_base: u64,
    image_size: usize,
    machine: u16,
    prior_exports: &ExportedSymbolMap,
) -> Result<(ModuleExports, ModuleFixupAnalysis)> {
    let sections = parse_elf_sections(module, Some(machine))?;
    let symbols_list = parse_symtab(module, &sections)?;
    let exports = extract_module_exports_from_parsed(module, &sections, &symbols_list)?;
    let analysis = collect_module_fixups_from_parsed(
        module,
        &sections,
        &symbols_list,
        symbols,
        image_base,
        image_size,
        prior_exports,
    )?;
    Ok((exports, analysis))
}

#[cfg(test)]
pub fn collect_module_fixups(
    module: &[u8],
    symbols: &SymbolMap,
    image_base: u64,
    image_size: usize,
    machine: u16,
    prior_exports: &ExportedSymbolMap,
) -> Result<ModuleFixupAnalysis> {
    let sections = parse_elf_sections(module, Some(machine))?;
    let symbols_list = parse_symtab(module, &sections)?;
    collect_module_fixups_from_parsed(
        module,
        &sections,
        &symbols_list,
        symbols,
        image_base,
        image_size,
        prior_exports,
    )
}

fn collect_module_fixups_from_parsed(
    module: &[u8],
    sections: &[ElfSection],
    symbols_list: &[ElfSymbol],
    symbols: &SymbolMap,
    image_base: u64,
    image_size: usize,
    prior_exports: &ExportedSymbolMap,
) -> Result<ModuleFixupAnalysis> {
    let modversions = extract_modversions_from_sections(module, sections)?;

    let mut fixups = Vec::new();
    let mut unresolved = HashSet::new();
    let mut chained_set = BTreeSet::new();
    let mut seen_offsets = HashSet::new();

    for sym in symbols_list.iter().skip(1) {
        if sym.section_index != SHN_UNDEF || sym.name.is_empty() {
            continue;
        }
        if let Some((exporter_label, exporter_crc)) = prior_exports.get(&sym.name) {
            if let (Some(&expected_crc), Some(actual_crc)) =
                (modversions.get(&sym.name), exporter_crc)
            {
                ensure!(
                    expected_crc == *actual_crc,
                    "MODVERSIONS CRC mismatch for chained symbol '{}' from {}: expects 0x{expected_crc:08x}, exporter has 0x{actual_crc:08x}",
                    sym.name,
                    exporter_label
                );
            }
            chained_set.insert((sym.name.clone(), exporter_label.clone()));
            continue;
        }

        let Some(target) = symbols.resolve_module_symbol(&sym.name) else {
            unresolved.insert(sym.name.clone());
            continue;
        };
        let Some(kernel_offset) = target.address.checked_sub(image_base) else {
            unresolved.insert(sym.name.clone());
            continue;
        };
        if kernel_offset >= image_size as u64 {
            unresolved.insert(sym.name.clone());
            continue;
        }
        ensure!(
            u32::try_from(sym.file_offset).is_ok(),
            "module symbol offset does not fit the capsule fixup format"
        );
        if seen_offsets.insert(sym.file_offset) {
            fixups.push(Fixup {
                symbol_file_offset: sym.file_offset,
                kernel_offset,
            });
        }
    }

    let mut unresolved = unresolved.into_iter().collect::<Vec<_>>();
    unresolved.sort();
    let chained_symbols = chained_set.into_iter().collect::<Vec<_>>();
    Ok(ModuleFixupAnalysis {
        fixups,
        unresolved,
        chained_symbols,
    })
}

pub fn pack_fixups(fixups: &[Fixup]) -> Result<Vec<u8>> {
    let mut output = Vec::with_capacity(fixups.len() * 16);
    for fixup in fixups {
        output.extend_from_slice(&u32::try_from(fixup.symbol_file_offset)?.to_le_bytes());
        output.extend_from_slice(&0u32.to_le_bytes());
        output.extend_from_slice(&fixup.kernel_offset.to_le_bytes());
    }
    Ok(output)
}

pub fn read_elf_string(data: &[u8], offset: usize) -> Result<&str> {
    let tail = data
        .get(offset..)
        .with_context(|| format!("ELF string offset 0x{offset:x} is outside its table"))?;
    let end = tail
        .iter()
        .position(|byte| *byte == 0)
        .context("unterminated ELF string")?;
    std::str::from_utf8(&tail[..end]).context("ELF string is not UTF-8")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bytes::{write_u32, write_u64};
    use crate::kernel::symbols::MapSymbol;
    use crate::types::{EM_AARCH64, EM_X86_64};

    fn write_u16_at(buf: &mut [u8], off: usize, val: u16) {
        buf[off..off + 2].copy_from_slice(&val.to_le_bytes());
    }

    struct SynthSection {
        name: &'static str,
        sh_type: u32,
        data: Vec<u8>,
        link: u32,
        info: u32,
        entsize: u64,
    }

    fn build_synth_elf(machine: u16, mut user_sections: Vec<SynthSection>) -> Vec<u8> {
        let mut shstrtab = vec![0u8];
        for s in &user_sections {
            shstrtab.extend_from_slice(s.name.as_bytes());
            shstrtab.push(0);
        }
        let shstrtab_name_off = shstrtab.len();
        shstrtab.extend_from_slice(b".shstrtab\0");

        user_sections.push(SynthSection {
            name: ".shstrtab",
            sh_type: SHT_STRTAB,
            data: shstrtab.clone(),
            link: 0,
            info: 0,
            entsize: 0,
        });

        let section_count = 1 + user_sections.len();
        let mut out = vec![0u8; 64];
        out[..4].copy_from_slice(b"\x7fELF");
        out[4] = 2;
        out[5] = 1;
        out[6] = 1;
        write_u16_at(&mut out, 16, ET_REL);
        write_u16_at(&mut out, 18, machine);
        write_u32(&mut out, 20, 1).unwrap();
        write_u16_at(&mut out, 52, 64);
        write_u16_at(&mut out, 58, ELF64_SECTION_SIZE as u16);
        write_u16_at(&mut out, 60, section_count as u16);
        write_u16_at(&mut out, 62, (section_count - 1) as u16);

        let mut offsets = Vec::with_capacity(user_sections.len());
        for sec in &user_sections {
            while !out.len().is_multiple_of(8) {
                out.push(0);
            }
            offsets.push(out.len());
            out.extend_from_slice(&sec.data);
        }
        while !out.len().is_multiple_of(8) {
            out.push(0);
        }
        let sh_off = out.len();
        write_u64(&mut out, 40, sh_off as u64).unwrap();
        out.resize(sh_off + section_count * ELF64_SECTION_SIZE, 0);

        let mut name_cursor = 1usize;
        for (idx, (sec, data_off)) in user_sections.iter().zip(offsets.iter()).enumerate() {
            let hdr = sh_off + (idx + 1) * ELF64_SECTION_SIZE;
            let sh_name = if idx + 1 == section_count - 1 {
                shstrtab_name_off
            } else {
                let cur = name_cursor;
                name_cursor += sec.name.len() + 1;
                cur
            };
            write_u32(&mut out, hdr, sh_name as u32).unwrap();
            write_u32(&mut out, hdr + 4, sec.sh_type).unwrap();
            write_u64(&mut out, hdr + 24, *data_off as u64).unwrap();
            write_u64(&mut out, hdr + 32, sec.data.len() as u64).unwrap();
            write_u32(&mut out, hdr + 40, sec.link).unwrap();
            write_u32(&mut out, hdr + 44, sec.info).unwrap();
            write_u64(&mut out, hdr + 48, 8).unwrap();
            write_u64(&mut out, hdr + 56, sec.entsize).unwrap();
        }
        out
    }

    fn make_sym(strtab: &mut Vec<u8>, name: &str, info: u8, shndx: u16, value: u64) -> [u8; 24] {
        let off = strtab.len();
        strtab.extend_from_slice(name.as_bytes());
        strtab.push(0);
        let mut sym = [0u8; 24];
        write_u32(&mut sym, 0, off as u32).unwrap();
        sym[4] = info;
        write_u16_at(&mut sym, 6, shndx);
        write_u64(&mut sym, 8, value).unwrap();
        sym
    }

    fn make_rela(offset: u64, sym_idx: u32, r_type: u32, addend: i64) -> [u8; 24] {
        let mut rela = [0u8; 24];
        write_u64(&mut rela, 0, offset).unwrap();
        write_u64(&mut rela, 8, (u64::from(sym_idx) << 32) | u64::from(r_type)).unwrap();
        rela[16..24].copy_from_slice(&addend.to_le_bytes());
        rela
    }

    fn make_modversion(crc: u32, name: &str) -> [u8; 64] {
        let mut entry = [0u8; 64];
        write_u64(&mut entry, 0, u64::from(crc)).unwrap();
        entry[8..8 + name.len()].copy_from_slice(name.as_bytes());
        entry
    }

    #[test]
    fn extracts_prel32_ksymtab_exports_and_kcrctab_crcs() {
        let mut strtab = vec![0u8];
        let mut symtab = vec![0u8; 24]; // null sym #0
        // sym #1: __ksymtab_strings (SECTION of sec #1)
        symtab.extend_from_slice(&make_sym(
            &mut strtab,
            "__ksymtab_strings",
            STT_SECTION,
            1,
            0,
        ));
        // sym #2: exported_fn (defined in .text sec #5)
        symtab.extend_from_slice(&make_sym(&mut strtab, "exported_fn", 0x12, 5, 0));
        // sym #3: exported_gpl_fn (defined in .text sec #5)
        symtab.extend_from_slice(&make_sym(&mut strtab, "exported_gpl_fn", 0x12, 5, 0x10));

        let ksymtab_strings = b"exported_fn\0exported_gpl_fn\0".to_vec();
        let mut rela_ksymtab = Vec::new();
        rela_ksymtab.extend_from_slice(&make_rela(0, 2, 2, 0));
        rela_ksymtab.extend_from_slice(&make_rela(4, 1, 2, 0));

        let mut rela_ksymtab_gpl = Vec::new();
        rela_ksymtab_gpl.extend_from_slice(&make_rela(0, 3, 2, 0));
        rela_ksymtab_gpl.extend_from_slice(&make_rela(4, 1, 2, 12));

        // Sections: 1=__ksymtab_strings, 2=__ksymtab, 3=__kcrctab, 4=.rela__ksymtab,
        // 5=.text, 6=__ksymtab_gpl, 7=__kcrctab_gpl, 8=.rela__ksymtab_gpl, 9=.symtab, 10=.strtab
        let elf = build_synth_elf(
            EM_AARCH64,
            vec![
                SynthSection {
                    name: "__ksymtab_strings",
                    sh_type: SHT_PROGBITS,
                    data: ksymtab_strings,
                    link: 0,
                    info: 0,
                    entsize: 0,
                },
                SynthSection {
                    name: "__ksymtab",
                    sh_type: SHT_PROGBITS,
                    data: vec![0u8; 12],
                    link: 0,
                    info: 0,
                    entsize: 0,
                },
                SynthSection {
                    name: "__kcrctab",
                    sh_type: SHT_PROGBITS,
                    data: 0x1234_5678u32.to_le_bytes().to_vec(),
                    link: 0,
                    info: 0,
                    entsize: 0,
                },
                SynthSection {
                    name: ".rela__ksymtab",
                    sh_type: SHT_RELA,
                    data: rela_ksymtab,
                    link: 9,
                    info: 2,
                    entsize: 24,
                },
                SynthSection {
                    name: ".text",
                    sh_type: SHT_PROGBITS,
                    data: vec![0u8; 32],
                    link: 0,
                    info: 0,
                    entsize: 0,
                },
                SynthSection {
                    name: "__ksymtab_gpl",
                    sh_type: SHT_PROGBITS,
                    data: vec![0u8; 12],
                    link: 0,
                    info: 0,
                    entsize: 0,
                },
                SynthSection {
                    name: "__kcrctab_gpl",
                    sh_type: SHT_PROGBITS,
                    data: 0xdead_beefu32.to_le_bytes().to_vec(),
                    link: 0,
                    info: 0,
                    entsize: 0,
                },
                SynthSection {
                    name: ".rela__ksymtab_gpl",
                    sh_type: SHT_RELA,
                    data: rela_ksymtab_gpl,
                    link: 9,
                    info: 6,
                    entsize: 24,
                },
                SynthSection {
                    name: ".symtab",
                    sh_type: SHT_SYMTAB,
                    data: symtab,
                    link: 10,
                    info: 2,
                    entsize: 24,
                },
                SynthSection {
                    name: ".strtab",
                    sh_type: SHT_STRTAB,
                    data: strtab,
                    link: 0,
                    info: 0,
                    entsize: 0,
                },
            ],
        );

        let exports = extract_module_exports(&elf, EM_AARCH64).unwrap();
        assert_eq!(exports.get("exported_fn"), Some(&Some(0x1234_5678)));
        assert_eq!(exports.get("exported_gpl_fn"), Some(&Some(0xdead_beef)));
    }

    #[test]
    fn extracts_symtab_exports_crc_and_chained_fixups_with_modversions() {
        let mut strtab_a = vec![0u8];
        let mut symtab_a = vec![0u8; 24];
        symtab_a.extend_from_slice(&make_sym(&mut strtab_a, "__ksymtab_chain_sym", 0x10, 1, 0));
        symtab_a.extend_from_slice(&make_sym(
            &mut strtab_a,
            "__crc_chain_sym",
            0x10,
            SHN_ABS,
            0xabcd_1234,
        ));
        let mod_a = build_synth_elf(
            EM_AARCH64,
            vec![
                SynthSection {
                    name: ".text",
                    sh_type: SHT_PROGBITS,
                    data: vec![0u8; 16],
                    link: 0,
                    info: 0,
                    entsize: 0,
                },
                SynthSection {
                    name: ".symtab",
                    sh_type: SHT_SYMTAB,
                    data: symtab_a,
                    link: 3,
                    info: 1,
                    entsize: 24,
                },
                SynthSection {
                    name: ".strtab",
                    sh_type: SHT_STRTAB,
                    data: strtab_a,
                    link: 0,
                    info: 0,
                    entsize: 0,
                },
            ],
        );

        let exports_a = extract_module_exports(&mod_a, EM_AARCH64).unwrap();
        assert_eq!(exports_a.get("chain_sym"), Some(&Some(0xabcd_1234)));

        let mut prior = ExportedSymbolMap::new();
        for (name, crc) in exports_a {
            prior.insert(name, ("a_mod".to_owned(), crc));
        }

        // Build module B referencing chain_sym (via __versions) + _printk (via kernel SymbolMap)
        let build_b = |crc: u32| {
            let mut strtab_b = vec![0u8];
            let mut symtab_b = vec![0u8; 24];
            symtab_b.extend_from_slice(&make_sym(&mut strtab_b, "chain_sym", 0x10, SHN_UNDEF, 0));
            symtab_b.extend_from_slice(&make_sym(&mut strtab_b, "_printk", 0x10, SHN_UNDEF, 0));
            let mut versions = Vec::new();
            versions.extend_from_slice(&make_modversion(crc, "chain_sym"));
            versions.extend_from_slice(&make_modversion(0x1111_2222, "_printk"));
            build_synth_elf(
                EM_AARCH64,
                vec![
                    SynthSection {
                        name: "__versions",
                        sh_type: SHT_PROGBITS,
                        data: versions,
                        link: 0,
                        info: 0,
                        entsize: 0,
                    },
                    SynthSection {
                        name: ".symtab",
                        sh_type: SHT_SYMTAB,
                        data: symtab_b,
                        link: 3,
                        info: 1,
                        entsize: 24,
                    },
                    SynthSection {
                        name: ".strtab",
                        sh_type: SHT_STRTAB,
                        data: strtab_b,
                        link: 0,
                        info: 0,
                        entsize: 0,
                    },
                ],
            )
        };

        let base = 0xffff_ff80_0000_0000u64;
        let kernel_syms = SymbolMap::new(vec![MapSymbol {
            address: base + 0x100,
            name: "_printk".into(),
        }])
        .unwrap();

        let mod_b_ok = build_b(0xabcd_1234);
        let modversions = extract_modversions(&mod_b_ok).unwrap();
        assert_eq!(modversions.get("chain_sym"), Some(&0xabcd_1234));
        assert_eq!(modversions.get("_printk"), Some(&0x1111_2222));

        let analysis =
            collect_module_fixups(&mod_b_ok, &kernel_syms, base, 0x1000, EM_AARCH64, &prior)
                .unwrap();
        // Only _printk gets a fixup; chain_sym stays SHN_UNDEF.
        assert_eq!(analysis.fixups.len(), 1);
        assert_eq!(analysis.unresolved, Vec::<String>::new());
        assert_eq!(
            analysis.chained_symbols,
            vec![("chain_sym".to_owned(), "a_mod".to_owned())]
        );

        // Mismatched CRC must be rejected before packing.
        let mod_b_bad = build_b(0xdead_0000);
        let err = collect_module_fixups(&mod_b_bad, &kernel_syms, base, 0x1000, EM_AARCH64, &prior)
            .unwrap_err();
        assert!(err.to_string().contains("CRC mismatch"), "{err}");
    }

    #[test]
    fn allows_module_with_zero_undefined_symbols() {
        let strtab = vec![0u8];
        let symtab = vec![0u8; 24];
        let standalone = build_synth_elf(
            EM_AARCH64,
            vec![
                SynthSection {
                    name: ".text",
                    sh_type: SHT_PROGBITS,
                    data: vec![0u8; 16],
                    link: 0,
                    info: 0,
                    entsize: 0,
                },
                SynthSection {
                    name: ".symtab",
                    sh_type: SHT_SYMTAB,
                    data: symtab,
                    link: 3,
                    info: 1,
                    entsize: 24,
                },
                SynthSection {
                    name: ".strtab",
                    sh_type: SHT_STRTAB,
                    data: strtab,
                    link: 0,
                    info: 0,
                    entsize: 0,
                },
            ],
        );
        let base = 0xffff_ff80_0000_0000;
        let syms = SymbolMap::new(vec![MapSymbol {
            address: base + 0x100,
            name: "_text".into(),
        }])
        .unwrap();
        let analysis = collect_module_fixups(
            &standalone,
            &syms,
            base,
            0x1000,
            EM_AARCH64,
            &ExportedSymbolMap::new(),
        )
        .unwrap();
        assert!(analysis.fixups.is_empty());
        assert_eq!(analysis.unresolved, Vec::<String>::new());
    }

    #[test]
    fn extracts_prel32_export_symbol_ns_without_namespace_overwrite() {
        // 12-byte PREL32 ksymtab entry: +0 value, +4 symbol name, +8 namespace.
        let mut strtab = vec![0u8];
        let mut symtab = vec![0u8; 24];
        symtab.extend_from_slice(&make_sym(
            &mut strtab,
            "__ksymtab_strings",
            STT_SECTION,
            1,
            0,
        ));
        symtab.extend_from_slice(&make_sym(&mut strtab, "ns_exported_fn", 0x12, 5, 0));
        symtab.extend_from_slice(&make_sym(
            &mut strtab,
            "__kstrtabns_ns_exported_fn",
            0x11,
            1,
            15,
        ));

        let ksymtab_strings = b"ns_exported_fn\0MY_CUSTOM_NS\0".to_vec();
        let mut rela_ksymtab = Vec::new();
        // +0 -> sym #2 (ns_exported_fn)
        rela_ksymtab.extend_from_slice(&make_rela(0, 2, 2, 0));
        // +4 -> __ksymtab_strings + 0 ("ns_exported_fn")
        rela_ksymtab.extend_from_slice(&make_rela(4, 1, 2, 0));
        // +8 -> __ksymtab_strings + 15 ("MY_CUSTOM_NS")
        rela_ksymtab.extend_from_slice(&make_rela(8, 1, 2, 15));

        let elf = build_synth_elf(
            EM_AARCH64,
            vec![
                SynthSection {
                    name: "__ksymtab_strings",
                    sh_type: SHT_PROGBITS,
                    data: ksymtab_strings,
                    link: 0,
                    info: 0,
                    entsize: 0,
                },
                SynthSection {
                    name: "__ksymtab",
                    sh_type: SHT_PROGBITS,
                    data: vec![0u8; 12],
                    link: 0,
                    info: 0,
                    entsize: 0,
                },
                SynthSection {
                    name: "__kcrctab",
                    sh_type: SHT_PROGBITS,
                    data: 0x0bad_f00du32.to_le_bytes().to_vec(),
                    link: 0,
                    info: 0,
                    entsize: 0,
                },
                SynthSection {
                    name: ".rela__ksymtab",
                    sh_type: SHT_RELA,
                    data: rela_ksymtab,
                    link: 6,
                    info: 2,
                    entsize: 24,
                },
                SynthSection {
                    name: ".text",
                    sh_type: SHT_PROGBITS,
                    data: vec![0u8; 16],
                    link: 0,
                    info: 0,
                    entsize: 0,
                },
                SynthSection {
                    name: ".symtab",
                    sh_type: SHT_SYMTAB,
                    data: symtab,
                    link: 7,
                    info: 2,
                    entsize: 24,
                },
                SynthSection {
                    name: ".strtab",
                    sh_type: SHT_STRTAB,
                    data: strtab,
                    link: 0,
                    info: 0,
                    entsize: 0,
                },
            ],
        );

        let exports = extract_module_exports(&elf, EM_AARCH64).unwrap();
        assert_eq!(exports.get("ns_exported_fn"), Some(&Some(0x0bad_f00d)));
        assert!(!exports.contains_key("MY_CUSTOM_NS"));
    }

    #[test]
    fn extracts_pointer_export_symbol_ns_without_namespace_overwrite() {
        // 24-byte pointer ksymtab entry: +0 value, +8 symbol name, +16 namespace.
        let mut strtab = vec![0u8];
        let mut symtab = vec![0u8; 24];
        symtab.extend_from_slice(&make_sym(
            &mut strtab,
            "__ksymtab_strings",
            STT_SECTION,
            1,
            0,
        ));
        symtab.extend_from_slice(&make_sym(&mut strtab, "ptr_ns_fn", 0x12, 5, 0));

        let ksymtab_strings = b"ptr_ns_fn\0PTR_NS\0".to_vec();
        let mut rela_ksymtab = Vec::new();
        rela_ksymtab.extend_from_slice(&make_rela(0, 2, 1, 0));
        rela_ksymtab.extend_from_slice(&make_rela(8, 1, 1, 0));
        rela_ksymtab.extend_from_slice(&make_rela(16, 1, 1, 10));

        let elf = build_synth_elf(
            EM_X86_64,
            vec![
                SynthSection {
                    name: "__ksymtab_strings",
                    sh_type: SHT_PROGBITS,
                    data: ksymtab_strings,
                    link: 0,
                    info: 0,
                    entsize: 0,
                },
                SynthSection {
                    name: "__ksymtab",
                    sh_type: SHT_PROGBITS,
                    data: vec![0u8; 24],
                    link: 0,
                    info: 0,
                    entsize: 0,
                },
                SynthSection {
                    name: "__kcrctab",
                    sh_type: SHT_PROGBITS,
                    data: 0x4455_6677u32.to_le_bytes().to_vec(),
                    link: 0,
                    info: 0,
                    entsize: 0,
                },
                SynthSection {
                    name: ".rela__ksymtab",
                    sh_type: SHT_RELA,
                    data: rela_ksymtab,
                    link: 6,
                    info: 2,
                    entsize: 24,
                },
                SynthSection {
                    name: ".text",
                    sh_type: SHT_PROGBITS,
                    data: vec![0u8; 16],
                    link: 0,
                    info: 0,
                    entsize: 0,
                },
                SynthSection {
                    name: ".symtab",
                    sh_type: SHT_SYMTAB,
                    data: symtab,
                    link: 7,
                    info: 2,
                    entsize: 24,
                },
                SynthSection {
                    name: ".strtab",
                    sh_type: SHT_STRTAB,
                    data: strtab,
                    link: 0,
                    info: 0,
                    entsize: 0,
                },
            ],
        );

        let exports = extract_module_exports(&elf, EM_X86_64).unwrap();
        assert_eq!(exports.get("ptr_ns_fn"), Some(&Some(0x4455_6677)));
        assert!(!exports.contains_key("PTR_NS"));
    }
}
