#![allow(clippy::similar_names)]

use super::backend::*;
use super::container::*;
use super::isa::*;
use super::layout::*;
use super::sites::*;

use crate::arch::{ARM64_DESCRIPTOR, ArchBackend, ContainerSession};
use crate::bytes::*;
use crate::error::Error;
use crate::kernel::btf::*;
use crate::kernel::contract::*;
use crate::kernel::layout::*;
use crate::kernel::scan::*;
use crate::kernel::symbols::*;
use crate::payload::bootstrap::*;
use crate::payload::elf::*;
use crate::payload::restore_record::{RestoreSite, RestoreSiteKind, open_patched_image};
use crate::types::{EM_AARCH64, ModuleInput, PatchOptions};
use std::collections::{BTreeMap, HashSet};

fn bootstrap_test_definitions<'a>(
    object: &'a BootstrapObject<'a>,
    image_base: u64,
) -> BTreeMap<&'a str, u64> {
    let mut definitions = BTreeMap::new();
    for (index, symbol) in object
        .symbols
        .iter()
        .filter(|symbol| symbol.section_index == SHN_UNDEF && !symbol.name.is_empty())
        .enumerate()
    {
        let value = if symbol.name.starts_with("ksu_ext_") || symbol.name == "ksu_image_base" {
            image_base + 0x10_000 + index as u64 * 0x100
        } else {
            index as u64 + 1
        };
        definitions.insert(symbol.name.as_str(), value);
    }
    definitions
}

fn append_aligned(image: &mut [u8], position: &mut usize, data: &[u8]) -> usize {
    *position = align_up(*position, KALLSYMS_ALIGNMENT);
    let offset = *position;
    image[offset..offset + data.len()].copy_from_slice(data);
    *position += data.len();
    offset
}

fn build_test_btf(types: &[u8], strings: &[u8]) -> Vec<u8> {
    assert_ne!(strings, b"");
    let mut output = Vec::new();
    output.extend_from_slice(&0xeb9fu16.to_le_bytes());
    output.extend_from_slice(&[1, 0]);
    for value in [
        24u32,
        0,
        u32::try_from(types.len()).unwrap(),
        u32::try_from(types.len()).unwrap(),
        u32::try_from(strings.len()).unwrap(),
    ] {
        output.extend_from_slice(&value.to_le_bytes());
    }
    output.extend_from_slice(types);
    output.extend_from_slice(strings);
    output
}

fn minimal_test_btf() -> Vec<u8> {
    build_test_btf(&[], &[0])
}

fn unusable_load_info_test_btf() -> Vec<u8> {
    let mut types = Vec::new();
    types.extend_from_slice(&1u32.to_le_bytes());
    types.extend_from_slice(&(4u32 << 24).to_le_bytes());
    types.extend_from_slice(&8u32.to_le_bytes());
    build_test_btf(&types, b"\0load_info\0")
}

fn build_kallsyms_fixture_with_btf(
    layout: &str,
    btf_range: Option<(usize, usize)>,
) -> (Vec<u8>, u64) {
    build_kallsyms_fixture_with_btf_and_token(layout, btf_range, None)
}

fn build_kallsyms_fixture_with_btf_and_token(
    layout: &str,
    btf_range: Option<(usize, usize)>,
    first_token: Option<&[u8]>,
) -> (Vec<u8>, u64) {
    let base = 0xffff_ffc0_0800_0000;
    let image_size = 0x20_0000usize;
    let count = 2049usize;
    let mut entries = vec![
        (base, b'T', "_text".to_owned()),
        (base + 0x1000, b't', "load_module".to_owned()),
    ];
    let boundary_symbol_count = usize::from(btf_range.is_some()) * 2;
    for index in 0..count - 3 - boundary_symbol_count {
        entries.push((
            base + 0x2000 + index as u64 * 0x20,
            b't',
            format!("fixture_symbol_{index:04}"),
        ));
    }
    if let Some((btf_offset, btf_size)) = btf_range {
        let btf_end = btf_offset.checked_add(btf_size).unwrap();
        assert!(btf_end < image_size);
        assert!(base + btf_offset as u64 > entries.last().unwrap().0);
        entries.push((base + btf_offset as u64, b'R', "__start_BTF".to_owned()));
        entries.push((base + btf_end as u64, b'R', "__stop_BTF".to_owned()));
    }
    entries.push((base + image_size as u64, b'B', "_end".to_owned()));

    let mut token_table = Vec::new();
    let mut token_offsets = Vec::with_capacity(256);
    for value in 0u8..=u8::MAX {
        token_offsets.push(u16::try_from(token_table.len()).unwrap());
        if value == 0
            && let Some(token) = first_token
        {
            token_table.extend_from_slice(token);
        } else {
            token_table.push(if (0x20..=0x7e).contains(&value) {
                value
            } else {
                b'x'
            });
        }
        token_table.push(0);
    }
    let mut token_index = Vec::with_capacity(KALLSYMS_TOKEN_INDEX_SIZE);
    for offset in token_offsets {
        token_index.extend_from_slice(&offset.to_le_bytes());
    }

    let mut names = Vec::new();
    let mut markers = Vec::new();
    for (index, (_, kind, name)) in entries.iter().enumerate() {
        if index.is_multiple_of(256) {
            markers.push(u32::try_from(names.len()).unwrap());
        }
        let mut expanded = Vec::with_capacity(name.len() + 1);
        expanded.push(*kind);
        expanded.extend_from_slice(name.as_bytes());
        names.push(u8::try_from(expanded.len()).unwrap());
        names.extend_from_slice(&expanded);
    }
    let mut marker_bytes = Vec::new();
    for marker in markers {
        marker_bytes.extend_from_slice(&marker.to_le_bytes());
    }
    let mut offsets = Vec::new();
    for (address, _, _) in &entries {
        offsets.extend_from_slice(&u32::try_from(address - base).unwrap().to_le_bytes());
    }
    let sequences = (0..count * 3)
        .map(|index| u8::try_from(index % 251 + 1).unwrap())
        .collect::<Vec<_>>();

    let mut image = vec![0u8; image_size];
    write_u64(&mut image, ARM64_IMAGE_SIZE_OFFSET, image_size as u64).unwrap();
    image[ARM64_IMAGE_MAGIC_OFFSET..ARM64_IMAGE_MAGIC_OFFSET + 4]
        .copy_from_slice(ARM64_IMAGE_MAGIC);
    let mut position = 0x10000;
    match layout {
        "pre-6.4" => {
            append_aligned(&mut image, &mut position, &offsets);
            append_aligned(&mut image, &mut position, &base.to_le_bytes());
            append_aligned(
                &mut image,
                &mut position,
                &u32::try_from(count).unwrap().to_le_bytes(),
            );
            append_aligned(&mut image, &mut position, &names);
            append_aligned(&mut image, &mut position, &marker_bytes);
            append_aligned(&mut image, &mut position, &sequences);
            append_aligned(&mut image, &mut position, &token_table);
            append_aligned(&mut image, &mut position, &token_index);
        }
        "6.4+" => {
            append_aligned(
                &mut image,
                &mut position,
                &u32::try_from(count).unwrap().to_le_bytes(),
            );
            append_aligned(&mut image, &mut position, &names);
            append_aligned(&mut image, &mut position, &marker_bytes);
            append_aligned(&mut image, &mut position, &token_table);
            append_aligned(&mut image, &mut position, &token_index);
            append_aligned(&mut image, &mut position, &offsets);
            append_aligned(&mut image, &mut position, &base.to_le_bytes());
            append_aligned(&mut image, &mut position, &sequences);
        }
        _ => panic!("unknown fixture layout"),
    }
    (image, base)
}

