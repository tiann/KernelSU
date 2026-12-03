//!
//! Links the cross-arch `bootstrap.o` into the kernel image: section layout,
//! symbol resolution against the recovered kernel symbol map, and relocation.

use std::collections::BTreeMap;

#[cfg(all(test, any(feature = "arch-arm64", feature = "arch-x86_64")))]
use std::collections::BTreeSet;

use anyhow::{Context, Result, bail, ensure};

use super::bytes::{
    checked_align_up, get_slice, get_slice_mut, read_i64, read_u16, read_u32, read_u64,
};
use super::capsule::capsule_wire_definitions;
use super::elf::{
    ELF64_RELA_SIZE, ELF64_SECTION_SIZE, ELF64_SYMBOL_SIZE, ET_REL, SHF_ALLOC, SHF_EXECINSTR,
    SHF_WRITE, SHN_ABS, SHN_UNDEF, SHT_NOBITS, SHT_PROGBITS, SHT_REL, SHT_RELA, SHT_STRTAB,
    SHT_SYMTAB, read_elf_string,
};
use super::symbols::{GkiAbi, RequiredSymbols};

#[cfg(feature = "arch-arm64")]
pub const BOOTSTRAP_ARM64_OBJECT: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/bootstrap_arm64.o"));
#[cfg(feature = "arch-x86_64")]
pub const BOOTSTRAP_X86_64_OBJECT: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/bootstrap_x86_64.o"));

// Build-time embedded bootstrap and minimal runtime ET_REL linker.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitRegion {
    Perm,
    Init,
}

#[derive(Clone, Debug)]
pub struct BootstrapSection {
    pub name: String,
    pub section_type: u32,
    pub flags: u64,
    pub offset: usize,
    pub size: usize,
    pub link: usize,
    pub info: usize,
    pub alignment: usize,
    pub entry_size: usize,
    pub output_offset: Option<usize>,
    pub split_region: Option<(SplitRegion, usize)>,
}

#[derive(Debug)]
pub struct BootstrapSymbol {
    pub name: String,
    pub value: u64,
    pub section_index: u16,
}

#[derive(Clone, Copy, Debug)]
#[allow(clippy::struct_field_names)]
#[allow(dead_code)]
pub struct BootstrapLayoutSpec {
    pub total_size: usize,
    pub perm_size: usize,
    pub init_size: usize,
}

#[derive(Debug)]
pub struct BootstrapObject<'a> {
    data: &'a [u8],
    pub sections: Vec<BootstrapSection>,
    pub symbols: Vec<BootstrapSymbol>,
    symbol_table_index: usize,
    image_size: usize,
    perm_size: usize,
    init_size: usize,
    has_split: bool,
}

#[derive(Debug)]
#[allow(dead_code)]
pub struct LinkedBootstrap {
    pub data: Vec<u8>,
    pub init_data: Option<Vec<u8>>,
    pub entry_address: u64,
    pub reserve_wrapper_address: u64,
    pub strndup_adapter_address: u64,
}