fn build_kallsyms_fixture(layout: &str) -> (Vec<u8>, u64) {
    build_kallsyms_fixture_with_btf(layout, None)
}

#[test]
fn arm64_image_size_uses_header_offset_0x10() {
    let mut image = vec![0u8; 64];
    image[ARM64_IMAGE_MAGIC_OFFSET..ARM64_IMAGE_MAGIC_OFFSET + 4]
        .copy_from_slice(ARM64_IMAGE_MAGIC);
    write_u64(&mut image, ARM64_IMAGE_SIZE_OFFSET, 0x20_0000).unwrap();
    write_u64(&mut image, 0x18, 0xa).unwrap();
    assert_eq!(parse_arm64_image_size(&image).unwrap(), 0x20_0000);
}

#[test]
fn bl_round_trip_in_both_directions() {
    for (source, target) in [(0x1000, 0x2000), (0x4000, 0x1000)] {
        let instruction = encode_bl(source, target).unwrap();
        assert_eq!(decode_bl_target(instruction, source), Some(target));
    }
    assert!(encode_bl(0, 1 << 27).is_err());
}

#[test]
fn page_offset_logical_immediate_decode() {
    assert_eq!(
        decode_orr_immediate(0xb259_6129),
        Some((0xffff_ff80_0000_0000, 9, 9))
    );
}

/// The embedded object and the definition table have to agree in both
/// directions: a definition the assembly stopped using, or a symbol it
/// started referencing without one, used to fail silently at boot.
#[test]
fn bootstrap_definitions_match_the_object() {
    let object = BootstrapObject::parse(BOOTSTRAP_ARM64_OBJECT, EM_AARCH64).unwrap();
    let required = RequiredSymbols::synthetic(&crate::arch::all_symbols(&ARM64_BACKEND));
    let call_site = |offset: usize, address: u64, target: u64| CallMatch {
        offset,
        address,
        len: BlBranch::LENGTH,
        target,
    };
    let sites = PatchSites {
        async_call: call_site(0x1000, 0xffff_ff80_0000_1000, 0xffff_ff80_0000_2000),
        strndup_call: call_site(0x1100, 0xffff_ff80_0000_1100, 0xffff_ff80_0000_2100),
        memblock_reserve_call: call_site(0x1200, 0xffff_ff80_0000_1200, 0xffff_ff80_0000_2200),
        page_offset: 0xffff_ff80_0000_0000,
    };
    let definitions = bootstrap_definitions(&BootstrapDefinitions {
        required: &required,
        sites: &sites,
        abi: &GKI_ABI,
        capsule_file_offset: 0x20_0000,
        capsule_data_len: 0x1000,
        module_count: 2,
        capsule_args_offset: 0x100,
        capsule_args_size: 0x20,
        reserve_extension: 0x1000,
        printk_address: required.optional("_printk").expect("synthetic").address,
    });
    assert_definition_contract("aarch64", &object, &definitions);
    assert_ne!(definitions["ksu_ext_printk"], 0);

    // `printk` is the one dependency the stub can live without: a kernel
    // that does not export it still has to link, because the logger branch
    // goes to a `ret` inside the cave instead.
    let required =
        RequiredSymbols::synthetic_without_optionals(&crate::arch::all_symbols(&ARM64_BACKEND));
    let code_address = 0xffff_ff80_0000_0000;
    let printk_address = bootstrap_printk_address(&required, &object, code_address).unwrap();
    let definitions = bootstrap_definitions(&BootstrapDefinitions {
        required: &required,
        sites: &sites,
        abi: &GKI_ABI,
        capsule_file_offset: 0x20_0000,
        capsule_data_len: 0x1000,
        module_count: 2,
        capsule_args_offset: 0x100,
        capsule_args_size: 0x20,
        reserve_extension: 0x1000,
        printk_address,
    });
    assert!(required.optional("_printk").is_none());
    assert_definition_contract("aarch64 without printk", &object, &definitions);
    // The synthetic definitions in this test all live just above
    // 0xffff_ff80_0000_0000, so the link has to happen there for the
    // branch ranges to be meaningful.
    object
        .link(code_address, &definitions, &ARM64_RELOCATOR)
        .expect("a kernel without printk has to stay injectable");
}

#[test]
fn embedded_bootstrap_links_with_rust_relocator() {
    let image_base = 0xffff_ffc0_0800_0000;
    let object = BootstrapObject::parse(BOOTSTRAP_ARM64_OBJECT, EM_AARCH64).unwrap();
    let definitions = bootstrap_test_definitions(&object, image_base);
    let linked = object
        .link(image_base, &definitions, &ARM64_RELOCATOR)
        .unwrap();
    assert_eq!(linked.data.len(), object.image_size());
    assert_eq!(linked.entry_address, image_base);
    assert!(
        (image_base..image_base + linked.data.len() as u64)
            .contains(&linked.reserve_wrapper_address)
    );
    assert!(
        (image_base..image_base + linked.data.len() as u64)
            .contains(&linked.strndup_adapter_address)
    );
    assert_eq!(read_u32(&linked.data, 0).unwrap(), 0xd503_245f);
}

#[test]
fn embedded_bootstrap_rejects_unknown_relocation() {
    let mut data = BOOTSTRAP_ARM64_OBJECT.to_vec();
    let relocation_info_offset = {
        let object = BootstrapObject::parse(&data, EM_AARCH64).unwrap();
        object
            .sections
            .iter()
            .find(|section| section.section_type == SHT_RELA)
            .unwrap()
            .offset
            + 8
    };
    let info = read_u64(&data, relocation_info_offset).unwrap();
    write_u64(
        &mut data,
        relocation_info_offset,
        (info & !u64::from(u32::MAX)) | 0xffff,
    )
    .unwrap();
    let object = BootstrapObject::parse(&data, EM_AARCH64).unwrap();
    let image_base = 0xffff_ffc0_0800_0000;
    let definitions = bootstrap_test_definitions(&object, image_base);
    let error = object
        .link(image_base, &definitions, &ARM64_RELOCATOR)
        .unwrap_err();
    assert!(error.to_string().contains("unsupported AArch64"));
}

#[test]
fn memblock_kernel_reservation_semantic_match() {
    let base = 0xffff_ffc0_0800_0000;
    let caller = MapSymbol {
        address: base + 0x20,
        name: "arm64_memblock_init".to_owned(),
    };
    let target = MapSymbol {
        address: base + 0x180,
        name: "memblock_reserve".to_owned(),
    };
    let symbols = SymbolMap::new(vec![caller.clone(), target.clone()]).unwrap();
    let mut image = vec![0u8; 0x200];
    let call_offset = 0x60;
    write_u32(
        &mut image,
        call_offset - 8,
        0xcb00_0000 | (3 << 16) | (2 << 5) | 1,
    )
    .unwrap();
    write_u32(
        &mut image,
        call_offset - 4,
        0xcb00_0000 | (4 << 16) | (3 << 5),
    )
    .unwrap();
    write_u32(
        &mut image,
        call_offset,
        encode_bl(base + call_offset as u64, target.address).unwrap(),
    )
    .unwrap();
    let call = find_kernel_image_memblock_reserve_call(
        &image,
        &symbols,
        base,
        &caller,
        &HashSet::from([target.address]),
        0x100,
    )
    .unwrap();
    assert_eq!(call.offset, call_offset);
}

#[test]
fn recovers_pre_6_4_kallsyms() {
    let (image, base) = build_kallsyms_fixture("pre-6.4");
    let recovered = recover_arm64_kernel_metadata(&image).unwrap();
    assert!(recovered.btf.is_none());
    let recovered = recovered.kallsyms;
    assert_eq!(recovered.layout, "pre-6.4");
    assert_eq!(recovered.count, 2049);
    assert_eq!(recovered.symbols.resolve("_text").unwrap().address, base);
    assert_eq!(
        recovered
            .symbols
            .resolve("fixture_symbol_1024")
            .unwrap()
            .address,
        base + 0x2000 + 1024 * 0x20
    );
}

#[test]
fn recovers_6_4_plus_kallsyms() {
    let (image, base) = build_kallsyms_fixture("6.4+");
    let recovered = recover_arm64_kernel_metadata(&image).unwrap();
    assert!(recovered.btf.is_none());
    let recovered = recovered.kallsyms;
    assert_eq!(recovered.layout, "6.4+");
    assert_eq!(recovered.count, 2049);
    assert_eq!(recovered.symbols.resolve("_text").unwrap().address, base);
    assert_eq!(
        recovered
            .symbols
            .resolve("fixture_symbol_1024")
            .unwrap()
            .address,
        base + 0x2000 + 1024 * 0x20
    );
}

#[test]
fn recovers_kallsyms_with_empty_tokens() {
    for layout in ["pre-6.4", "6.4+"] {
        let (image, base) = build_kallsyms_fixture_with_btf_and_token(layout, None, Some(&[]));
        let recovered = recover_arm64_kernel_metadata(&image).unwrap();
        assert_eq!(
            recovered.kallsyms.symbols.resolve("_text").unwrap().address,
            base
        );
        assert_eq!(recovered.kallsyms.count, 2049);
    }
}

#[test]
fn recovers_kallsyms_with_long_tokens() {
    for length in [257, 512] {
        let token = vec![b'a'; length];
        let (image, base) =
            build_kallsyms_fixture_with_btf_and_token("pre-6.4", None, Some(&token));
        let recovered = recover_arm64_kernel_metadata(&image).unwrap();
        assert_eq!(
            recovered.kallsyms.symbols.resolve("_text").unwrap().address,
            base
        );
        assert_eq!(recovered.kallsyms.count, 2049);
    }
}

#[test]
fn rejects_kallsyms_with_oversized_tokens() {
    let token = vec![b'a'; 513];
    let (image, _) = build_kallsyms_fixture_with_btf_and_token("pre-6.4", None, Some(&token));
    assert!(recover_arm64_kernel_metadata(&image).is_err());
}

#[test]
fn rejects_kallsyms_with_non_ascii_tokens() {
    let (image, _) = build_kallsyms_fixture_with_btf_and_token("pre-6.4", None, Some(&[0x80]));
    assert!(recover_arm64_kernel_metadata(&image).is_err());
}

#[test]
fn rejects_kallsyms_with_incorrect_token_index() {
    let (mut image, _) = build_kallsyms_fixture_with_btf_and_token("pre-6.4", None, Some(&[]));
    let token_index = find_kallsyms_token_tables(&image)[0].2;
    image[token_index..token_index + 2].copy_from_slice(&1_u16.to_le_bytes());
    assert!(recover_arm64_kernel_metadata(&image).is_err());
}

#[test]
fn selects_vmlinux_btf_by_kallsyms_boundaries() {
    let unrelated_btf = unusable_load_info_test_btf();
    let kernel_btf = minimal_test_btf();
    let unrelated_offset = 0x17_0000usize;
    let kernel_offset = 0x18_0000usize;
    let (mut image, _) =
        build_kallsyms_fixture_with_btf("6.4+", Some((kernel_offset, kernel_btf.len())));
    image[unrelated_offset..unrelated_offset + unrelated_btf.len()].copy_from_slice(&unrelated_btf);
    image[kernel_offset..kernel_offset + kernel_btf.len()].copy_from_slice(&kernel_btf);

    assert_eq!(find_btf_candidates(&image).len(), 2);
    let recovered = recover_arm64_kernel_metadata(&image).unwrap();
    let selected = recovered.btf.unwrap();
    assert_eq!(selected.file_offset, kernel_offset);
    assert_eq!(selected.size, kernel_btf.len());
}

#[test]
fn ignores_unmatched_embedded_btf() {
    let unrelated_btf = unusable_load_info_test_btf();
    let unrelated_offset = 0x17_0000usize;
    let (mut image, _) = build_kallsyms_fixture("6.4+");
    image[unrelated_offset..unrelated_offset + unrelated_btf.len()].copy_from_slice(&unrelated_btf);

    assert_eq!(find_btf_candidates(&image).len(), 1);
    let recovered = recover_arm64_kernel_metadata(&image).unwrap();
    assert!(recovered.btf.is_none());
}

#[test]
fn validates_btf_boundaries_against_kallsyms() {
    let base = 0xffff_ffc0_0800_0000;
    let btf = KernelBtf {
        file_offset: 0x1234,
        size: 0x5678,
        type_count: 1,
        load_info: None,
        ..Default::default()
    };
    let symbols = SymbolMap::new(vec![
        MapSymbol {
            address: base,
            name: "_text".to_owned(),
        },
        MapSymbol {
            address: base + btf.file_offset as u64,
            name: "__start_BTF".to_owned(),
        },
        MapSymbol {
            address: base + (btf.file_offset + btf.size) as u64,
            name: "__stop_BTF".to_owned(),
        },
    ])
    .unwrap();
    let layout = IdentityLayout::new(0x1_0000);
    validate_kallsyms_btf_boundaries(&layout, &symbols, btf.file_offset, btf.size).unwrap();

    let mismatched = KernelBtf {
        size: btf.size + 1,
        ..btf
    };
    assert!(
        validate_kallsyms_btf_boundaries(
            &layout,
            &symbols,
            mismatched.file_offset,
            mismatched.size
        )
        .is_err()
    );
}

#[test]
fn arm64_rejects_appended_fdt_beyond_image_size() {
    let base_image = build_synthetic_arm64_kernel_image();
    let image_size = parse_arm64_image_size(&base_image).unwrap();

    for magic in [FDT_MAGIC_BE, FDT_MAGIC_LE] {
        let mut with_fdt = base_image.clone();
        with_fdt.extend_from_slice(&magic);
        with_fdt.extend_from_slice(&[0u8; 60]);

        let err = validate_arm64_trailing_bytes(&with_fdt, image_size).unwrap_err();
        assert!(err.to_string().contains("appended DTB"));
        let unpack_err = ARM64_BACKEND.unpack(&with_fdt).err().unwrap();
        assert!(unpack_err.to_string().contains("appended DTB"));
        let session = Arm64Session { image_size };
        let prep_err = session.prepare_image(&with_fdt, None).err().unwrap();
        assert!(prep_err.to_string().contains("appended DTB"));
    }
}

#[test]
fn memblock_reserve_falls_back_to_renamed_symbol() {
    let renamed = MapSymbol {
        address: 0xffff_ff80_0000_5000,
        name: "__memblock_reserve".to_owned(),
    };
    let symbols = SymbolMap::new(vec![renamed.clone()]).unwrap();
    let specs = [KernelSymbolSpec {
        canonical: "memblock_reserve",
        aliases: &["__memblock_reserve"],
        required: true,
        allow_end: false,
        hint: None,
        expected_arities: &[("memblock_reserve", 2), ("__memblock_reserve", 4)],
    }];
    let required = RequiredSymbols::resolve(&specs, &symbols).unwrap();
    assert_eq!(required.get("memblock_reserve").address, renamed.address);
    assert_eq!(required.get("memblock_reserve").name, "__memblock_reserve");
}