impl<'a> BootstrapObject<'a> {
    pub fn parse(data: &'a [u8], machine: u16) -> Result<Self> {
        ensure!(
            data.len() >= 64 && data.starts_with(b"\x7fELF"),
            "embedded bootstrap is not an ELF file"
        );
        ensure!(
            data[4] == 2 && data[5] == 1 && data[6] == 1,
            "embedded bootstrap must be little-endian ELF64"
        );
        ensure!(
            read_u16(data, 16)? == ET_REL && read_u16(data, 18)? == machine,
            "embedded bootstrap must be a {} ET_REL object",
            super::backend::arch_label(machine)
        );
        ensure!(read_u32(data, 20)? == 1, "unsupported ELF version");
        ensure!(
            usize::from(read_u16(data, 52)?) >= 64 && read_u16(data, 56)? == 0,
            "malformed bootstrap ELF header"
        );

        let section_offset = usize::try_from(read_u64(data, 40)?)
            .context("bootstrap section offset does not fit this host")?;
        let section_entry_size = usize::from(read_u16(data, 58)?);
        let section_count = usize::from(read_u16(data, 60)?);
        let section_names_index = usize::from(read_u16(data, 62)?);
        ensure!(
            section_count > 0
                && section_entry_size == ELF64_SECTION_SIZE
                && section_names_index < section_count,
            "extended or malformed bootstrap section tables are unsupported"
        );
        let section_table_size = section_entry_size
            .checked_mul(section_count)
            .context("bootstrap section table size overflow")?;
        ensure!(
            section_offset
                .checked_add(section_table_size)
                .is_some_and(|end| end <= data.len()),
            "bootstrap section table is outside the object"
        );

        let mut sections = Vec::with_capacity(section_count);
        let mut name_offsets = Vec::with_capacity(section_count);
        for index in 0..section_count {
            let offset = section_offset + index * section_entry_size;
            let section_type = read_u32(data, offset + 4)?;
            let data_offset = usize::try_from(read_u64(data, offset + 24)?)
                .context("bootstrap section data offset does not fit this host")?;
            let size = usize::try_from(read_u64(data, offset + 32)?)
                .context("bootstrap section size does not fit this host")?;
            let alignment = usize::try_from(read_u64(data, offset + 48)?)
                .context("bootstrap section alignment does not fit this host")?
                .max(1);
            ensure!(
                alignment.is_power_of_two(),
                "bootstrap section {index} has invalid alignment {alignment}"
            );
            if section_type != SHT_NOBITS {
                ensure!(
                    data_offset
                        .checked_add(size)
                        .is_some_and(|end| end <= data.len()),
                    "bootstrap section {index} is outside the object"
                );
            }
            name_offsets.push(usize::try_from(read_u32(data, offset)?)?);
            sections.push(BootstrapSection {
                name: String::new(),
                section_type,
                flags: read_u64(data, offset + 8)?,
                offset: data_offset,
                size,
                link: usize::try_from(read_u32(data, offset + 40)?)?,
                info: usize::try_from(read_u32(data, offset + 44)?)?,
                alignment,
                entry_size: usize::try_from(read_u64(data, offset + 56)?)
                    .context("bootstrap section entry size does not fit this host")?,
                output_offset: None,
                split_region: None,
            });
        }

        let section_names = sections
            .get(section_names_index)
            .context("invalid bootstrap section-name table")?;
        ensure!(
            section_names.section_type == SHT_STRTAB,
            "bootstrap section-name table is not a string table"
        );
        let section_name_data = get_slice(data, section_names.offset, section_names.size)?;
        for (section, name_offset) in sections.iter_mut().zip(name_offsets) {
            read_elf_string(section_name_data, name_offset)?.clone_into(&mut section.name);
        }

        let find_section = |name: &str| -> Result<Option<usize>> {
            let matches = sections
                .iter()
                .enumerate()
                .filter(|(_, section)| section.name == name)
                .map(|(index, _)| index)
                .collect::<Vec<_>>();
            ensure!(
                matches.len() <= 1,
                "bootstrap must contain at most one {name} section"
            );
            Ok(matches.first().copied())
        };
        let validate_text = |section: &BootstrapSection| -> Result<()> {
            ensure!(
                section.section_type == SHT_PROGBITS
                    && section.flags & (SHF_ALLOC | SHF_EXECINSTR) == (SHF_ALLOC | SHF_EXECINSTR)
                    && section.flags & SHF_WRITE == 0,
                "bootstrap text section {} has unsafe flags or type",
                section.name
            );
            Ok(())
        };
        // Optional: a bootstrap that logs nothing keeps every constant in the
        // literal pool and has no rodata section at all.
        let rodata_index = find_section(".rodata.ksu_bootstrap")?;
        if let Some(rodata_index) = rodata_index {
            let rodata = &sections[rodata_index];
            ensure!(
                rodata.section_type == SHT_PROGBITS
                    && rodata.flags & SHF_ALLOC != 0
                    && rodata.flags & (SHF_WRITE | SHF_EXECINSTR) == 0,
                "bootstrap rodata section has unsafe flags or type"
            );
        }

        let single_text = find_section(".text.ksu_bootstrap")?;
        let perm_text = find_section(".text.ksu_bootstrap_perm")?;
        let init_text = find_section(".text.ksu_bootstrap_init")?;

        let (image_size, perm_size, init_size, has_split) =
            if let (Some(perm_idx), Some(init_idx)) = (perm_text, init_text) {
                ensure!(
                    single_text.is_none(),
                    "bootstrap cannot mix .text.ksu_bootstrap with split perm/init sections"
                );
                validate_text(&sections[perm_idx])?;
                validate_text(&sections[init_idx])?;
                for (index, section) in sections.iter().enumerate() {
                    ensure!(
                        section.size == 0
                            || section.flags & SHF_ALLOC == 0
                            || index == perm_idx
                            || index == init_idx
                            || Some(index) == rodata_index,
                        "unsupported allocatable bootstrap section {}",
                        section.name
                    );
                }

                // Combined layout (fallback): init text first so ksu_bootstrap is at
                // offset 0, followed by perm text and rodata.
                let init_only_size = sections[init_idx].size;
                sections[init_idx].output_offset = Some(0);
                let perm_combined_off =
                    checked_align_up(init_only_size, sections[perm_idx].alignment)?;
                sections[perm_idx].output_offset = Some(perm_combined_off);
                let mut combined_size = perm_combined_off
                    .checked_add(sections[perm_idx].size)
                    .context("bootstrap image size overflow")?;
                if let Some(rodata_idx) = rodata_index {
                    let rodata_combined =
                        checked_align_up(combined_size, sections[rodata_idx].alignment)?;
                    combined_size = rodata_combined
                        .checked_add(sections[rodata_idx].size)
                        .context("bootstrap image size overflow")?;
                    sections[rodata_idx].output_offset = Some(rodata_combined);
                }

                // Split layout: perm cave holds only .text.ksu_bootstrap_perm;
                // init cave holds .text.ksu_bootstrap_init + .rodata.ksu_bootstrap.
                let perm_size = sections[perm_idx].size;
                sections[perm_idx].split_region = Some((SplitRegion::Perm, 0));
                sections[init_idx].split_region = Some((SplitRegion::Init, 0));
                let mut split_init_size = init_only_size;
                if let Some(rodata_idx) = rodata_index {
                    let rodata_split =
                        checked_align_up(split_init_size, sections[rodata_idx].alignment)?;
                    split_init_size = rodata_split
                        .checked_add(sections[rodata_idx].size)
                        .context("bootstrap init size overflow")?;
                    sections[rodata_idx].split_region = Some((SplitRegion::Init, rodata_split));
                }
                ensure!(
                    perm_size > 0 && split_init_size > 0,
                    "split bootstrap sections must be non-empty"
                );
                (combined_size, perm_size, split_init_size, true)
            } else {
                let text_index = single_text.context(
                    "bootstrap must contain .text.ksu_bootstrap or split perm/init sections",
                )?;
                ensure!(
                    perm_text.is_none() && init_text.is_none(),
                    "bootstrap split sections must include both perm and init"
                );
                validate_text(&sections[text_index])?;
                for (index, section) in sections.iter().enumerate() {
                    ensure!(
                        section.size == 0
                            || section.flags & SHF_ALLOC == 0
                            || index == text_index
                            || Some(index) == rodata_index,
                        "unsupported allocatable bootstrap section {}",
                        section.name
                    );
                }
                let text_size = sections[text_index].size;
                let mut image_size = text_size;
                sections[text_index].output_offset = Some(0);
                if let Some(rodata_index) = rodata_index {
                    let rodata = &sections[rodata_index];
                    let rodata_output = checked_align_up(text_size, rodata.alignment)?;
                    image_size = rodata_output
                        .checked_add(rodata.size)
                        .context("bootstrap image size overflow")?;
                    sections[rodata_index].output_offset = Some(rodata_output);
                }
                (image_size, image_size, 0, false)
            };
        ensure!(image_size > 0, "bootstrap has no loadable bytes");

        let symbol_tables = sections
            .iter()
            .enumerate()
            .filter(|(_, section)| section.section_type == SHT_SYMTAB)
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        ensure!(
            symbol_tables.len() == 1,
            "bootstrap must contain exactly one symbol table"
        );
        let symbol_table_index = symbol_tables[0];
        let symbol_table = &sections[symbol_table_index];
        ensure!(
            symbol_table.entry_size == ELF64_SYMBOL_SIZE
                && symbol_table.size.is_multiple_of(ELF64_SYMBOL_SIZE),
            "malformed bootstrap symbol table"
        );
        let symbol_strings = sections
            .get(symbol_table.link)
            .context("bootstrap symbol table has an invalid string table")?;
        ensure!(
            symbol_strings.section_type == SHT_STRTAB,
            "bootstrap symbol names are not in a string table"
        );
        let symbol_string_data = get_slice(data, symbol_strings.offset, symbol_strings.size)?;
        let symbol_count = symbol_table.size / ELF64_SYMBOL_SIZE;
        ensure!(
            symbol_table.info <= symbol_count,
            "bootstrap symbol table has invalid local symbol count"
        );
        let mut symbols = Vec::with_capacity(symbol_count);
        for index in 0..symbol_count {
            let offset = symbol_table.offset + index * ELF64_SYMBOL_SIZE;
            let name = read_elf_string(
                symbol_string_data,
                usize::try_from(read_u32(data, offset)?)?,
            )?
            .to_owned();
            let section_index = read_u16(data, offset + 6)?;
            ensure!(
                section_index == SHN_UNDEF
                    || section_index == SHN_ABS
                    || usize::from(section_index) < sections.len(),
                "bootstrap symbol {name:?} uses an unsupported section index"
            );
            let value = read_u64(data, offset + 8)?;
            if section_index != SHN_UNDEF && section_index != SHN_ABS {
                ensure!(
                    value <= sections[usize::from(section_index)].size as u64,
                    "bootstrap symbol {name:?} is outside its section"
                );
            }
            symbols.push(BootstrapSymbol {
                name,
                value,
                section_index,
            });
        }

        let mut relocation_count = 0usize;
        ensure!(
            sections
                .iter()
                .all(|section| section.section_type != SHT_REL),
            "bootstrap uses unsupported REL relocations"
        );
        for section in sections
            .iter()
            .filter(|section| section.section_type == SHT_RELA)
        {
            ensure!(
                section.entry_size == ELF64_RELA_SIZE
                    && section.size.is_multiple_of(ELF64_RELA_SIZE)
                    && section.link == symbol_table_index,
                "malformed bootstrap relocation section {}",
                section.name
            );
            let target = sections
                .get(section.info)
                .context("bootstrap relocation section has an invalid target")?;
            ensure!(
                target.output_offset.is_some(),
                "bootstrap relocation section {} targets non-loadable section {}",
                section.name,
                target.name
            );
            relocation_count = relocation_count
                .checked_add(section.size / ELF64_RELA_SIZE)
                .context("bootstrap relocation count overflow")?;
        }
        ensure!(relocation_count > 0, "bootstrap has no relocations");

        Ok(Self {
            data,
            sections,
            symbols,
            symbol_table_index,
            image_size,
            perm_size,
            init_size,
            has_split,
        })
    }