#[test]
fn async_relocation_binds_original_call_target_and_init_restore_site() {
    let required = RequiredSymbols::synthetic(&crate::arch::all_symbols(&ARM64_BACKEND));
    let async_full = required.get("async_synchronize_full").address;
    let cookie_domain = 0xffff_ff80_0000_dea0_u64;
    let sites = PatchSites {
        async_call: CallMatch {
            offset: 0x1000,
            address: 0xffff_ff80_0000_1000,
            len: BlBranch::LENGTH,
            target: cookie_domain,
        },
        strndup_call: CallMatch {
            offset: 0x1100,
            address: 0xffff_ff80_0000_1100,
            len: BlBranch::LENGTH,
            target: 0xffff_ff80_0000_2100,
        },
        memblock_reserve_call: CallMatch {
            offset: 0x1200,
            address: 0xffff_ff80_0000_1200,
            len: BlBranch::LENGTH,
            target: 0xffff_ff80_0000_2200,
        },
        page_offset: 0xffff_ff80_0000_0000,
    };
    let definitions = bootstrap_definitions(&BootstrapDefinitions {
        required: &required,
        sites: &sites,
        abi: &GKI_ABI,
        capsule_file_offset: 0x20_0000,
        capsule_data_len: 0x1000,
        module_count: 2,
        capsule_args_offset: 0x100,
        capsule_args_size: 0x20,
        reserve_extension: 0x1000,
        printk_address: required.optional("_printk").expect("synthetic").address,
    });
    assert_eq!(definitions["ksu_ext_async_synchronize_full"], cookie_domain);
    assert_ne!(definitions["ksu_ext_async_synchronize_full"], async_full);
    assert_eq!(
        definitions["ksu_ext_kernel_init_site"],
        sites.async_call.address
    );
    assert_eq!(
        definitions["ksu_kernel_init_orig_insn"],
        u64::from(encode_bl(sites.async_call.address, cookie_domain).unwrap())
    );
}

#[test]
fn refine_symbols_keeps_load_module_that_calls_strndup() {
    let base = 0xffff_ffc0_0800_0000;
    let text = MapSymbol {
        address: base,
        name: "_text".to_owned(),
    };
    let strndup = MapSymbol {
        address: base + 0x300,
        name: "strndup_user".to_owned(),
    };
    let loader = MapSymbol {
        address: base + 0x100,
        name: "load_module".to_owned(),
    };
    let impostor = MapSymbol {
        address: base + 0x200,
        name: "load_module".to_owned(),
    };
    let symbols = SymbolMap::new(vec![text, strndup, loader.clone(), impostor]).unwrap();
    let mut image = vec![0u8; 0x1000];
    write_u32(
        &mut image,
        0x110,
        encode_bl(base + 0x110, base + 0x300).unwrap(),
    )
    .unwrap();
    let refined = ARM64_BACKEND.refine_symbols(&image, symbols).unwrap();
    assert_eq!(
        refined.resolve("load_module").unwrap().address,
        loader.address
    );
}
#[test]
fn memblock_618_four_arg_call_site_semantic_match() {
    let base = 0xffff_ffc0_0800_0000;
    let caller = MapSymbol {
        address: base + 0x20,
        name: "arm64_memblock_init".to_owned(),
    };
    let target = MapSymbol {
        address: base + 0x180,
        name: "__memblock_reserve".to_owned(),
    };
    let symbols = SymbolMap::new(vec![caller.clone(), target.clone()]).unwrap();
    let mut image = vec![0u8; 0x200];
    let call_offset = 0x80;
    // sub x1, x23, x24
    write_u32(
        &mut image,
        call_offset - 0x10,
        0xcb00_0000 | (24 << 16) | (23 << 5) | 1,
    )
    .unwrap();
    // movn w2, #0
    write_u32(&mut image, call_offset - 0x0c, 0x1280_0002).unwrap();
    // mov w3, wzr
    write_u32(&mut image, call_offset - 0x08, 0x2a1f_03e3).unwrap();
    // sub x0, x24, x8
    write_u32(
        &mut image,
        call_offset - 0x04,
        0xcb00_0000 | (8 << 16) | (24 << 5),
    )
    .unwrap();
    write_u32(
        &mut image,
        call_offset,
        encode_bl(base + call_offset as u64, target.address).unwrap(),
    )
    .unwrap();
    let call = find_kernel_image_memblock_reserve_call(
        &image,
        &symbols,
        base,
        &caller,
        &HashSet::from([target.address]),
        0x100,
    )
    .unwrap();
    assert_eq!(call.offset, call_offset);
}
#[test]
fn btf_overlays_load_info_abi_with_aligned_storage() {
    let current = KernelBtf {
        file_offset: 0,
        size: 1,
        type_count: 1,
        load_info: Some(LoadInfoLayout {
            structure_size: 136,
            hdr_offset: 16,
            len_offset: 24,
        }),
        ..Default::default()
    };
    let current_abi = GKI_ABI.apply_btf(&current).unwrap();
    assert_eq!(current_abi.load_info_storage_size, 256);

    let btf = KernelBtf {
        file_offset: 0,
        size: 1,
        type_count: 1,
        load_info: Some(LoadInfoLayout {
            structure_size: 264,
            hdr_offset: 24,
            len_offset: 32,
        }),
        ..Default::default()
    };
    let abi = GKI_ABI.apply_btf(&btf).unwrap();
    assert_eq!(abi.load_info_structure_size, Some(264));
    assert_eq!(abi.load_info_storage_size, 272);
    assert_eq!(abi.load_info_hdr_offset, 24);
    assert_eq!(abi.load_info_len_offset, 32);
}

#[test]
fn verify_patched_site_reports_not_patched_for_intact_immediate_and_custom_sites() {
    let content = [0x11u8, 0x22, 0x33, 0x44];
    for kind in [RestoreSiteKind::Immediate, RestoreSiteKind::Custom] {
        let site = RestoreSite::new(kind, 0, &content).unwrap();
        let err = ARM64_BACKEND
            .verify_patched_site(&content, &site)
            .unwrap_err();
        assert!(matches!(
            err.downcast_ref::<Error>(),
            Some(Error::NotPatched)
        ));
    }
}

#[test]
fn add_lo12_relocation_rejects_shifted_add_instruction() {
    let relocations = [BootstrapRelocation {
        offset: 0,
        relocation_type: R_AARCH64_ADD_ABS_LO12_NC,
        symbol_index: 0,
        addend: 0,
    }];
    let definitions = BTreeMap::new();

    for bad_insn in [0x9140_0000u32, 0x9180_0000u32] {
        let mut output = bad_insn.to_le_bytes().to_vec();
        let mut ctx = RelocationContext {
            relocations: &relocations,
            relocation_index: 0,
            sections: &[],
            symbols: &[],
            code_address: 0x1000,
            target_section_address: 0x1000,
            definitions: &definitions,
            output: &mut output,
            output_offset: 0,
            place_address: 0x1000,
            symbol_value: 0x2345,
            addend: 0,
        };
        let err = ARM64_RELOCATOR.apply_relocation(&mut ctx).unwrap_err();
        assert!(err.to_string().contains("unshifted ADD-immediate"));
    }

    let mut good_output = 0x9100_0000u32.to_le_bytes().to_vec();
    let mut ctx = RelocationContext {
        relocations: &relocations,
        relocation_index: 0,
        sections: &[],
        symbols: &[],
        code_address: 0x1000,
        target_section_address: 0x1000,
        definitions: &definitions,
        output: &mut good_output,
        output_offset: 0,
        place_address: 0x1000,
        symbol_value: 0x2345,
        addend: 0,
    };
    ARM64_RELOCATOR.apply_relocation(&mut ctx).unwrap();
    assert_eq!(
        read_u32(&good_output, 0).unwrap(),
        0x9100_0000 | (0x345 << 10)
    );
}

fn build_minimal_arm64_module() -> Vec<u8> {
    let shstrtab = b"\0.shstrtab\0";
    let shoff = 64usize + shstrtab.len();
    let mut module = vec![0u8; shoff + 2 * ELF64_SECTION_SIZE];
    module[0..4].copy_from_slice(b"\x7fELF");
    module[4] = 2; // ELFCLASS64
    module[5] = 1; // ELFDATA2LSB
    module[6] = 1; // EV_CURRENT
    module[16..18].copy_from_slice(&ET_REL.to_le_bytes());
    module[18..20].copy_from_slice(&EM_AARCH64.to_le_bytes());
    module[20..24].copy_from_slice(&1u32.to_le_bytes());
    module[40..48].copy_from_slice(&(shoff as u64).to_le_bytes());
    module[52..54].copy_from_slice(&64u16.to_le_bytes());
    module[58..60].copy_from_slice(&(ELF64_SECTION_SIZE as u16).to_le_bytes());
    module[60..62].copy_from_slice(&2u16.to_le_bytes());
    module[62..64].copy_from_slice(&1u16.to_le_bytes());
    module[64..64 + shstrtab.len()].copy_from_slice(shstrtab);

    let sh1 = shoff + ELF64_SECTION_SIZE;
    module[sh1..sh1 + 4].copy_from_slice(&1u32.to_le_bytes()); // ".shstrtab"
    module[sh1 + 4..sh1 + 8].copy_from_slice(&SHT_STRTAB.to_le_bytes());
    module[sh1 + 24..sh1 + 32].copy_from_slice(&64u64.to_le_bytes());
    module[sh1 + 32..sh1 + 40].copy_from_slice(&(shstrtab.len() as u64).to_le_bytes());
    module[sh1 + 48..sh1 + 56].copy_from_slice(&1u64.to_le_bytes());
    module
}

fn build_synthetic_arm64_kernel_image_with_init(init_tail_padding: Option<usize>) -> Vec<u8> {
    let base = 0xffff_ffc0_0800_0000u64;
    let image_size = 0x20_0000usize;
    let mut entries = vec![
        (base, b'T', "_text".to_owned()),
        (base + 0x100, b'T', "_stext".to_owned()),
        (base + 0x1000, b't', "kernel_init".to_owned()),
        (base + 0x1100, b't', "load_module".to_owned()),
        (base + 0x1200, b't', "arm64_memblock_init".to_owned()),
        (base + 0x1400, b't', "async_synchronize_full".to_owned()),
        (base + 0x1500, b't', "strndup_user".to_owned()),
        (base + 0x1600, b't', "memblock_reserve".to_owned()),
        (base + 0x1700, b't', "vmalloc".to_owned()),
        (base + 0x1800, b't', "memcpy".to_owned()),
        (base + 0x1900, b't', "kstrdup".to_owned()),
        (base + 0x1a00, b't', "_printk".to_owned()),
        (
            base + 0x1b00,
            b't',
            "aarch64_insn_patch_text_nosync".to_owned(),
        ),
    ];
    for index in 0..2040usize {
        entries.push((
            base + 0x2000 + index as u64 * 0x20,
            b't',
            format!("fixture_symbol_{index:04}"),
        ));
    }
    entries.push((base + 0x2_0000, b'T', "_etext".to_owned()));
    entries.push((base + 0x2_1000, b'R', "linux_banner".to_owned()));
    entries.push((base + 0x2_1100, b'D', "memstart_addr".to_owned()));
    entries.push((base + 0x2_1108, b'D', "kimage_voffset".to_owned()));

    let init_start_offset = 0x10_0000usize;
    let init_end_offset = 0x10_4000usize;
    if init_tail_padding.is_some() {
        entries.push((
            base + init_start_offset as u64,
            b'T',
            "_sinittext".to_owned(),
        ));
        entries.push((
            base + init_start_offset as u64 + 0x100,
            b't',
            "init_fn".to_owned(),
        ));
        entries.push((
            base + init_end_offset as u64,
            b'T',
            "__inittext_end".to_owned(),
        ));
        entries.push((
            base + init_end_offset as u64,
            b'D',
            "__initdata_begin".to_owned(),
        ));
    }
    entries.push((base + image_size as u64, b'B', "_end".to_owned()));
    let count = entries.len();

    let mut token_table = Vec::new();
    let mut token_offsets = Vec::with_capacity(256);
    for value in 0u8..=u8::MAX {
        token_offsets.push(u16::try_from(token_table.len()).unwrap());
        token_table.push(if (0x20..=0x7e).contains(&value) {
            value
        } else {
            b'x'
        });
        token_table.push(0);
    }
    let mut token_index = Vec::with_capacity(KALLSYMS_TOKEN_INDEX_SIZE);
    for offset in token_offsets {
        token_index.extend_from_slice(&offset.to_le_bytes());
    }

    let mut names = Vec::new();
    let mut markers = Vec::new();
    for (index, (_, kind, name)) in entries.iter().enumerate() {
        if index.is_multiple_of(256) {
            markers.push(u32::try_from(names.len()).unwrap());
        }
        let mut expanded = Vec::with_capacity(name.len() + 1);
        expanded.push(*kind);
        expanded.extend_from_slice(name.as_bytes());
        names.push(u8::try_from(expanded.len()).unwrap());
        names.extend_from_slice(&expanded);
    }
    let mut marker_bytes = Vec::new();
    for marker in markers {
        marker_bytes.extend_from_slice(&marker.to_le_bytes());
    }
    let mut offsets = Vec::new();
    for (address, _, _) in &entries {
        offsets.extend_from_slice(&u32::try_from(address - base).unwrap().to_le_bytes());
    }
    let sequences = (0..count * 3)
        .map(|index| u8::try_from(index % 251 + 1).unwrap())
        .collect::<Vec<_>>();

    let mut image = vec![0u8; image_size];
    write_u64(&mut image, ARM64_IMAGE_SIZE_OFFSET, image_size as u64).unwrap();
    image[ARM64_IMAGE_MAGIC_OFFSET..ARM64_IMAGE_MAGIC_OFFSET + 4]
        .copy_from_slice(ARM64_IMAGE_MAGIC);

    // Call sites inside kernel_init, load_module, and arm64_memblock_init.
    write_u32(
        &mut image,
        0x1010,
        encode_bl(base + 0x1010, base + 0x1400).unwrap(),
    )
    .unwrap();
    write_u32(
        &mut image,
        0x1110,
        encode_bl(base + 0x1110, base + 0x1500).unwrap(),
    )
    .unwrap();
    write_u32(&mut image, 0x1200, 0xb259_6129).unwrap(); // PAGE_OFFSET = 0xffffff8000000000
    write_u32(&mut image, 0x1204, 0xcb00_0000 | (3 << 16) | (2 << 5) | 1).unwrap();
    write_u32(&mut image, 0x1208, 0xcb00_0000 | (4 << 16) | (3 << 5)).unwrap();
    write_u32(
        &mut image,
        0x120c,
        encode_bl(base + 0x120c, base + 0x1600).unwrap(),
    )
    .unwrap();
    // Sentinel non-zero word at the last text symbol so [0x13000..0x20000) is clean padding.
    write_u32(&mut image, 0x1_1ee0, 0xd65f_03c0).unwrap();

    if let Some(padding) = init_tail_padding {
        assert!(padding <= init_end_offset - init_start_offset);
        let nonzero_end = init_end_offset - padding;
        if nonzero_end > init_start_offset {
            let word_offset = (nonzero_end - 4).max(init_start_offset);
            write_u32(&mut image, word_offset, 0xd65f_03c0).unwrap();
        }
        write_u32(&mut image, init_end_offset, 0xdead_beef).unwrap();
    }

    let banner = b"Linux version 6.1.0-android14-11-g0000000 (builder@host)\0";
    image[0x2_1000..0x2_1000 + banner.len()].copy_from_slice(banner);
    write_u64(&mut image, 0x2_1100, 0x8000_0000).unwrap();
    write_u64(&mut image, 0x2_1108, 0xffff_ffc0_0000_0000).unwrap();

    let mut position = 0x3_0000;
    append_aligned(
        &mut image,
        &mut position,
        &u32::try_from(count).unwrap().to_le_bytes(),
    );
    append_aligned(&mut image, &mut position, &names);
    append_aligned(&mut image, &mut position, &marker_bytes);
    append_aligned(&mut image, &mut position, &token_table);
    append_aligned(&mut image, &mut position, &token_index);
    append_aligned(&mut image, &mut position, &offsets);
    append_aligned(&mut image, &mut position, &base.to_le_bytes());
    append_aligned(&mut image, &mut position, &sequences);
    image
}