    #[cfg(all(test, feature = "arch-arm64"))]
    pub const fn image_size(&self) -> usize {
        self.image_size
    }

    pub const fn layout_spec(&self) -> BootstrapLayoutSpec {
        BootstrapLayoutSpec {
            total_size: self.image_size,
            perm_size: self.perm_size,
            init_size: self.init_size,
        }
    }

    fn section_placement(
        section: &BootstrapSection,
        perm_address: u64,
        init_address: Option<u64>,
    ) -> Result<(Option<SplitRegion>, usize, u64)> {
        if let Some(init_address) = init_address {
            let (region, offset) = section.split_region.with_context(|| {
                format!(
                    "bootstrap symbol refers to non-split section {}",
                    section.name
                )
            })?;
            let base = match region {
                SplitRegion::Perm => perm_address,
                SplitRegion::Init => init_address,
            };
            let address = base
                .checked_add(offset as u64)
                .context("bootstrap section address overflow")?;
            Ok((Some(region), offset, address))
        } else {
            let offset = section.output_offset.with_context(|| {
                format!(
                    "bootstrap symbol refers to non-loadable section {}",
                    section.name
                )
            })?;
            let address = perm_address
                .checked_add(offset as u64)
                .context("bootstrap section address overflow")?;
            Ok((None, offset, address))
        }
    }