fn build_synthetic_arm64_kernel_image() -> Vec<u8> {
    build_synthetic_arm64_kernel_image_with_init(None)
}

#[test]
fn arm64_unpack_inject_and_undo_roundtrip() {
    let original_image = build_synthetic_arm64_kernel_image();
    let module = build_minimal_arm64_module();

    let unpacked = ARM64_BACKEND.unpack(&original_image).unwrap();
    assert_eq!(unpacked.content, original_image);

    let report = crate::patch(
        &original_image,
        &[ModuleInput {
            bytes: module,
            args: "k=1".to_owned(),
            optional: false,
            label: Some("synthetic.ko".to_owned()),
        }],
        &PatchOptions {
            allow_repatch: false,
            verify_after_patch: true,
            override_vermagic: false,
        },
    )
    .unwrap();
    let patched_image = &report.patched_kernel;
    assert!(patched_image.len() > original_image.len());
    assert_eq!(report.modules.len(), 1);
    assert_eq!(
        parse_arm64_image_size(patched_image).unwrap(),
        patched_image.len()
    );

    let unpacked_patched = ARM64_BACKEND.unpack(patched_image).unwrap();
    let patched = open_patched_image(
        &unpacked_patched.content,
        EM_AARCH64,
        ARM64_DESCRIPTOR.container_name,
    )
    .unwrap();
    let restored_content = ARM64_BACKEND
        .undo_capsule_from_content(&unpacked_patched.content, &patched)
        .unwrap();
    let (restored_image, _) = unpacked_patched
        .session
        .repack_restored(restored_content, &patched.record)
        .unwrap();
    assert_eq!(restored_image, original_image);
}

#[test]
fn arm64_omitted_bss_roundtrip_and_repatch() {
    let full_image = build_synthetic_arm64_kernel_image();
    let header_image_size = parse_arm64_image_size(&full_image).unwrap();
    let last_nonzero = full_image
        .iter()
        .rposition(|&byte| byte != 0)
        .expect("synthetic image should be non-empty");
    // Simulate a real GKI Image whose trailing .bss is omitted on disk.
    let truncated_len = (last_nonzero + 0x1000) & !0xfff;
    assert!(truncated_len < header_image_size);
    let raw_kernel = full_image[..truncated_len].to_vec();
    assert_eq!(
        parse_arm64_image_size(&raw_kernel).unwrap(),
        header_image_size
    );

    let module = build_minimal_arm64_module();

    // Patch -> Restore must recover raw_kernel byte-for-byte.
    let report = crate::patch(
        &raw_kernel,
        &[ModuleInput {
            bytes: module.clone(),
            args: "k=1".to_owned(),
            optional: false,
            label: Some("synthetic.ko".to_owned()),
        }],
        &PatchOptions {
            allow_repatch: false,
            verify_after_patch: true,
            override_vermagic: false,
        },
    )
    .unwrap();
    let patched_image = &report.patched_kernel;
    assert_eq!(report.capsule_offset, align_up(header_image_size, 16));
    assert_eq!(
        parse_arm64_image_size(patched_image).unwrap(),
        patched_image.len()
    );

    let restored = crate::restore(patched_image).unwrap();
    assert_eq!(restored.restored_kernel.len(), raw_kernel.len());
    assert_eq!(restored.restored_kernel, raw_kernel);
    assert_eq!(
        restored.original_content_len,
        u64::try_from(raw_kernel.len()).unwrap()
    );

    // Repatch -> Restore must also recover raw_kernel byte-for-byte.
    let repatch_report = crate::patch(
        patched_image,
        &[ModuleInput {
            bytes: module,
            args: "k=2".to_owned(),
            optional: false,
            label: Some("synthetic.ko".to_owned()),
        }],
        &PatchOptions {
            allow_repatch: true,
            verify_after_patch: true,
            override_vermagic: false,
        },
    )
    .unwrap();
    let repatched_image = &repatch_report.patched_kernel;
    assert!(repatch_report.repatched);
    assert_eq!(
        repatch_report.capsule_offset,
        align_up(header_image_size, 16)
    );
    assert_eq!(
        parse_arm64_image_size(repatched_image).unwrap(),
        repatched_image.len()
    );

    let restored_after_repatch = crate::restore(repatched_image).unwrap();
    assert_eq!(
        restored_after_repatch.restored_kernel.len(),
        raw_kernel.len()
    );
    assert_eq!(restored_after_repatch.restored_kernel, raw_kernel);
}

fn build_synthetic_eh_frame_tail() -> Vec<u8> {
    let mut tail = Vec::new();
    let cie_body: [u8; 20] = [
        0x00, 0x00, 0x00, 0x00, // cie_id = 0
        0x01, // version = 1
        b'z', b'R', 0x00, // augmentation = "zR\0"
        0x01, // code_alignment_factor = 1
        0x7c, // data_alignment_factor = -4
        0x1e, // return_address_register = 30
        0x01, // aug_len = 1
        0x1b, // DW_EH_PE_pcrel | DW_EH_PE_sdata4
        0x0c, 0x1f, 0x00, // DW_CFA_def_cfa r31, 0
        0x00, 0x00, 0x00, 0x00, // DW_CFA_nop padding
    ];
    tail.extend_from_slice(&u32::try_from(cie_body.len()).unwrap().to_le_bytes());
    tail.extend_from_slice(&cie_body);

    let fde_offset = tail.len();
    let cie_backptr = u32::try_from(fde_offset + 4).unwrap();
    let mut fde_body = Vec::new();
    fde_body.extend_from_slice(&cie_backptr.to_le_bytes());
    fde_body.extend_from_slice(&0xffff_1000u32.to_le_bytes());
    fde_body.extend_from_slice(&0x0000_0040u32.to_le_bytes());
    fde_body.push(0x00);
    fde_body.extend_from_slice(&[0u8; 7]);
    tail.extend_from_slice(&u32::try_from(fde_body.len()).unwrap().to_le_bytes());
    tail.extend_from_slice(&fde_body);

    tail.extend_from_slice(&0u32.to_le_bytes());
    tail.extend_from_slice(&[0u8; 4]);
    tail
}

#[test]
fn arm64_eh_frame_trailing_roundtrip_and_repatch() {
    let base_image = build_synthetic_arm64_kernel_image();
    let header_image_size = parse_arm64_image_size(&base_image).unwrap();
    let eh_frame_tail = build_synthetic_eh_frame_tail();
    let mut raw_kernel = base_image.clone();
    raw_kernel.extend_from_slice(&eh_frame_tail);
    assert_eq!(
        parse_arm64_image_size(&raw_kernel).unwrap(),
        header_image_size
    );
    assert!(raw_kernel.len() > header_image_size);
    assert!(!raw_kernel.len().is_multiple_of(16));

    let module = build_minimal_arm64_module();

    // 1. unpack + prepare_image check.
    let unpacked = ARM64_BACKEND.unpack(&raw_kernel).unwrap();
    assert_eq!(unpacked.content, raw_kernel);
    let prepared_img = unpacked
        .session
        .prepare_image(&unpacked.content, None)
        .unwrap();
    assert_eq!(prepared_img.layout.content_end(), header_image_size);
    assert_eq!(prepared_img.kernel_total_size, header_image_size);
    assert_eq!(prepared_img.fixup_bounds_size, header_image_size);

    // 2. patch.
    let report = crate::patch(
        &raw_kernel,
        &[ModuleInput {
            bytes: module.clone(),
            args: "k=1".to_owned(),
            optional: false,
            label: Some("synthetic.ko".to_owned()),
        }],
        &PatchOptions {
            allow_repatch: false,
            verify_after_patch: true,
            override_vermagic: false,
        },
    )
    .unwrap();
    let patched_image = &report.patched_kernel;
    let expected_capsule_offset = align_up(raw_kernel.len(), 16);
    assert_eq!(report.capsule_offset, expected_capsule_offset);
    assert_eq!(
        parse_arm64_image_size(patched_image).unwrap(),
        patched_image.len()
    );
    assert_eq!(
        &patched_image[header_image_size..raw_kernel.len()],
        eh_frame_tail.as_slice()
    );
    let meta = recover_arm64_kernel_metadata(&raw_kernel).unwrap();
    let specs = crate::arch::all_symbols(&ARM64_BACKEND);
    let required = RequiredSymbols::resolve(&specs, &meta.kallsyms.symbols).unwrap();
    prepared_img.target.validate_symbols(&required).unwrap();
    assert_eq!(
        prepared_img
            .target
            .reserve_extension(&required, patched_image.len())
            .unwrap(),
        patched_image.len() - header_image_size
    );

    // 3. unpack + open_patched_image on patched image.
    let unpacked_patched = ARM64_BACKEND.unpack(patched_image).unwrap();
    let opened_patched = open_patched_image(
        &unpacked_patched.content,
        EM_AARCH64,
        ARM64_DESCRIPTOR.container_name,
    )
    .unwrap();
    assert_eq!(
        opened_patched.record.original_content_len,
        u64::try_from(raw_kernel.len()).unwrap()
    );

    // 4. repatch.
    let repatch_report = crate::patch(
        patched_image,
        &[ModuleInput {
            bytes: module,
            args: "k=2".to_owned(),
            optional: false,
            label: Some("synthetic.ko".to_owned()),
        }],
        &PatchOptions {
            allow_repatch: true,
            verify_after_patch: true,
            override_vermagic: false,
        },
    )
    .unwrap();
    let repatched_image = &repatch_report.patched_kernel;
    assert!(repatch_report.repatched);
    assert_eq!(repatch_report.capsule_offset, expected_capsule_offset);
    assert_eq!(
        parse_arm64_image_size(repatched_image).unwrap(),
        repatched_image.len()
    );

    // 5. undo_capsule_from_content + repack_restored must match raw_kernel byte-for-byte.
    let unpacked_repatched = ARM64_BACKEND.unpack(repatched_image).unwrap();
    let opened_repatched = open_patched_image(
        &unpacked_repatched.content,
        EM_AARCH64,
        ARM64_DESCRIPTOR.container_name,
    )
    .unwrap();
    let restored_content = ARM64_BACKEND
        .undo_capsule_from_content(&unpacked_repatched.content, &opened_repatched)
        .unwrap();
    let (restored_image, _) = unpacked_repatched
        .session
        .repack_restored(restored_content, &opened_repatched.record)
        .unwrap();
    assert_eq!(restored_image, raw_kernel);
    assert_eq!(
        parse_arm64_image_size(&restored_image).unwrap(),
        header_image_size
    );
}