    pub fn section_address_for(
        &self,
        section_index: usize,
        perm_address: u64,
        init_address: Option<u64>,
    ) -> Result<u64> {
        let section = self
            .sections
            .get(section_index)
            .context("bootstrap symbol has an invalid section")?;
        let (_, _, address) = Self::section_placement(section, perm_address, init_address)?;
        Ok(address)
    }

    pub fn symbol_value_for(
        &self,
        symbol_index: usize,
        perm_address: u64,
        init_address: Option<u64>,
        definitions: &BTreeMap<&str, u64>,
    ) -> Result<u64> {
        let symbol = self
            .symbols
            .get(symbol_index)
            .context("bootstrap relocation has an invalid symbol index")?;
        match symbol.section_index {
            SHN_UNDEF => definitions
                .get(symbol.name.as_str())
                .copied()
                .with_context(|| {
                    format!("bootstrap requires missing definition {:?}", symbol.name)
                }),
            SHN_ABS => Ok(symbol.value),
            section_index => self
                .section_address_for(usize::from(section_index), perm_address, init_address)?
                .checked_add(symbol.value)
                .context("bootstrap symbol address overflow"),
        }
    }

    pub fn named_symbol_value_for(
        &self,
        name: &str,
        perm_address: u64,
        init_address: Option<u64>,
        definitions: &BTreeMap<&str, u64>,
    ) -> Result<u64> {
        let matches = self
            .symbols
            .iter()
            .enumerate()
            .filter(|(_, symbol)| symbol.name == name)
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        ensure!(
            matches.len() == 1,
            "bootstrap must define exactly one symbol {name}"
        );
        let symbol = &self.symbols[matches[0]];
        ensure!(
            symbol.section_index != SHN_UNDEF,
            "bootstrap symbol {name} is undefined"
        );
        self.symbol_value_for(matches[0], perm_address, init_address, definitions)
    }