#[test]
fn arm64_rejects_malformed_trailing_bytes_beyond_image_size() {
    let base_image = build_synthetic_arm64_kernel_image();
    let image_size = parse_arm64_image_size(&base_image).unwrap();

    // 1. Pure zero tail (no CIE/FDE).
    let mut zero_tail = base_image.clone();
    zero_tail.extend_from_slice(&[0u8; 64]);
    let err = ARM64_BACKEND.unpack(&zero_tail).err().unwrap();
    assert!(
        err.to_string()
            .contains("input has unsupported trailing bytes beyond ARM64 image_size")
    );

    // 2. CIE-only tail without any FDE.
    let valid_tail = build_synthetic_eh_frame_tail();
    let mut cie_only = base_image.clone();
    cie_only.extend_from_slice(&valid_tail[..24]);
    cie_only.extend_from_slice(&0u32.to_le_bytes());
    assert!(ARM64_BACKEND.unpack(&cie_only).is_err());

    // 3. Arbitrary garbage tail.
    let mut garbage_tail = base_image.clone();
    garbage_tail.extend_from_slice(b"not-an-eh-frame-payload-at-all!!");
    let err = ARM64_BACKEND.unpack(&garbage_tail).err().unwrap();
    assert!(
        err.to_string()
            .contains("input has unsupported trailing bytes beyond ARM64 image_size")
    );

    // 4. FDE with cie_id pointing to an invalid offset.
    let mut bad_cie_ptr = valid_tail.clone();
    bad_cie_ptr[28..32].copy_from_slice(&16u32.to_le_bytes());
    let mut bad_fde_img = base_image.clone();
    bad_fde_img.extend_from_slice(&bad_cie_ptr);
    assert!(ARM64_BACKEND.unpack(&bad_fde_img).is_err());

    // 5. 64-bit DWARF sentinel (0xffff_ffff).
    let mut dwarf64 = base_image.clone();
    dwarf64.extend_from_slice(&0xffff_ffffu32.to_le_bytes());
    dwarf64.extend_from_slice(&[0u8; 16]);
    assert!(ARM64_BACKEND.unpack(&dwarf64).is_err());

    // 6. Non-zero byte after .eh_frame terminator.
    let mut dirty_post_term = valid_tail.clone();
    *dirty_post_term.last_mut().unwrap() = 0x5a;
    let mut dirty_img = base_image.clone();
    dirty_img.extend_from_slice(&dirty_post_term);
    assert!(ARM64_BACKEND.unpack(&dirty_img).is_err());

    // 7. Truncated record length and truncated body.
    let mut trunc_len = base_image.clone();
    trunc_len.extend_from_slice(&[0x14, 0x00]);
    assert!(ARM64_BACKEND.unpack(&trunc_len).is_err());

    let mut trunc_body = base_image;
    trunc_body.extend_from_slice(&valid_tail[..16]);
    assert!(ARM64_BACKEND.unpack(&trunc_body).is_err());

    // 8. CIE v3 with ULEB128 return_address_register is accepted alongside an FDE.
    let mut v3_tail = Vec::new();
    let cie_v3_body: [u8; 16] = [
        0x00, 0x00, 0x00, 0x00, // cie_id = 0
        0x03, // version = 3
        0x00, // augmentation = ""
        0x01, // code_alignment_factor = 1
        0x7c, // data_alignment_factor = -4
        0x9e, 0x01, // return_address_register ULEB128 = 158
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    v3_tail.extend_from_slice(&u32::try_from(cie_v3_body.len()).unwrap().to_le_bytes());
    v3_tail.extend_from_slice(&cie_v3_body);
    let fde_start = v3_tail.len();
    let fde_back = u32::try_from(fde_start + 4).unwrap();
    v3_tail.extend_from_slice(&16u32.to_le_bytes());
    v3_tail.extend_from_slice(&fde_back.to_le_bytes());
    v3_tail.extend_from_slice(&[0x11; 12]);
    v3_tail.extend_from_slice(&0u32.to_le_bytes());
    let mut v3_img = vec![0u8; image_size];
    v3_img.extend_from_slice(&v3_tail);
    validate_arm64_trailing_bytes(&v3_img, image_size).unwrap();
}

#[test]
fn arm64_prefers_init_tail_cave_and_binds_kernel_init_restore() {
    let original_image = build_synthetic_arm64_kernel_image_with_init(Some(0x3000));
    let module = build_minimal_arm64_module();

    let unpacked = ARM64_BACKEND.unpack(&original_image).unwrap();
    let prepared = unpacked
        .session
        .prepare_image(&unpacked.content, None)
        .unwrap();
    let meta = recover_arm64_kernel_metadata(&unpacked.content).unwrap();
    let specs = crate::arch::all_symbols(&ARM64_BACKEND);
    let required = RequiredSymbols::resolve(&specs, &meta.kallsyms.symbols).unwrap();
    let object = BootstrapObject::parse(BOOTSTRAP_ARM64_OBJECT, EM_AARCH64).unwrap();
    let plan = prepared
        .target
        .analyze_and_plan(
            &unpacked.content,
            &meta.kallsyms.symbols,
            &required,
            object.layout_spec(),
            None,
        )
        .unwrap();
    assert!(
        (0x10_1000..0x10_4000).contains(&plan.code_offset),
        "expected init tail cave in 0x10_1000..0x10_4000, got 0x{:x}",
        plan.code_offset
    );
    assert!(plan.code_offset + plan.code_cave_size <= 0x10_4000);
    assert!(plan.code_offset >= 0x10_1000 + INIT_CAVE_GUARD);

    let defs: BTreeMap<&'static str, u64> = plan.extra_definitions.iter().copied().collect();
    assert_eq!(
        defs["ksu_ext_kernel_init_site"],
        required.image_base() + 0x1010
    );
    assert_eq!(
        defs["ksu_kernel_init_orig_insn"],
        u64::from(read_u32(&original_image, 0x1010).unwrap())
    );

    let report = crate::patch(
        &original_image,
        &[ModuleInput {
            bytes: module,
            args: "k=1".to_owned(),
            optional: false,
            label: Some("synthetic.ko".to_owned()),
        }],
        &PatchOptions {
            allow_repatch: false,
            verify_after_patch: true,
            override_vermagic: false,
        },
    )
    .unwrap();
    assert!((0x10_1000..0x10_4000).contains(&report.bootstrap_offset));
    let cave_detail = report
        .details
        .iter()
        .find(|(label, _)| label == "Bootstrap cave")
        .map(|(_, value)| value.as_str())
        .expect("Bootstrap cave detail");
    assert!(cave_detail.starts_with("init "), "{cave_detail}");

    let restored = crate::restore(&report.patched_kernel).unwrap();
    assert_eq!(restored.restored_kernel, original_image);
}

#[test]
fn arm64_falls_back_to_text_tail_cave_when_init_cave_too_small_or_out_of_range() {
    // 1. Small init tail padding (888 B, like android15-6.6) -> fall back to _etext.
    let small_init_image = build_synthetic_arm64_kernel_image_with_init(Some(888));
    let module = build_minimal_arm64_module();

    let report = crate::patch(
        &small_init_image,
        &[ModuleInput {
            bytes: module,
            args: "k=1".to_owned(),
            optional: false,
            label: Some("synthetic.ko".to_owned()),
        }],
        &PatchOptions {
            allow_repatch: false,
            verify_after_patch: true,
            override_vermagic: false,
        },
    )
    .unwrap();
    assert!(
        report.bootstrap_offset < 0x2_0000,
        "expected fallback to .text tail cave before _etext, got 0x{:x}",
        report.bootstrap_offset
    );
    let cave_detail = report
        .details
        .iter()
        .find(|(label, _)| label == "Bootstrap cave")
        .map(|(_, value)| value.as_str())
        .expect("Bootstrap cave detail");
    assert!(cave_detail.starts_with("text "), "{cave_detail}");
    let restored = crate::restore(&report.patched_kernel).unwrap();
    assert_eq!(restored.restored_kernel, small_init_image);

    // 2. Direct unit checks on find_init_tail_cave: __init_begin fallback,
    // 64B guard, NX __initdata_begin boundary, and +/-128 MiB BL range check.
    let base = 0xffff_ffc0_0800_0000u64;
    let init_begin = 0x4000usize;
    let inittext_end = 0x6000usize;
    let image_size = 0x8000usize;
    let mut image = vec![0u8; image_size];
    write_u32(&mut image, init_begin + 0x100, 0xd65f_03c0).unwrap();
    write_u32(&mut image, inittext_end, 0xdead_beef).unwrap();

    let symbols = SymbolMap::new(vec![
        MapSymbol {
            address: base,
            name: "_text".to_owned(),
        },
        MapSymbol {
            address: base + init_begin as u64,
            name: "__init_begin".to_owned(),
        },
        MapSymbol {
            address: base + inittext_end as u64,
            name: "__inittext_end".to_owned(),
        },
    ])
    .unwrap();

    let call_site = |offset: usize| CallMatch {
        offset,
        address: base + offset as u64,
        len: BlBranch::LENGTH,
        target: base + 0x100,
    };
    let in_range_sites = PatchSites {
        async_call: call_site(0x1000),
        strndup_call: call_site(0x1100),
        memblock_reserve_call: call_site(0x1200),
        page_offset: 0xffff_ff80_0000_0000,
    };

    let (offset, size) = find_init_tail_cave(
        &image,
        image_size,
        &symbols,
        base,
        &in_range_sites,
        0x400,
        TEXT_PADDING_BYTE,
    )
    .unwrap();
    assert_eq!(offset, 0x5000);
    assert_eq!(offset + size, inittext_end);

    let far_sites = PatchSites {
        strndup_call: CallMatch {
            offset: 0x1100,
            address: base - 0x0800_0000,
            len: BlBranch::LENGTH,
            target: base + 0x100,
        },
        ..in_range_sites
    };
    assert!(
        find_init_tail_cave(
            &image,
            image_size,
            &symbols,
            base,
            &far_sites,
            0x400,
            TEXT_PADDING_BYTE,
        )
        .is_err()
    );
}