    pub fn link(
        &self,
        code_address: u64,
        definitions: &BTreeMap<&str, u64>,
        relocator: &dyn BootstrapRelocator,
    ) -> Result<LinkedBootstrap> {
        self.link_inner(code_address, None, definitions, relocator)
    }

    pub fn link_split(
        &self,
        perm_address: u64,
        init_address: u64,
        definitions: &BTreeMap<&str, u64>,
        relocator: &dyn BootstrapRelocator,
    ) -> Result<LinkedBootstrap> {
        ensure!(
            self.has_split,
            "bootstrap object does not contain split perm/init sections"
        );
        self.link_inner(perm_address, Some(init_address), definitions, relocator)
    }

    fn link_inner(
        &self,
        perm_address: u64,
        init_address: Option<u64>,
        definitions: &BTreeMap<&str, u64>,
        relocator: &dyn BootstrapRelocator,
    ) -> Result<LinkedBootstrap> {
        let is_loadable = |section: &BootstrapSection| -> bool {
            if init_address.is_some() {
                section.split_region.is_some()
            } else {
                section.output_offset.is_some()
            }
        };

        for section in self.sections.iter().filter(|s| is_loadable(s)) {
            let (_, _, address) = Self::section_placement(section, perm_address, init_address)?;
            ensure!(
                address.is_multiple_of(section.alignment as u64),
                "bootstrap section {} is not aligned at 0x{address:x}",
                section.name
            );
        }

        let mut perm_output = vec![
            0u8;
            if init_address.is_some() {
                self.perm_size
            } else {
                self.image_size
            }
        ];
        let mut init_output = init_address.map(|_| vec![0u8; self.init_size]);

        for section in self.sections.iter().filter(|s| is_loadable(s)) {
            let (region, offset, _) = Self::section_placement(section, perm_address, init_address)?;
            let target_buf = match region {
                Some(SplitRegion::Init) => init_output.as_mut().expect("split init buffer"),
                _ => &mut perm_output,
            };
            get_slice_mut(target_buf, offset, section.size)?.copy_from_slice(get_slice(
                self.data,
                section.offset,
                section.size,
            )?);
        }

        for relocation_section in self
            .sections
            .iter()
            .filter(|section| section.section_type == SHT_RELA)
        {
            ensure!(
                relocation_section.link == self.symbol_table_index,
                "bootstrap relocation uses an unexpected symbol table"
            );
            let target_section = &self.sections[relocation_section.info];
            if !is_loadable(target_section) {
                bail!(
                    "bootstrap relocation target {} is not loadable",
                    target_section.name
                );
            }
            let (target_region, target_output, target_address) =
                Self::section_placement(target_section, perm_address, init_address)?;
            let entry_count = relocation_section.size / ELF64_RELA_SIZE;
            let mut relocations = Vec::with_capacity(entry_count);
            for index in 0..entry_count {
                let offset = relocation_section.offset + index * ELF64_RELA_SIZE;
                let target_offset = usize::try_from(read_u64(self.data, offset)?)
                    .context("bootstrap relocation offset does not fit this host")?;
                let info = read_u64(self.data, offset + 8)?;
                relocations.push(BootstrapRelocation {
                    offset: target_offset,
                    relocation_type: info as u32,
                    symbol_index: usize::try_from(info >> 32)?,
                    addend: read_i64(self.data, offset + 16)?,
                });
            }

            let target_buf = match target_region {
                Some(SplitRegion::Init) => init_output.as_mut().expect("split init buffer"),
                _ => &mut perm_output,
            };

            for (relocation_index, reloc) in relocations.iter().enumerate() {
                let width = relocator.relocation_width(reloc.relocation_type)?;
                ensure!(
                    reloc
                        .offset
                        .checked_add(width)
                        .is_some_and(|end| end <= target_section.size),
                    "bootstrap relocation is outside section {}",
                    target_section.name
                );
                let output_offset = target_output
                    .checked_add(reloc.offset)
                    .context("bootstrap relocation output offset overflow")?;
                let place_address = target_address
                    .checked_add(reloc.offset as u64)
                    .context("bootstrap relocation address overflow")?;
                let symbol_value = self.symbol_value_for(
                    reloc.symbol_index,
                    perm_address,
                    init_address,
                    definitions,
                )?;
                let symbol_name = &self.symbols[reloc.symbol_index].name;
                let mut ctx = RelocationContext {
                    relocations: &relocations,
                    relocation_index,
                    sections: &self.sections,
                    symbols: &self.symbols,
                    code_address: perm_address,
                    init_address,
                    target_section_address: target_address,
                    definitions,
                    output: target_buf,
                    output_offset,
                    place_address,
                    symbol_value,
                    addend: reloc.addend,
                };
                relocator.apply_relocation(&mut ctx).with_context(|| {
                    format!(
                        "cannot relocate {}+0x{:x} against {symbol_name:?}",
                        target_section.name, reloc.offset
                    )
                })?;
            }
        }

        Ok(LinkedBootstrap {
            entry_address: self.named_symbol_value_for(
                "ksu_bootstrap",
                perm_address,
                init_address,
                definitions,
            )?,
            reserve_wrapper_address: self.named_symbol_value_for(
                "ksu_memblock_reserve_wrapper",
                perm_address,
                init_address,
                definitions,
            )?,
            strndup_adapter_address: self.named_symbol_value_for(
                "ksu_strndup_user_adapter",
                perm_address,
                init_address,
                definitions,
            )?,
            data: perm_output,
            init_data: init_output,
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct BootstrapRelocation {
    pub offset: usize,
    pub relocation_type: u32,
    pub symbol_index: usize,
    pub addend: i64,
}

#[allow(dead_code)]
pub struct RelocationContext<'a> {
    pub relocations: &'a [BootstrapRelocation],
    pub relocation_index: usize,
    #[allow(dead_code)]
    pub sections: &'a [BootstrapSection],
    #[allow(dead_code)]
    pub symbols: &'a [BootstrapSymbol],
    #[allow(dead_code)]
    pub code_address: u64,
    #[allow(dead_code)]
    pub init_address: Option<u64>,
    #[allow(dead_code)]
    pub target_section_address: u64,
    #[allow(dead_code)]
    pub definitions: &'a BTreeMap<&'a str, u64>,
    pub output: &'a mut [u8],
    pub output_offset: usize,
    pub place_address: u64,
    pub symbol_value: u64,
    pub addend: i64,
}

/// Architecture-specific ELF64 `SHT_RELA` relocation backend for `bootstrap.o`.
pub trait BootstrapRelocator: Sync {
    fn relocation_width(&self, relocation_type: u32) -> Result<usize>;
    fn apply_relocation(&self, ctx: &mut RelocationContext<'_>) -> Result<()>;
}

/// Where the bootstrap's logger branches to.
///
/// The stub uses a direct, PC-relative branch, which stays valid under KASLR
/// only while the target is in the same image as the cave.  A kernel without
/// `printk` therefore gets the cave-local `ksu_no_printk` `ret` instead of a
/// zero address: the boot messages disappear, the injection still works.
pub fn bootstrap_printk_address(
    required: &RequiredSymbols,
    object: &BootstrapObject<'_>,
    code_address: u64,
    init_address: Option<u64>,
) -> Result<u64> {
    required.optional("_printk").map_or_else(
        || {
            object.named_symbol_value_for(
                "ksu_no_printk",
                code_address,
                init_address,
                &BTreeMap::new(),
            )
        },
        |symbol| Ok(symbol.address),
    )
}

/// The common `ksu_*` symbol inputs (plus capsule wire constants) shared
/// across every architecture's bootstrap stub.
pub struct CommonBootstrapParams<'a> {
    pub required: &'a RequiredSymbols,
    pub abi: &'a GkiAbi,
    pub async_synchronize_full_address: u64,
    pub strndup_user_address: u64,
    pub memblock_reserve_address: u64,
    pub printk_address: u64,
    pub capsule_file_offset: usize,
    pub capsule_size: usize,
    pub module_count: usize,
    pub capsule_args_offset: usize,
    pub capsule_args_size: usize,
    pub reserve_extension: usize,
}

/// Populate the common `ksu_*` link definitions shared by every architecture.
pub fn common_bootstrap_definitions(
    params: &CommonBootstrapParams<'_>,
) -> BTreeMap<&'static str, u64> {
    let mut definitions = BTreeMap::from(capsule_wire_definitions());
    definitions.insert(
        "ksu_ext_async_synchronize_full",
        params.async_synchronize_full_address,
    );
    definitions.insert("ksu_ext_strndup_user", params.strndup_user_address);
    definitions.insert("ksu_ext_memblock_reserve", params.memblock_reserve_address);
    definitions.insert("ksu_ext_vmalloc", params.required.get("vmalloc").address);
    definitions.insert("ksu_ext_memcpy", params.required.get("memcpy").address);
    definitions.insert(
        "ksu_ext_load_module",
        params.required.get("load_module").address,
    );
    definitions.insert("ksu_ext_kstrdup", params.required.get("kstrdup").address);
    definitions.insert("ksu_ext_printk", params.printk_address);
    definitions.insert("ksu_image_base", params.required.image_base());
    definitions.insert(
        "ksu_capsule_image_offset",
        params.capsule_file_offset as u64,
    );
    definitions.insert("ksu_capsule_size", params.capsule_size as u64);
    definitions.insert("ksu_module_count", params.module_count as u64);
    definitions.insert("ksu_args_capsule_offset", params.capsule_args_offset as u64);
    definitions.insert("ksu_args_size", params.capsule_args_size as u64);
    definitions.insert("ksu_reserve_extension", params.reserve_extension as u64);
    definitions.insert("ksu_load_info_size", params.abi.load_info_storage_size);
    definitions.insert("ksu_load_info_hdr_offset", params.abi.load_info_hdr_offset);
    definitions.insert("ksu_load_info_len_offset", params.abi.load_info_len_offset);
    definitions.insert("ksu_gfp_kernel", params.abi.gfp_kernel);
    definitions
}

/// The symbols an embedded bootstrap object expects the kernel image to
/// define.
#[cfg(all(test, any(feature = "arch-arm64", feature = "arch-x86_64")))]
pub fn undefined_symbols<'a>(object: &'a BootstrapObject<'a>) -> BTreeSet<&'a str> {
    object
        .symbols
        .iter()
        .filter(|symbol| symbol.section_index == SHN_UNDEF && !symbol.name.is_empty())
        .map(|symbol| symbol.name.as_str())
        .collect()
}

/// Both directions of the link contract: a definition the assembly never uses
/// is dead weight, and an undefined symbol without a definition used to fail
/// silently at runtime instead of loudly here.
#[cfg(all(test, any(feature = "arch-arm64", feature = "arch-x86_64")))]
pub fn assert_definition_contract(
    label: &str,
    object: &BootstrapObject<'_>,
    definitions: &BTreeMap<&str, u64>,
) {
    let undefined = undefined_symbols(object);
    let provided: BTreeSet<&str> = definitions.keys().copied().collect();
    let missing: Vec<&str> = undefined.difference(&provided).copied().collect();
    let unused: Vec<&str> = provided.difference(&undefined).copied().collect();
    assert!(
        missing.is_empty(),
        "{label}: the bootstrap object needs undefined symbols {missing:?}"
    );
    assert!(
        unused.is_empty(),
        "{label}: definitions {unused:?} are never referenced by the object"
    );
}

#[cfg(all(test, feature = "arch-x86_64"))]
mod tests {
    use super::*;
    use crate::elf::EM_X86_64;
    use crate::symbols::{GKI_ABI, RequiredSymbols};
    use crate::x86_64::{
        BootstrapDefinitions, REQUIRED_SYMBOLS, X86_64_RELOCATOR, bootstrap_definitions,
    };

    #[test]
    fn x86_64_object_supports_both_split_and_combined_linking() {
        let object = BootstrapObject::parse(BOOTSTRAP_X86_64_OBJECT, EM_X86_64).unwrap();
        let spec = object.layout_spec();
        assert!(spec.perm_size > 0 && spec.init_size > 0);
        assert!(spec.total_size >= spec.perm_size + spec.init_size);

        let required = RequiredSymbols::synthetic(REQUIRED_SYMBOLS);
        let perm_addr = required.image_base() + 0x1_0000;
        let init_addr = required.image_base() + 0x200_0000;
        let defs = bootstrap_definitions(&BootstrapDefinitions {
            required: &required,
            capsule_offset: 0x31_0000,
            capsule_size: 0x4000,
            module_count: 1,
            capsule_args_offset: 0x100,
            capsule_args_size: 0x20,
            reserve_extension: 0x1000,
            abi: &GKI_ABI,
            printk_address: required.optional("_printk").unwrap().address,
        });

        let split = object
            .link_split(perm_addr, init_addr, &defs, &X86_64_RELOCATOR)
            .unwrap();
        assert_eq!(split.entry_address, init_addr);
        assert_eq!(split.strndup_adapter_address, perm_addr);
        let init_bytes = split.init_data.expect("split init bytes");
        assert_eq!(split.data.len(), spec.perm_size);
        assert_eq!(init_bytes.len(), spec.init_size);
        assert!(
            split.reserve_wrapper_address >= init_addr
                && split.reserve_wrapper_address < init_addr + init_bytes.len() as u64
        );

        let combined = object.link(perm_addr, &defs, &X86_64_RELOCATOR).unwrap();
        assert!(combined.init_data.is_none());
        assert_eq!(combined.data.len(), spec.total_size);
        assert_eq!(combined.entry_address, perm_addr);
        assert!(
            combined.strndup_adapter_address > perm_addr
                && combined.strndup_adapter_address < perm_addr + combined.data.len() as u64
        );
    }
}
