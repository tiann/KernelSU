#![allow(clippy::too_many_arguments)]

use super::backend::*;
use super::boot_patched::*;
use super::container::*;
use super::isa::*;
use super::layout::*;
use super::sites::*;

use super::container::stub::*;

use crate::arch::x86_64::layout::{PF_R, PF_X, ProgramSegment};
use crate::arch::{ArchBackend, InjectionTarget, all_symbols};
use crate::bytes::*;
use crate::error::Error;
use crate::kernel::btf::*;
use crate::kernel::layout::*;
use crate::kernel::symbols::*;
use crate::payload::bootstrap::*;
use crate::payload::elf::*;
use crate::payload::restore_record::*;
use crate::types::EM_X86_64;
use std::sync::atomic::AtomicBool;

/// See the arm64 counterpart: the definitions and the object have to
/// agree, because a definition that never reaches the linker is exactly
/// how the capsule magic used to end up wrong.
#[test]
fn bootstrap_definitions_match_the_object() {
    let object = BootstrapObject::parse(BOOTSTRAP_X86_64_OBJECT, EM_X86_64).unwrap();
    let required = RequiredSymbols::synthetic(&crate::arch::all_symbols(&X86_64_BACKEND));
    let definitions = bootstrap_definitions(&BootstrapDefinitions {
        required: &required,
        capsule_offset: 0x31_0000,
        capsule_size: 0x4000,
        module_count: 2,
        capsule_args_offset: 0x100,
        capsule_args_size: 0x20,
        reserve_extension: 0x1000,
        abi: &GKI_ABI,
        printk_address: required.optional("_printk").expect("synthetic").address,
    });
    assert_definition_contract("x86-64", &object, &definitions);
    assert_ne!(definitions["ksu_ext_printk"], 0);

    // The x86-64 bootstrap is a single .text section, so it links
    // combined at one address.
    let code_address = required.image_base() + 0x10_0000;
    let combined = object
        .link(code_address, &definitions, &X86_64_RELOCATOR)
        .expect("combined linking should succeed");
    assert_eq!(combined.entry_address, code_address);
    assert!(
        combined.reserve_wrapper_address >= code_address
            && combined.reserve_wrapper_address < code_address + combined.data.len() as u64
    );
    assert!(
        combined.strndup_adapter_address >= code_address
            && combined.strndup_adapter_address < code_address + combined.data.len() as u64
    );

    // See the arm64 counterpart: a kernel without `printk` still has to
    // link, with the logger pointing at `ksu_no_printk`.
    let required =
        RequiredSymbols::synthetic_without_optionals(&crate::arch::all_symbols(&X86_64_BACKEND));
    let code_address = 0xffff_ff80_0000_0000;
    let printk_address = bootstrap_printk_address(&required, &object, code_address).unwrap();
    let definitions = bootstrap_definitions(&BootstrapDefinitions {
        required: &required,
        capsule_offset: 0x31_0000,
        capsule_size: 0x4000,
        module_count: 2,
        capsule_args_offset: 0x100,
        capsule_args_size: 0x20,
        reserve_extension: 0x1000,
        abi: &GKI_ABI,
        printk_address,
    });
    assert!(required.optional("_printk").is_none());
    assert_definition_contract("x86-64 without printk", &object, &definitions);
    object
        .link(code_address, &definitions, &X86_64_RELOCATOR)
        .expect("a kernel without printk has to stay injectable");
    let fallback_printk = bootstrap_printk_address(&required, &object, code_address).unwrap();
    let mut fallback_defs = definitions;
    fallback_defs.insert("ksu_ext_printk", fallback_printk);
    object
        .link(code_address, &fallback_defs, &X86_64_RELOCATOR)
        .expect("a kernel without printk has to stay injectable (combined)");
}

/// Verify `yaxpeax-x86` CFG decoding accurately handles trailing immediates,
/// near conditional branches, non-branch `0x0f 0xb6` (`movzbl`), `0x66`
/// operand-size overrides, `[ebx+disp32]`, and tail `startup_64` dispatch.
#[test]
fn yaxpeax_cfg_relocates_stub_and_avoids_heuristic_pitfalls() {
    let payload_offset = 0x300usize;
    let tail_start = 0x500usize;
    let stub_end = 0x620usize;
    let mut blob = vec![0x90_u8; stub_end];

    // --- Protected-mode startup_32 at 0x000..0x200 ---
    // 0x00: 81 eb <stub_end:u32>        subl $stub_end, %ebx
    blob[0x00] = 0x81;
    blob[0x01] = 0xeb;
    blob[0x02..0x06].copy_from_slice(&(stub_end as u32).to_le_bytes());
    // 0x06: 0f 85 <rel32 -> 0x20>       jnz 0x20 (near conditional branch in 32-bit mode)
    blob[0x06] = 0x0f;
    blob[0x07] = 0x85;
    blob[0x08..0x0c].copy_from_slice(&(0x20i32 - 0x0c).to_le_bytes());
    // 0x0c: 8b 83 <tail+0x10:u32>       movl tail_data(%ebx), %eax -> BaseRelative ref!
    blob[0x0c] = 0x8b;
    blob[0x0d] = 0x83;
    blob[0x0e..0x12].copy_from_slice(&((tail_start + 0x10) as u32).to_le_bytes());
    // 0x12: 66 b8 0f 85                 movw $0x850f, %ax (16-bit imm must NOT confuse CFG!)
    blob[0x12] = 0x66;
    blob[0x13] = 0xb8;
    blob[0x14] = 0x0f;
    blob[0x15] = 0x85;
    // 0x16: ea <0x200:u32> <0x10:u16>   ljmp $0x10, $startup_64 (protected -> long mode entry)
    blob[0x16] = 0xea;
    blob[0x17..0x1b].copy_from_slice(&(0x200u32).to_le_bytes());
    blob[0x1b..0x1d].copy_from_slice(&(0x10u16).to_le_bytes());
    // 0x20: 0f b6 05 <tail+0x20:u32>    movzbl (disp32), %eax (0f b6 must NOT be treated as branch!)
    blob[0x20] = 0x0f;
    blob[0x21] = 0xb6;
    blob[0x22] = 0x05;
    blob[0x23..0x27].copy_from_slice(&((tail_start + 0x20) as u32).to_le_bytes());
    // 0x27: c3                          ret
    blob[0x27] = 0xc3;

    // --- Long-mode startup_64 at 0x200..0x280 ---
    // 0x200: 81 3d <rel32 -> tail+0x40> <imm32 0x184c2102>  cmpl $0x184c2102, tail+0x40(%rip)
    blob[0x200] = 0x81;
    blob[0x201] = 0x3d;
    let disp: i32 = (tail_start + 0x40) as i32 - 0x20a;
    blob[0x202..0x206].copy_from_slice(&disp.to_le_bytes());
    blob[0x206..0x20a].copy_from_slice(&0x184c_2102_u32.to_le_bytes());
    // 0x20a: 48 8d 05 <rel32 -> tail+0x60>                 leaq tail+0x60(%rip), %rax
    blob[0x20a] = 0x48;
    blob[0x20b] = 0x8d;
    blob[0x20c] = 0x05;
    let lea_disp: i32 = (tail_start + 0x60) as i32 - 0x211;
    blob[0x20d..0x211].copy_from_slice(&lea_disp.to_le_bytes());
    // 0x211: b9 <0x500:u32>                                movl $0x500, %ecx
    blob[0x211] = 0xb9;
    blob[0x212..0x216].copy_from_slice(&0x500u32.to_le_bytes());
    // 0x216: 48 c1 e9 03                                   shrq $3, %rcx
    blob[0x216..0x21a].copy_from_slice(&[0x48, 0xc1, 0xe9, 0x03]);
    // 0x21a: f3 48 a5                                      rep movsq
    blob[0x21a..0x21d].copy_from_slice(&[0xf3, 0x48, 0xa5]);
    // 0x21d: ff e0                                         jmp *%rax (dispatches to tail+0x60!)
    blob[0x21d] = 0xff;
    blob[0x21e] = 0xe0;

    // --- Tail code at tail_start + 0x60 = 0x560 ---
    // 0x560: 48 8d 3d <rel32 -> head 0x280>                leaq 0x280(%rip), %rdi (tail -> head ref!)
    blob[0x560] = 0x48;
    blob[0x561] = 0x8d;
    blob[0x562] = 0x3d;
    let back_disp: i32 = 0x280i32 - 0x567;
    blob[0x563..0x567].copy_from_slice(&back_disp.to_le_bytes());
    // 0x567: c3                                            ret
    blob[0x567] = 0xc3;

    let analysis = analyze_stub_cfg(&blob, payload_offset, tail_start, stub_end).unwrap();
    assert_eq!(analysis.stub_end_immediates, vec![0x02]);
    assert_eq!(analysis.copy_count_position, Some(0x212));
    let positions: Vec<(usize, ReferenceKind, bool)> = analysis
        .references
        .iter()
        .map(|r| (r.position, r.kind, r.target_in_tail))
        .collect();
    assert!(
        positions.contains(&(0x0e, ReferenceKind::BaseRelative, true)),
        "{positions:?}"
    );
    assert!(
        positions.contains(&(0x202, ReferenceKind::RipRelative, true)),
        "{positions:?}"
    );
    assert!(
        positions.contains(&(0x20d, ReferenceKind::RipRelative, true)),
        "{positions:?}"
    );
    assert!(
        positions.contains(&(0x563, ReferenceKind::RipRelative, false)),
        "{positions:?}"
    );
    assert!(!positions.iter().any(|(pos, _, _)| *pos == 0x23));
}

#[test]
fn yaxpeax_cfg_follows_lret_transitions_and_stub_end_boundary() {
    let payload_offset = 0x300usize;
    let tail_start = 0x500usize;
    let stub_end = 0x620usize;
    let mut blob = vec![0x90_u8; stub_end];

    // --- Protected-mode startup_32 at 0x000..0x200 ---
    // 0x00: 6a 08                        push $0x8
    blob[0x00..0x02].copy_from_slice(&[0x6a, 0x08]);
    // 0x02: 8d 85 <0x20:u32>             leal 0x20(%ebp), %eax
    blob[0x02..0x04].copy_from_slice(&[0x8d, 0x85]);
    blob[0x04..0x08].copy_from_slice(&0x20u32.to_le_bytes());
    // 0x08: 50                           push %eax
    blob[0x08] = 0x50;
    // 0x09: cb                           lret (continues at 0x20)
    blob[0x09] = 0xcb;
    // 0x20: 81 eb <stub_end:u32>         subl $stub_end, %ebx
    blob[0x20..0x22].copy_from_slice(&[0x81, 0xeb]);
    blob[0x22..0x26].copy_from_slice(&(stub_end as u32).to_le_bytes());
    // 0x26: 8d 83 <stub_end:u32>         leal _end(%ebx), %eax (exact stub_end boundary)
    blob[0x26..0x28].copy_from_slice(&[0x8d, 0x83]);
    blob[0x28..0x2c].copy_from_slice(&(stub_end as u32).to_le_bytes());
    // 0x2c: ea <0x200:u32> <0x10:u16>    ljmp $0x10, $startup_64
    blob[0x2c] = 0xea;
    blob[0x2d..0x31].copy_from_slice(&0x200u32.to_le_bytes());
    blob[0x31..0x33].copy_from_slice(&0x10u16.to_le_bytes());

    // --- Long-mode startup_64 at 0x200..0x300 ---
    // 0x200: 6a 10                       push $0x10
    blob[0x200..0x202].copy_from_slice(&[0x6a, 0x10]);
    // 0x202: 48 8d 05 03 00 00 00        leaq 0x3(%rip), %rax -> 0x20c
    blob[0x202..0x209].copy_from_slice(&[0x48, 0x8d, 0x05, 0x03, 0x00, 0x00, 0x00]);
    // 0x209: 50                          push %rax
    blob[0x209] = 0x50;
    // 0x20a: 48 cb                       lretq (reloads %cs and continues at 0x20c)
    blob[0x20a..0x20c].copy_from_slice(&[0x48, 0xcb]);
    // 0x20c: 48 8d 35 <rel32 -> stub_end> leaq _end(%rip), %rsi (exact stub_end boundary)
    blob[0x20c..0x20f].copy_from_slice(&[0x48, 0x8d, 0x35]);
    let end_disp: i32 = stub_end as i32 - 0x213;
    blob[0x20f..0x213].copy_from_slice(&end_disp.to_le_bytes());
    // 0x213: b9 <0x600:u32>              movl $0x600, %ecx
    blob[0x213] = 0xb9;
    blob[0x214..0x218].copy_from_slice(&0x600u32.to_le_bytes());
    // 0x218: 48 c1 e9 03                 shrq $3, %rcx
    blob[0x218..0x21c].copy_from_slice(&[0x48, 0xc1, 0xe9, 0x03]);
    // 0x21c: f3 48 a5                    rep movsq
    blob[0x21c..0x21f].copy_from_slice(&[0xf3, 0x48, 0xa5]);
    // 0x21f: 6a 10                       push $0x10
    blob[0x21f..0x221].copy_from_slice(&[0x6a, 0x10]);
    // 0x221: 48 8d 85 <0x560:u32>        leaq .Lrelocated(%rbp), %rax
    blob[0x221..0x224].copy_from_slice(&[0x48, 0x8d, 0x85]);
    blob[0x224..0x228].copy_from_slice(&0x560u32.to_le_bytes());
    // 0x228: 50                          push %rax
    blob[0x228] = 0x50;
    // 0x229: 48 cb                       lretq (dispatches to tail 0x560)
    blob[0x229..0x22b].copy_from_slice(&[0x48, 0xcb]);

    // --- Tail code at 0x560 ---
    // 0x560: 48 8d 3d <rel32 -> 0x280>   leaq 0x280(%rip), %rdi
    blob[0x560..0x563].copy_from_slice(&[0x48, 0x8d, 0x3d]);
    let back_disp: i32 = 0x280i32 - 0x567;
    blob[0x563..0x567].copy_from_slice(&back_disp.to_le_bytes());
    // 0x567: c3                          ret
    blob[0x567] = 0xc3;

    let analysis = analyze_stub_cfg(&blob, payload_offset, tail_start, stub_end).unwrap();
    assert_eq!(analysis.stub_end_immediates, vec![0x22]);
    assert_eq!(analysis.copy_count_position, Some(0x214));
    let positions: Vec<(usize, ReferenceKind, bool)> = analysis
        .references
        .iter()
        .map(|r| (r.position, r.kind, r.target_in_tail))
        .collect();
    assert!(
        positions.contains(&(0x28, ReferenceKind::BaseRelative, true)),
        "{positions:?}"
    );
    assert!(
        positions.contains(&(0x20f, ReferenceKind::RipRelative, true)),
        "{positions:?}"
    );
    assert!(
        positions.contains(&(0x224, ReferenceKind::BaseRelative, true)),
        "{positions:?}"
    );
    assert!(
        positions.contains(&(0x563, ReferenceKind::RipRelative, false)),
        "{positions:?}"
    );
}

/// The Linux 5.10/5.15 startup_64 five-level trampoline pushes the static
/// return address (0x298) below a pushed CS selector and a dynamic target
/// (`lea rax,[rax+0x1000]; push rax`) before executing `retfq`.  When the
/// target is unresolved the CFG must still follow the static successor to
/// 0x298 and reach the copy loop that follows it.
#[test]
fn cfg_follows_unresolved_lret_trampoline_to_copy_loop() {
    let payload_offset = 0x300usize;
    let tail_start = 0x500usize;
    let stub_end = 0x620usize;
    let mut blob = vec![0x90_u8; stub_end];

    // 0x284: lea rdi, [rip+0xd] -> 0x298 (static return address)
    blob[0x284..0x28b].copy_from_slice(&[0x48, 0x8d, 0x3d, 0x0d, 0x00, 0x00, 0x00]);
    // 0x28b: push %rdi
    blob[0x28b] = 0x57;
    // 0x28c: push $0x8 (CS selector)
    blob[0x28c..0x28e].copy_from_slice(&[0x6a, 0x08]);
    // 0x28e: lea rax, [rax+0x1000] (dynamic target)
    blob[0x28e..0x295].copy_from_slice(&[0x48, 0x8d, 0x80, 0x00, 0x10, 0x00, 0x00]);
    // 0x295: push %rax
    blob[0x295] = 0x50;
    // 0x296: retfq -> unresolved target, CS 0x8, returns to 0x298
    blob[0x296..0x298].copy_from_slice(&[0x48, 0xcb]);

    // 0x298: movl $0x600, %ecx; shrq $3, %rcx; std; rep movsq
    blob[0x298] = 0xb9;
    blob[0x299..0x29d].copy_from_slice(&0x600u32.to_le_bytes());
    blob[0x29d..0x2a1].copy_from_slice(&[0x48, 0xc1, 0xe9, 0x03]);
    blob[0x2a1] = 0xfd;
    blob[0x2a2..0x2a5].copy_from_slice(&[0xf3, 0x48, 0xa5]);
    // 0x2a5: lea 0x540(%rip), %rsi (rip-relative reference into the tail)
    blob[0x2a5..0x2a8].copy_from_slice(&[0x48, 0x8d, 0x35]);
    let tail_disp: i32 = (tail_start + 0x40) as i32 - 0x2ac;
    blob[0x2a8..0x2ac].copy_from_slice(&tail_disp.to_le_bytes());
    // 0x2ac: jmp *%rsi (enter the stub tail at 0x540)
    blob[0x2ac..0x2ae].copy_from_slice(&[0xff, 0xe6]);
    blob[tail_start + 0x40] = 0xc3;

    let analysis = analyze_stub_cfg(&blob, payload_offset, tail_start, stub_end).unwrap();
    assert_eq!(
        analysis.copy_count_position,
        Some(0x299),
        "CFG must reach the copy loop after the unresolved lret trampoline"
    );
    let positions: Vec<(usize, ReferenceKind, bool)> = analysis
        .references
        .iter()
        .map(|r| (r.position, r.kind, r.target_in_tail))
        .collect();
    assert!(
        positions.contains(&(0x2a8, ReferenceKind::RipRelative, true)),
        "the rip-relative ref after the lret must be collected: {positions:?}"
    );
}

#[test]
fn pad_gzip_and_lz4_legacy_exact_gaps() {
    let mut raw = vec![0_u8; 0x3000];
    for (i, byte) in raw.iter_mut().enumerate() {
        *byte = ((i * 73 + (i >> 5) * 19) & 0xff) as u8;
    }
    for format in [PayloadFormat::Gzip, PayloadFormat::Lz4Legacy] {
        let compressed = compress_payload(format, &raw).unwrap();
        assert_eq!(decompress_payload(format, &compressed).unwrap(), raw);
        for gap in [0usize, 1, 2, 3, 15, 16, 270, 4096] {
            let target_len = compressed.len() + gap;
            let padded = pad_payload_exact(format, &raw, &compressed, target_len)
                .unwrap()
                .unwrap_or_else(|| panic!("{format:?} failed to pad by {gap} bytes"));
            assert_eq!(padded.len(), target_len, "{format:?} gap={gap}");
            let decoded = decompress_payload(format, &padded).unwrap();
            assert_eq!(decoded, raw, "{format:?} decode mismatch gap={gap}");
        }
    }
}

#[test]
fn zero_shift_and_cfg_multi_round_restore_have_no_page_leak() {
    let setup_size = 0x1000usize;
    let payload_offset = 0x300usize;
    let mut raw_content = vec![0_u8; 0x3000];
    let mut x = 0x1234_5678_u32;
    for byte in &mut raw_content[..0x1800] {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        *byte = (x >> 16) as u8;
    }

    for format in [PayloadFormat::Gzip, PayloadFormat::Lz4Legacy] {
        let payload = compress_payload(format, &raw_content).unwrap();
        let tail_len = 0x100usize;
        let tail_start = payload_offset + payload.len();
        let stub_end = tail_start + tail_len;

        let mut bz = vec![0_u8; setup_size + stub_end];
        // Minimal valid x86 bzImage setup header
        write_u32(&mut bz, SYSSIZE_OFFSET, stub_end.div_ceil(16) as u32).unwrap();
        bz[SETUP_SECTS_OFFSET] = ((setup_size / 512) - 1) as u8;
        bz[BOOT_FLAG_OFFSET..BOOT_FLAG_OFFSET + 2].copy_from_slice(&BOOT_FLAG.to_le_bytes());
        bz[HEADER_MAGIC_OFFSET..HEADER_MAGIC_OFFSET + 4].copy_from_slice(HEADER_MAGIC);
        bz[HEADER_VERSION_OFFSET..HEADER_VERSION_OFFSET + 2]
            .copy_from_slice(&MINIMUM_HEADER_VERSION.to_le_bytes());
        write_u32(&mut bz, PAYLOAD_OFFSET_OFFSET, payload_offset as u32).unwrap();
        write_u32(&mut bz, PAYLOAD_LENGTH_OFFSET, payload.len() as u32).unwrap();
        let orig_init_size = 0x40_0000usize;
        write_u32(&mut bz, INIT_SIZE_OFFSET, orig_init_size as u32).unwrap();

        let blob = &mut bz[setup_size..];
        // startup_32 at 0x00: subl $stub_end, %ebx ; movl tail_data(%ebx), %eax ; ljmp $0x10, $0x200
        blob[0x00] = 0x81;
        blob[0x01] = 0xeb;
        blob[0x02..0x06].copy_from_slice(&(stub_end as u32).to_le_bytes());
        blob[0x06] = 0x8b;
        blob[0x07] = 0x83;
        blob[0x08..0x0c].copy_from_slice(&((tail_start + 0x20) as u32).to_le_bytes());
        blob[0x0c] = 0xea;
        blob[0x0d..0x11].copy_from_slice(&0x200u32.to_le_bytes());
        blob[0x11..0x13].copy_from_slice(&0x10u16.to_le_bytes());
        // startup_64 at 0x200: movl $copy_len, %ecx ; shrq $3, %rcx ; rep movsq ; leaq tail+0x40(%rip), %rax ; jmp *%rax
        blob[0x200] = 0xb9;
        blob[0x201..0x205].copy_from_slice(&(tail_start as u32).to_le_bytes());
        blob[0x205..0x209].copy_from_slice(&[0x48, 0xc1, 0xe9, 0x03]);
        blob[0x209..0x20c].copy_from_slice(&[0xf3, 0x48, 0xa5]);
        blob[0x20c] = 0x48;
        blob[0x20d] = 0x8d;
        blob[0x20e] = 0x05;
        let jmp_disp = (tail_start + 0x40) as i32 - 0x213;
        blob[0x20f..0x213].copy_from_slice(&jmp_disp.to_le_bytes());
        blob[0x213] = 0xff;
        blob[0x214] = 0xe0;

        blob[payload_offset..tail_start].copy_from_slice(&payload);
        // Tail holds lengths at tail_start+0x10 and entry code at tail_start+0x40
        write_u32(blob, tail_start + 0x10, payload.len() as u32).unwrap();
        write_u32(blob, tail_start + 0x14, raw_content.len() as u32).unwrap();
        blob[tail_start + 0x40] = 0xc3;

        let orig_header = BzImageHeader::parse(&bz).unwrap();
        let orig_state = X86ContainerState {
            original_syssize: orig_header.syssize as u32,
            original_init_size: orig_header.init_size as u32,
            original_payload_length: orig_header.payload_length as u32,
            original_tail_bytes_after_payload: tail_len as u32,
        };

        // 1. Shrink/same-size payload -> zero-shift fast path.
        let mut smaller = raw_content.clone();
        smaller[..0x1000].fill(0);
        let small_payload = compress_payload(format, &smaller).unwrap();
        assert!(small_payload.len() < payload.len());
        let (zs_image, zs_mode) = build_bz_image_with_request(&BzImageBuildRequest {
            original: &bz,
            header: &orig_header,
            format,
            old_content_length: raw_content.len(),
            new_content: &smaller,
            new_payload: &small_payload,
            old_tail_padding: 0,
            restore_target: None,
        })
        .unwrap();
        assert_eq!(zs_mode, "zero-shift");
        assert_eq!(zs_image.len(), bz.len());
        let zs_hdr = BzImageHeader::parse(&zs_image).unwrap();
        assert_eq!(
            decompress_payload(
                format,
                get_slice(&zs_image, zs_hdr.payload_start(), zs_hdr.payload_length).unwrap(),
            )
            .unwrap(),
            smaller
        );

        // 2. Grow payload -> cfg-relocate shifts tail by +4096.
        let mut grown = raw_content.clone();
        for i in 0..0x2000usize {
            grown.push((((i * 97) ^ (i >> 3)) & 0xff) as u8);
        }
        let grown_payload = compress_payload(format, &grown).unwrap();
        let (p1, mode1) = build_bz_image_with_request(&BzImageBuildRequest {
            original: &bz,
            header: &orig_header,
            format,
            old_content_length: raw_content.len(),
            new_content: &grown,
            new_payload: &grown_payload,
            old_tail_padding: 0,
            restore_target: None,
        })
        .unwrap();
        assert_eq!(mode1, "cfg-relocate");
        let p1_hdr = BzImageHeader::parse(&p1).unwrap();
        let p1_pad = (p1.len() - p1_hdr.setup_size)
            - (p1_hdr.payload_offset + p1_hdr.payload_length)
            - usize::try_from(orig_state.original_tail_bytes_after_payload).unwrap();
        assert!(p1_hdr.init_size >= orig_init_size);

        // 3. Re-patch with an even slightly different payload that fits in existing slack -> zero-shift!
        let (repatched, repatch_mode) = build_bz_image_with_request(&BzImageBuildRequest {
            original: &p1,
            header: &p1_hdr,
            format,
            old_content_length: grown.len(),
            new_content: &grown,
            new_payload: &grown_payload,
            old_tail_padding: p1_pad,
            restore_target: None,
        })
        .unwrap();
        assert_eq!(repatch_mode, "zero-shift");
        assert_eq!(repatched, p1);

        // 4. Restore back to clean image -> 0 extra 4 KiB page leak, exact original syssize & init_size.
        let (restored, _restore_mode) = build_bz_image_with_request(&BzImageBuildRequest {
            original: &p1,
            header: &p1_hdr,
            format,
            old_content_length: grown.len(),
            new_content: &raw_content,
            new_payload: &payload,
            old_tail_padding: p1_pad,
            restore_target: Some((
                orig_state.original_payload_length as usize,
                orig_state.original_init_size as usize,
            )),
        })
        .unwrap();
        assert_eq!(restored.len(), bz.len(), "{format:?}: page leak on restore");
        let rest_hdr = BzImageHeader::parse(&restored).unwrap();
        assert_eq!(rest_hdr.syssize, orig_header.syssize);
        assert_eq!(rest_hdr.init_size, orig_header.init_size);
    }
}

#[test]
fn find_memblock_reserve_call_handles_early_and_setup_arch() {
    let base = 0xffff_ffff_8100_0000u64;
    let memblock_reserve_va = base + 0x1000;
    let early_reserve_va = base + 0x200;
    let setup_arch_va = base + 0x400;
    let reserve_end_va = base + 0x900;

    let mut content = vec![0x90_u8; 0x800];
    let layout = identity_layout(content.len());

    let write_call = |buf: &mut [u8], off: usize, target_va: u64| {
        let site_va = base + off as u64;
        let bytes = CallRel32::encode(site_va, target_va).unwrap();
        buf[off..off + 5].copy_from_slice(&bytes);
    };

    // Case 1: early_reserve_memory exists with a single call to memblock_reserve.
    write_call(&mut content, 0x220, memblock_reserve_va);
    // Multiple calls inside setup_arch: one unrelated, one near lea __end_of_kernel_reserve(%rip).
    write_call(&mut content, 0x410, memblock_reserve_va);
    // 0x440: 48 8d 05 <disp32 to reserve_end_va>
    content[0x440] = 0x48;
    content[0x441] = 0x8d;
    content[0x442] = 0x05;
    let disp = (reserve_end_va as i64 - (base + 0x447) as i64) as i32;
    content[0x443..0x447].copy_from_slice(&disp.to_le_bytes());
    write_call(&mut content, 0x450, memblock_reserve_va);

    let base_symbols = vec![
        MapSymbol {
            address: base,
            name: "_text".into(),
        },
        MapSymbol {
            address: base + 0x10,
            name: "_stext".into(),
        },
        MapSymbol {
            address: setup_arch_va,
            name: "setup_arch".into(),
        },
        MapSymbol {
            address: base + 0x100,
            name: "kernel_init".into(),
        },
        MapSymbol {
            address: base + 0x120,
            name: "async_synchronize_full".into(),
        },
        MapSymbol {
            address: base + 0x140,
            name: "load_module".into(),
        },
        MapSymbol {
            address: base + 0x160,
            name: "strndup_user".into(),
        },
        MapSymbol {
            address: base + 0x170,
            name: "text_poke_early".into(),
        },
        MapSymbol {
            address: base + 0x180,
            name: "vmalloc".into(),
        },
        MapSymbol {
            address: base + 0x1a0,
            name: "memcpy".into(),
        },
        MapSymbol {
            address: base + 0x1c0,
            name: "kstrdup".into(),
        },
        MapSymbol {
            address: base + 0x1e0,
            name: "linux_banner".into(),
        },
        MapSymbol {
            address: base + 0x1f0,
            name: "page_offset_base".into(),
        },
        MapSymbol {
            address: base + 0x1f8,
            name: "phys_base".into(),
        },
        MapSymbol {
            address: reserve_end_va,
            name: "__end_of_kernel_reserve".into(),
        },
        MapSymbol {
            address: memblock_reserve_va,
            name: "memblock_reserve".into(),
        },
        MapSymbol {
            address: base + 0x7e0,
            name: "_etext".into(),
        },
        MapSymbol {
            address: base + 0x7f0,
            name: "_end".into(),
        },
    ];

    let mut early_list = base_symbols.clone();
    early_list.push(MapSymbol {
        address: early_reserve_va,
        name: "early_reserve_memory".into(),
    });
    early_list.sort_by_key(|s| s.address);
    let symbols_early = SymbolMap::new(early_list).unwrap();
    let req_early =
        RequiredSymbols::resolve(&crate::arch::all_symbols(&X86_64_BACKEND), &symbols_early)
            .unwrap();
    let m1 = find_memblock_reserve_call(&layout, &content, &symbols_early, &req_early).unwrap();
    assert_eq!(m1.offset, 0x220);

    // Case 2: early_reserve_memory inlined -> fallback to setup_arch disambiguation.
    let mut inlined_list = base_symbols;
    inlined_list.sort_by_key(|s| s.address);
    let symbols_inlined = SymbolMap::new(inlined_list).unwrap();
    let req_inlined =
        RequiredSymbols::resolve(&crate::arch::all_symbols(&X86_64_BACKEND), &symbols_inlined)
            .unwrap();
    let m2 = find_memblock_reserve_call(&layout, &content, &symbols_inlined, &req_inlined).unwrap();
    assert_eq!(m2.offset, 0x450);
}

type SyntheticBtfStruct<'a> = (&'a str, u32, &'a [(&'a str, u32, u32)]);

fn make_synthetic_btf(extra_structs: &[SyntheticBtfStruct<'_>]) -> Vec<u8> {
    // BTF header (24 bytes) + type section + string section
    let mut strings = vec![0u8];
    let mut add_str = |s: &str| -> u32 {
        let off = strings.len() as u32;
        strings.extend_from_slice(s.as_bytes());
        strings.push(0);
        off
    };
    let mut types = Vec::<u8>::new();
    // Type 1: s32 (4 bytes)
    let s32_name = add_str("s32");
    types.extend_from_slice(&s32_name.to_le_bytes());
    types.extend_from_slice(&(u32::from(BTF_KIND_INT) << 24).to_le_bytes());
    types.extend_from_slice(&4u32.to_le_bytes());
    types.extend_from_slice(&((BTF_INT_SIGNED << 24) | 32).to_le_bytes());
    // Type 2: void * (8 bytes ptr -> type 0)
    types.extend_from_slice(&0u32.to_le_bytes());
    types.extend_from_slice(&(u32::from(BTF_KIND_PTR) << 24).to_le_bytes());
    types.extend_from_slice(&0u32.to_le_bytes());
    // Type 3: u8 (1 byte)
    let u8_name = add_str("u8");
    types.extend_from_slice(&u8_name.to_le_bytes());
    types.extend_from_slice(&(u32::from(BTF_KIND_INT) << 24).to_le_bytes());
    types.extend_from_slice(&1u32.to_le_bytes());
    types.extend_from_slice(&8u32.to_le_bytes());

    for &(struct_name, struct_size, fields) in extra_structs {
        let name_off = add_str(struct_name);
        let info = (u32::from(BTF_KIND_STRUCT) << 24) | (fields.len() as u32);
        types.extend_from_slice(&name_off.to_le_bytes());
        types.extend_from_slice(&info.to_le_bytes());
        types.extend_from_slice(&struct_size.to_le_bytes());
        for &(fname, ftype, fbit_off) in fields {
            let fn_off = add_str(fname);
            types.extend_from_slice(&fn_off.to_le_bytes());
            types.extend_from_slice(&ftype.to_le_bytes());
            types.extend_from_slice(&fbit_off.to_le_bytes());
        }
    }

    let mut blob = Vec::new();
    blob.extend_from_slice(&0xeb9f_u16.to_le_bytes()); // BTF_MAGIC
    blob.push(1); // version
    blob.push(0); // flags
    blob.extend_from_slice(&24u32.to_le_bytes()); // hdr_len
    blob.extend_from_slice(&0u32.to_le_bytes()); // type_off
    blob.extend_from_slice(&(types.len() as u32).to_le_bytes()); // type_len
    blob.extend_from_slice(&(types.len() as u32).to_le_bytes()); // str_off
    blob.extend_from_slice(&(strings.len() as u32).to_le_bytes()); // str_len
    blob.extend_from_slice(&types);
    blob.extend_from_slice(&strings);
    blob
}

#[test]
fn boot_patched_ranges_uses_btf_and_excludes_new_sections() {
    const BASE: u64 = 0xffff_ffff_8100_0000;
    let mut content = vec![0x90_u8; 0x8000];
    // Two candidate caves in .text: 0x1000..0x1800 and 0x2000..0x2800
    content[0x1000..0x1800].fill(TEXT_PADDING_BYTE);
    content[0x2000..0x2800].fill(TEXT_PADDING_BYTE);
    content[0x3000..0x3800].fill(TEXT_PADDING_BYTE);

    // Synthetic 16-byte custom alt_instr at 0x6000: instr_offset @ +0, instrlen @ +14, replacementlen @ +15
    let alt_off = 0x6000usize;
    let alt_disp = 0x1100i32 - alt_off as i32;
    write_u32(&mut content, alt_off, alt_disp as u32).unwrap();
    content[alt_off + 14] = 8;
    content[alt_off + 15] = 8;

    // __start_ibt_endbr_seal points into 0x2100 inside second cave
    let ibt_off = 0x6100usize;
    let ibt_disp = 0x2100i32 - ibt_off as i32;
    write_u32(&mut content, ibt_off, ibt_disp as u32).unwrap();

    let btf_bytes = make_synthetic_btf(&[(
        "alt_instr",
        16,
        &[
            ("instr_offset", 1, 0),
            ("instrlen", 3, 14 * 8),
            ("replacementlen", 3, 15 * 8),
        ],
    )]);
    let btf = KernelBtf {
        file_offset: 0,
        size: btf_bytes.len(),
        type_count: 4,
        pointer_size: 8,
        blob: btf_bytes,
        ..Default::default()
    };
    let alt_layout = btf
        .struct_layout("alt_instr", &["instr_offset", "instrlen", "replacementlen"])
        .unwrap();
    assert_eq!(alt_layout.size, 16);
    assert_eq!(alt_layout.fields["instrlen"].offset, 14);

    let symbols = SymbolMap::new(vec![
        MapSymbol {
            address: BASE,
            name: "_stext".into(),
        },
        MapSymbol {
            address: BASE + 0x5000,
            name: "_etext".into(),
        },
        MapSymbol {
            address: BASE + alt_off as u64,
            name: "__alt_instructions".into(),
        },
        MapSymbol {
            address: BASE + (alt_off + 16) as u64,
            name: "__alt_instructions_end".into(),
        },
        MapSymbol {
            address: BASE + ibt_off as u64,
            name: "__start_ibt_endbr_seal".into(),
        },
        MapSymbol {
            address: BASE + (ibt_off + 4) as u64,
            name: "__stop_ibt_endbr_seal".into(),
        },
        MapSymbol {
            address: BASE + 0x3000,
            name: "hypercall_page".into(),
        },
    ])
    .unwrap();
    let layout = identity_layout(content.len());
    let boot_patched = BootPatchedRanges::collect(&layout, &content, &symbols, BASE, Some(&btf));
    assert!(boot_patched.overlaps(0x1000, 0x1200));
    assert!(boot_patched.overlaps(0x2000, 0x2200));
    assert!(boot_patched.overlaps(0x3100, 0x3200));
}

/// A cave must not land inside a symbol that merely *starts* before the
/// padding run.  `srso_alias_return_thunk` covers a megabyte of `cc`
/// padding that the SRSO mitigation rewrites at boot, so a cave placed
/// there is filled with `int3` before the kernel ever calls it.
#[test]
fn text_cave_avoids_runtime_patched_thunk_padding() {
    const BASE: u64 = 0xffff_ffff_8100_0000;
    let mut content = vec![0x90_u8; 0x5000];
    content[0x1000..0x2000].fill(TEXT_PADDING_BYTE);
    let symbols = SymbolMap::new(vec![
        MapSymbol {
            address: BASE + 0x800,
            name: "wide_thunk".into(),
        },
        MapSymbol {
            address: BASE + 0x1800,
            name: "after".into(),
        },
        MapSymbol {
            address: BASE + 0x3000,
            name: "later".into(),
        },
    ])
    .unwrap();
    let text_start = MapSymbol {
        address: BASE,
        name: "_stext".into(),
    };
    let text_end = MapSymbol {
        address: BASE + 0x4800,
        name: "_etext".into(),
    };
    let layout = identity_layout(content.len());
    let (cave, available) = find_x86_text_cave(
        &layout,
        &content,
        &symbols,
        BASE,
        &text_start,
        &text_end,
        0x100,
    )
    .unwrap();
    assert!(cave >= 0x800 + 64, "cave 0x{cave:x} overlaps wide_thunk");
    assert_eq!(cave + available, 0x2000);
}

/// A layout whose content offsets and memory offsets coincide, which is what
/// the hand-built `content` buffers in these tests assume.
fn identity_layout(size: usize) -> KernelImageLayout {
    KernelImageLayout {
        segments: vec![ProgramSegment {
            file_offset: 0,
            memory_offset: 0,
            file_size: size as u64,
            memory_size: size as u64,
            flags: PF_R | PF_X,
        }],
        kernel_total_size: size as u64,
    }
}

/// The cave search works on the decompressed image, whose segments are not
/// necessarily stored at their load offsets.  Treating a content offset as
/// an address put the bootstrap at the wrong RIP.
#[test]
fn text_cave_tracks_decompressed_program_segments() {
    const BASE: u64 = 0xffff_ffff_8100_0000;
    const SHIFT: usize = 0x2000;
    let mut content = vec![0x90_u8; 0x8000];
    content[SHIFT + 0x1000..SHIFT + 0x2000].fill(TEXT_PADDING_BYTE);
    let symbols = SymbolMap::new(vec![
        MapSymbol {
            address: BASE + 0x800,
            name: "func".into(),
        },
        MapSymbol {
            address: BASE + 0x2800,
            name: "later".into(),
        },
    ])
    .unwrap();
    let text_start = MapSymbol {
        address: BASE,
        name: "_stext".into(),
    };
    let text_end = MapSymbol {
        address: BASE + 0x4000,
        name: "_etext".into(),
    };
    let layout = KernelImageLayout {
        segments: vec![ProgramSegment {
            file_offset: SHIFT as u64,
            memory_offset: 0,
            file_size: 0x5000,
            memory_size: 0x5000,
            flags: PF_R | PF_X,
        }],
        kernel_total_size: 0x5000,
    };
    let (cave, _) = find_x86_text_cave(
        &layout,
        &content,
        &symbols,
        BASE,
        &text_start,
        &text_end,
        0x100,
    )
    .unwrap();
    assert_eq!(cave, SHIFT + 0x1000);
    assert_eq!(layout.address_of(cave, BASE), Some(BASE + 0x1000));
}

/// The module fixup path, without needing a kernel image: the embedded
/// bootstrap object is a real `ET_REL` full of relocations against symbols
/// a module would import.
#[test]
fn collects_fixups_from_an_et_rel_object() {
    let base = 0xffff_ffff_8100_0000;
    let symbols = SymbolMap::new(vec![MapSymbol {
        address: base + 0x1000,
        name: "ksu_image_base".into(),
    }])
    .unwrap();
    let analysis = collect_module_fixups(
        BOOTSTRAP_X86_64_OBJECT,
        &symbols,
        base,
        BOOTSTRAP_X86_64_OBJECT.len(),
        EM_X86_64,
        &ExportedSymbolMap::new(),
    )
    .unwrap();
    let fixups = analysis.fixups;
    let unresolved = analysis.unresolved;
    assert!(
        unresolved.iter().any(|name| name == "ksu_capsule_magic"),
        "symbols the kernel cannot provide are reported: {unresolved:?}"
    );
    assert!(
        fixups
            .iter()
            .all(|fixup| fixup.symbol_file_offset < BOOTSTRAP_X86_64_OBJECT.len()),
        "every fixup points at a symbol inside the object"
    );
}

/// The `[_etext, align_up(_etext, 4096))` zero tail is a safe executable
/// cave when `.text` has no large `int3` run (5.10/5.15/6.1 GKI).
#[test]
fn etext_zero_tail_cave_accepts_zero_filled_tail() {
    const BASE: u64 = 0xffff_ffff_8100_0000;
    let mut content = vec![0x90_u8; 0x4000];
    content[0x2f80..0x3000].fill(0x00);
    let symbols = SymbolMap::new(vec![
        MapSymbol {
            address: BASE,
            name: "_text".into(),
        },
        MapSymbol {
            address: BASE + 0x2f80,
            name: "_etext".into(),
        },
        MapSymbol {
            address: BASE + 0x3800,
            name: "__start_rodata".into(),
        },
        MapSymbol {
            address: BASE + 0x4000,
            name: "_end".into(),
        },
    ])
    .unwrap();
    let layout = identity_layout(content.len());
    let (start, size) =
        find_x86_etext_zero_tail_cave(&layout, &content, &symbols, BASE, 0x20).unwrap();
    assert_eq!(
        start, 0x2f90,
        "cave starts 16 bytes after _etext, 16-aligned"
    );
    assert_eq!(start + size, 0x3000, "cave runs to the page boundary");

    // A single non-zero byte inside the candidate range disqualifies it.
    content[0x2f90] = 1;
    assert!(find_x86_etext_zero_tail_cave(&layout, &content, &symbols, BASE, 0x20).is_none());

    // Not enough room for the request.
    content[0x2f90] = 0;
    assert!(find_x86_etext_zero_tail_cave(&layout, &content, &symbols, BASE, 0x200).is_none());
}

#[test]
fn etext_zero_tail_cave_rejects_aligned_etext_and_rodata_bound() {
    const BASE: u64 = 0xffff_ffff_8100_0000;
    let mut content = vec![0x90_u8; 0x4000];
    content[0x3000..0x4000].fill(0x00);

    // _etext already page aligned -> no tail.
    let aligned = SymbolMap::new(vec![
        MapSymbol {
            address: BASE,
            name: "_text".into(),
        },
        MapSymbol {
            address: BASE + 0x3000,
            name: "_etext".into(),
        },
        MapSymbol {
            address: BASE + 0x4000,
            name: "_end".into(),
        },
    ])
    .unwrap();
    let layout = identity_layout(content.len());
    assert!(find_x86_etext_zero_tail_cave(&layout, &content, &aligned, BASE, 0x20).is_none());

    // __start_rodata before the page end -> refuse to cross into rodata.
    let bounded = SymbolMap::new(vec![
        MapSymbol {
            address: BASE,
            name: "_text".into(),
        },
        MapSymbol {
            address: BASE + 0x2f80,
            name: "_etext".into(),
        },
        MapSymbol {
            address: BASE + 0x2f00,
            name: "__start_rodata".into(),
        },
        MapSymbol {
            address: BASE + 0x4000,
            name: "_end".into(),
        },
    ])
    .unwrap();
    assert!(find_x86_etext_zero_tail_cave(&layout, &content, &bounded, BASE, 0x20).is_none());
}

/// `find_x86_padding_cave` skips `int3` runs shorter than required+guard
/// before consulting the symbol table, and still finds a real run.
#[test]
fn padding_cave_skips_short_runs_before_scanning_symbols() {
    const BASE: u64 = 0xffff_ffff_8100_0000;
    let mut content = vec![0x90_u8; 0x4000];
    for off in (0x100..0x1000).step_by(0x40) {
        content[off..off + 8].fill(TEXT_PADDING_BYTE);
    }
    content[0x2000..0x2200].fill(TEXT_PADDING_BYTE);
    let mut entries = vec![
        MapSymbol {
            address: BASE,
            name: "_text".into(),
        },
        MapSymbol {
            address: BASE + 0x3f00,
            name: "_etext".into(),
        },
    ];
    for off in (0x100..0x1000).step_by(0x40) {
        entries.push(MapSymbol {
            address: BASE + off as u64,
            name: format!("sym_{off:x}"),
        });
    }
    let symbols = SymbolMap::new(entries).unwrap();
    let layout = identity_layout(content.len());
    let boot = BootPatchedRanges::collect(&layout, &content, &symbols, BASE, None);
    let (cave, _) = find_x86_padding_cave(
        &layout, &content, &symbols, &boot, BASE, 0x100, 0x3f00, 0x100, false, None,
    )
    .expect("the big run is found");
    assert!(cave >= 0x2000 && cave + 0x100 <= 0x2200, "cave 0x{cave:x}");
    // A request bigger than any run returns None without scanning symbols.
    assert!(
        find_x86_padding_cave(
            &layout, &content, &symbols, &boot, BASE, 0x100, 0x3f00, 0x400, false, None,
        )
        .is_none()
    );
}

/// Linux 6.18 x86-64 has two static `load_module` symbols; keep the one
/// that calls `strndup_user`.
#[test]
fn refine_load_module_keeps_variant_that_calls_strndup() {
    const BASE: u64 = 0xffff_ffff_8100_0000;
    let mut content = vec![0x90_u8; 0x1000];
    let loader = MapSymbol {
        address: BASE + 0x100,
        name: "load_module".into(),
    };
    let impostor = MapSymbol {
        address: BASE + 0x200,
        name: "load_module".into(),
    };
    let strndup = MapSymbol {
        address: BASE + 0x400,
        name: "strndup_user".into(),
    };
    let symbols = SymbolMap::new(vec![
        MapSymbol {
            address: BASE,
            name: "_text".into(),
        },
        loader.clone(),
        impostor,
        strndup.clone(),
    ])
    .unwrap();
    let layout = identity_layout(content.len());
    let bytes = CallRel32::encode(BASE + 0x120, strndup.address).unwrap();
    content[0x120..0x125].copy_from_slice(&bytes);
    let refined =
        crate::kernel::scan::refine_load_module_variants::<CallRel32>(&layout, &content, symbols)
            .unwrap();
    assert_eq!(
        refined.resolve("load_module").unwrap().address,
        loader.address
    );
}

#[test]
fn startup_64_subq_rbx_and_relocated_add_sub_track_stub_cfg() {
    let setup_size = 0x1000usize;
    let payload_offset = 0x300usize;
    let mut raw_content = vec![0_u8; 0x3000];
    for (i, byte) in raw_content[..0x1800].iter_mut().enumerate() {
        *byte = ((i * 37) & 0xff) as u8;
    }
    let payload = compress_payload(PayloadFormat::Lz4Legacy, &raw_content).unwrap();
    let tail_len = 0x100usize;
    let tail_start = payload_offset + payload.len();
    let stub_end = tail_start + tail_len;

    let mut bz = vec![0_u8; setup_size + stub_end];
    write_u32(&mut bz, SYSSIZE_OFFSET, stub_end.div_ceil(16) as u32).unwrap();
    bz[SETUP_SECTS_OFFSET] = ((setup_size / 512) - 1) as u8;
    bz[BOOT_FLAG_OFFSET..BOOT_FLAG_OFFSET + 2].copy_from_slice(&BOOT_FLAG.to_le_bytes());
    bz[HEADER_MAGIC_OFFSET..HEADER_MAGIC_OFFSET + 4].copy_from_slice(HEADER_MAGIC);
    bz[HEADER_VERSION_OFFSET..HEADER_VERSION_OFFSET + 2]
        .copy_from_slice(&MINIMUM_HEADER_VERSION.to_le_bytes());
    write_u32(&mut bz, PAYLOAD_OFFSET_OFFSET, payload_offset as u32).unwrap();
    write_u32(&mut bz, PAYLOAD_LENGTH_OFFSET, payload.len() as u32).unwrap();
    write_u32(&mut bz, INIT_SIZE_OFFSET, 0x40_0000).unwrap();

    let blob = &mut bz[setup_size..];
    // Protected mode jumps directly to startup_64 (0x200).
    blob[0x00] = 0xea;
    blob[0x01..0x05].copy_from_slice(&0x200u32.to_le_bytes());
    blob[0x05..0x07].copy_from_slice(&0x10u16.to_le_bytes());

    // Long-mode startup_64 at 0x200:
    // 0x200: 48 81 eb <stub_end:u32>   subq $stub_end, %rbx
    blob[0x200..0x203].copy_from_slice(&[0x48, 0x81, 0xeb]);
    blob[0x203..0x207].copy_from_slice(&(stub_end as u32).to_le_bytes());
    // 0x207: b9 <tail_start:u32>       movl $tail_start, %ecx
    blob[0x207] = 0xb9;
    blob[0x208..0x20c].copy_from_slice(&(tail_start as u32).to_le_bytes());
    // 0x20c: 48 c1 e9 03               shrq $3, %rcx
    blob[0x20c..0x210].copy_from_slice(&[0x48, 0xc1, 0xe9, 0x03]);
    // 0x210: f3 48 a5                  rep movsq
    blob[0x210..0x213].copy_from_slice(&[0xf3, 0x48, 0xa5]);
    // 0x213: 48 8d 05 <disp32>         leaq tail+0x40(%rip), %rax
    blob[0x213..0x216].copy_from_slice(&[0x48, 0x8d, 0x05]);
    let lea_disp = (tail_start + 0x40) as i32 - 0x21a;
    blob[0x216..0x21a].copy_from_slice(&lea_disp.to_le_bytes());
    // 0x21a: 48 01 e8                  addq %rbp, %rax
    blob[0x21a..0x21d].copy_from_slice(&[0x48, 0x01, 0xe8]);
    // 0x21d: 6a 10                     push $0x10
    blob[0x21d..0x21f].copy_from_slice(&[0x6a, 0x10]);
    // 0x21f: 50                        push %rax
    blob[0x21f] = 0x50;
    // 0x220: 48 cb                     lretq
    blob[0x220..0x222].copy_from_slice(&[0x48, 0xcb]);

    blob[payload_offset..tail_start].copy_from_slice(&payload);
    write_u32(blob, tail_start + 0x10, payload.len() as u32).unwrap();
    write_u32(blob, tail_start + 0x14, raw_content.len() as u32).unwrap();
    // Tail code references head at 0x280 so tail CFG must actually execute.
    blob[tail_start + 0x40..tail_start + 0x43].copy_from_slice(&[0x48, 0x8d, 0x3d]);
    let back_disp = 0x280i32 - (tail_start + 0x47) as i32;
    blob[tail_start + 0x43..tail_start + 0x47].copy_from_slice(&back_disp.to_le_bytes());
    blob[tail_start + 0x47] = 0xc3;

    let analysis = analyze_stub_cfg(blob, payload_offset, tail_start, stub_end).unwrap();
    assert_eq!(analysis.stub_end_immediates, vec![0x203]);
    assert!(
        analysis
            .references
            .iter()
            .any(|r| r.position == tail_start + 0x43 && !r.target_in_tail),
        "tail CFG did not visit .Lrelocated after addq %rbp, %rax"
    );

    let header = BzImageHeader::parse(&bz).unwrap();
    let mut grown = raw_content.clone();
    for i in 0..0x2000usize {
        grown.push(((i * 61) & 0xff) as u8);
    }
    let grown_payload = compress_payload(PayloadFormat::Lz4Legacy, &grown).unwrap();
    let (rebuilt, mode) = build_bz_image_with_request(&BzImageBuildRequest {
        original: &bz,
        header: &header,
        format: PayloadFormat::Lz4Legacy,
        old_content_length: raw_content.len(),
        new_content: &grown,
        new_payload: &grown_payload,
        old_tail_padding: 0,
        restore_target: None,
    })
    .unwrap();
    assert_eq!(mode, "cfg-relocate");
    let new_stub_end = read_u32(&rebuilt[setup_size..], 0x203).unwrap() as usize;
    assert_eq!(new_stub_end, stub_end + (rebuilt.len() - bz.len()));
}

#[test]
fn cfg_relocate_rejects_missing_tail_entry_points() {
    let payload_offset = 0x300usize;
    let tail_start = 0x500usize;
    let stub_end = 0x600usize;
    let mut blob = vec![0x90_u8; stub_end];
    blob[0x00..0x02].copy_from_slice(&[0x81, 0xeb]);
    blob[0x02..0x06].copy_from_slice(&(stub_end as u32).to_le_bytes());
    blob[0x06] = 0xc3;
    blob[0x200] = 0xc3;

    let err = analyze_stub_cfg(&blob, payload_offset, tail_start, stub_end).unwrap_err();
    assert!(
        err.to_string().contains("no tail entry points"),
        "unexpected error: {err:#}"
    );
}

#[test]
fn relocation_table_allows_empty_relocs32neg_and_rejects_all_empty() {
    // [0, 1, 0, 0, 3] -> relocs32=[1], relocs32neg=[] (empty), relocs64=[3]
    let mut content = vec![0_u8; 0x100];
    let end = content.len();
    write_u32(&mut content, end - 20, 0).unwrap();
    write_u32(&mut content, end - 16, 1).unwrap();
    write_u32(&mut content, end - 12, 0).unwrap();
    write_u32(&mut content, end - 8, 0).unwrap();
    write_u32(&mut content, end - 4, 3).unwrap();

    let (start, range_end) = relocation_table_range(&content).unwrap();
    assert_eq!(start, end - 20);
    assert_eq!(range_end, end);

    let all_zero = vec![0_u8; 0x100];
    assert!(relocation_table_range(&all_zero).is_err());
}

#[test]
fn minimum_init_size_accounts_for_stub_tail_and_bss() {
    let setup_size = 0x1000usize;
    let payload_offset = 0x300usize;
    let raw_content = vec![0_u8; 0x2000];
    let payload = compress_payload(PayloadFormat::Lz4Legacy, &raw_content).unwrap();
    let tail_len = 0x100usize;
    let tail_start = payload_offset + payload.len();
    // Simulate 384 KiB of .bss/.pgtable/boot stack past the file-backed tail.
    let bss_and_pgtable = 0x6_0000usize;
    let stub_end = tail_start + tail_len + bss_and_pgtable;

    let mut bz = vec![0_u8; setup_size + tail_start + tail_len];
    write_u32(
        &mut bz,
        SYSSIZE_OFFSET,
        (tail_start + tail_len).div_ceil(16) as u32,
    )
    .unwrap();
    bz[SETUP_SECTS_OFFSET] = ((setup_size / 512) - 1) as u8;
    bz[BOOT_FLAG_OFFSET..BOOT_FLAG_OFFSET + 2].copy_from_slice(&BOOT_FLAG.to_le_bytes());
    bz[HEADER_MAGIC_OFFSET..HEADER_MAGIC_OFFSET + 4].copy_from_slice(HEADER_MAGIC);
    bz[HEADER_VERSION_OFFSET..HEADER_VERSION_OFFSET + 2]
        .copy_from_slice(&MINIMUM_HEADER_VERSION.to_le_bytes());
    write_u32(&mut bz, PAYLOAD_OFFSET_OFFSET, payload_offset as u32).unwrap();
    write_u32(&mut bz, PAYLOAD_LENGTH_OFFSET, payload.len() as u32).unwrap();
    // Deliberately start with a small init_size that would otherwise undercount tail+bss.
    write_u32(&mut bz, INIT_SIZE_OFFSET, 0x3_0000).unwrap();

    let blob = &mut bz[setup_size..];
    blob[0x00..0x02].copy_from_slice(&[0x81, 0xeb]);
    blob[0x02..0x06].copy_from_slice(&(stub_end as u32).to_le_bytes());
    blob[0x06] = 0xea;
    blob[0x07..0x0b].copy_from_slice(&0x200u32.to_le_bytes());
    blob[0x0b..0x0d].copy_from_slice(&0x10u16.to_le_bytes());
    blob[0x200] = 0xb9;
    blob[0x201..0x205].copy_from_slice(&(tail_start as u32).to_le_bytes());
    blob[0x205..0x209].copy_from_slice(&[0x48, 0xc1, 0xe9, 0x03]);
    blob[0x209..0x20c].copy_from_slice(&[0xf3, 0x48, 0xa5]);
    blob[0x20c..0x20f].copy_from_slice(&[0x48, 0x8d, 0x05]);
    let jmp_disp = (tail_start + 0x40) as i32 - 0x213;
    blob[0x20f..0x213].copy_from_slice(&jmp_disp.to_le_bytes());
    blob[0x213..0x215].copy_from_slice(&[0xff, 0xe0]);
    blob[payload_offset..tail_start].copy_from_slice(&payload);
    write_u32(blob, tail_start + 0x10, payload.len() as u32).unwrap();
    write_u32(blob, tail_start + 0x14, raw_content.len() as u32).unwrap();
    blob[tail_start + 0x40] = 0xc3;

    let header = BzImageHeader::parse(&bz).unwrap();
    let mut grown = raw_content.clone();
    for i in 0..0x2000usize {
        grown.push(((i * 53) & 0xff) as u8);
    }
    let grown_payload = compress_payload(PayloadFormat::Lz4Legacy, &grown).unwrap();
    let (rebuilt, _) = build_bz_image_with_request(&BzImageBuildRequest {
        original: &bz,
        header: &header,
        format: PayloadFormat::Lz4Legacy,
        old_content_length: raw_content.len(),
        new_content: &grown,
        new_payload: &grown_payload,
        old_tail_padding: 0,
        restore_target: None,
    })
    .unwrap();
    let rebuilt_header = BzImageHeader::parse(&rebuilt).unwrap();
    let margin = (grown.len() >> 8) + 128 * 1024;
    let tail_and_bss = stub_end - tail_start;
    assert!(
        rebuilt_header.init_size >= grown.len() + margin + tail_and_bss,
        "init_size 0x{:x} does not cover decompressed image + margin + tail_and_bss (0x{:x})",
        rebuilt_header.init_size,
        grown.len() + margin + tail_and_bss
    );
}

#[test]
fn text_cave_avoids_runtime_patched_symbol_with_same_address_alias() {
    const BASE: u64 = 0xffff_ffff_8100_0000;
    let mut content = vec![0x90_u8; 0x5000];
    content[0x800..0x2000].fill(TEXT_PADDING_BYTE);
    let symbols = SymbolMap::new(vec![
        MapSymbol {
            address: BASE + 0x400,
            name: "srso_alias_return_thunk".into(),
        },
        MapSymbol {
            address: BASE + 0x400,
            name: "__x86_return_thunk".into(),
        },
        MapSymbol {
            address: BASE + 0x1800,
            name: "after".into(),
        },
        MapSymbol {
            address: BASE + 0x3000,
            name: "later".into(),
        },
    ])
    .unwrap();
    let text_start = MapSymbol {
        address: BASE,
        name: "_stext".into(),
    };
    let text_end = MapSymbol {
        address: BASE + 0x4800,
        name: "_etext".into(),
    };
    let layout = identity_layout(content.len());
    let (cave, available) = find_x86_text_cave(
        &layout,
        &content,
        &symbols,
        BASE,
        &text_start,
        &text_end,
        0x100,
    )
    .unwrap();
    assert!(
        cave >= 0x1800,
        "cave 0x{cave:x} overlaps srso_alias_return_thunk despite same-address alias"
    );
    assert_eq!(cave + available, 0x2000);
}

#[test]
fn analyze_and_plan_binds_actual_hit_call_targets() {
    const BASE: u64 = 0xffff_ffff_8100_0000;
    let mut content = vec![0x90_u8; 0x9000];
    let async_full_addr = BASE + 0x200;
    let async_domain_addr = BASE + 0x208;
    let strndup_addr = BASE + 0x220;
    let memblock_addr = BASE + 0x240;
    let __memblock_addr = BASE + 0x248;

    let mut symbols_vec = vec![
        MapSymbol {
            address: BASE,
            name: "_text".into(),
        },
        MapSymbol {
            address: BASE + 0x100,
            name: "_stext".into(),
        },
        MapSymbol {
            address: BASE + 0x120,
            name: "early_reserve_memory".into(),
        },
        MapSymbol {
            address: BASE + 0x160,
            name: "kernel_init".into(),
        },
        MapSymbol {
            address: BASE + 0x1a0,
            name: "load_module".into(),
        },
        MapSymbol {
            address: async_full_addr,
            name: "async_synchronize_full".into(),
        },
        MapSymbol {
            address: async_domain_addr,
            name: "async_synchronize_full_domain".into(),
        },
        MapSymbol {
            address: strndup_addr,
            name: "strndup_user".into(),
        },
        MapSymbol {
            address: memblock_addr,
            name: "memblock_reserve".into(),
        },
        MapSymbol {
            address: __memblock_addr,
            name: "__memblock_reserve".into(),
        },
        MapSymbol {
            address: BASE + 0x250,
            name: "text_poke_early".into(),
        },
        MapSymbol {
            address: BASE + 0x260,
            name: "vmalloc".into(),
        },
        MapSymbol {
            address: BASE + 0x280,
            name: "memcpy".into(),
        },
        MapSymbol {
            address: BASE + 0x2a0,
            name: "kstrdup".into(),
        },
        MapSymbol {
            address: BASE + 0x2c0,
            name: "linux_banner".into(),
        },
        MapSymbol {
            address: BASE + 0x2e0,
            name: "page_offset_base".into(),
        },
        MapSymbol {
            address: BASE + 0x300,
            name: "phys_base".into(),
        },
        MapSymbol {
            address: BASE + 0x320,
            name: "__end_of_kernel_reserve".into(),
        },
        MapSymbol {
            address: BASE + 0x4000,
            name: "_etext".into(),
        },
        MapSymbol {
            address: BASE + 0x9000,
            name: "_end".into(),
        },
    ];
    symbols_vec.sort_by_key(|s| s.address);
    let symbols = SymbolMap::new(symbols_vec).unwrap();
    let specs = all_symbols(&X86_64_BACKEND);
    let required = RequiredSymbols::resolve(&specs, &symbols).unwrap();
    let layout = identity_layout(content.len());

    // kernel_init calls async_synchronize_full_domain (variant), and
    // early_reserve_memory calls __memblock_reserve (6.18 alias).
    for (off, target_va) in [
        (0x128, __memblock_addr),
        (0x168, async_domain_addr),
        (0x1a8, strndup_addr),
    ] {
        let bytes = CallRel32::encode(BASE + off as u64, target_va).unwrap();
        content[off..off + 5].copy_from_slice(&bytes);
    }
    content[0x8fe8..0x8fec].copy_from_slice(&0u32.to_le_bytes());
    content[0x8fec..0x8ff0].copy_from_slice(&1u32.to_le_bytes());
    content[0x8ff0..0x8ff4].copy_from_slice(&0u32.to_le_bytes());
    content[0x8ff4..0x8ff8].copy_from_slice(&2u32.to_le_bytes());
    content[0x8ff8..0x8ffc].copy_from_slice(&0u32.to_le_bytes());
    content[0x8ffc..0x9000].copy_from_slice(&3u32.to_le_bytes());
    content[0x1000..0x2000].fill(TEXT_PADDING_BYTE);

    let sites = analyze_patch_sites(&layout, &content, &symbols, &required).unwrap();
    assert_eq!(sites.bootstrap_call.target, async_domain_addr);
    assert_eq!(sites.memblock_reserve_call.target, __memblock_addr);

    let target = X86_64Target {
        original: vec![],
        header: BzImageHeader {
            setup_size: 0x1000,
            version: MINIMUM_HEADER_VERSION,
            syssize: 0,
            payload_offset: 0x200,
            payload_length: 0x100,
            init_size: 0x40_0000,
        },
        format: PayloadFormat::Lz4Legacy,
        layout,
        unpacked_content_len: content.len(),
        content_len: content.len(),
        old_tail_padding: 0,
        used_init_cave: AtomicBool::new(false),
    };
    let plan = target
        .analyze_and_plan(
            &content,
            &symbols,
            &required,
            BootstrapLayoutSpec { total_size: 0x400 },
            None,
        )
        .unwrap();
    assert_eq!(plan.async_synchronize_full_address, async_domain_addr);
    assert_eq!(plan.strndup_user_address, strndup_addr);
    assert_eq!(plan.memblock_reserve_address, __memblock_addr);

    let extra: std::collections::BTreeMap<_, _> = plan.extra_definitions.iter().copied().collect();
    assert_eq!(extra["ksu_ext_kernel_init_site"], BASE + 0x168);
    let orig_disp = u32::from_le_bytes(content[0x169..0x16d].try_into().unwrap());
    assert_eq!(
        extra["ksu_kernel_init_orig_insn_word"],
        0xe8u64 | (u64::from(orig_disp) << 8)
    );
}

#[test]
fn stretch_lz4_block_handles_large_zero_match_losslessly() {
    let raw = vec![0_u8; 256 * 1024];
    let compressed = compress_payload(PayloadFormat::Lz4Legacy, &raw).unwrap();
    let csize = read_u32(&compressed, 4).unwrap() as usize;
    let block = &compressed[8..8 + csize];
    let stretched_block = stretch_lz4_block(block, &raw, 12_345)
        .unwrap()
        .expect("stretch_lz4_block should expand a large zero match");
    assert_eq!(stretched_block.len(), block.len() + 12_345);

    let padded = pad_lz4_legacy_to_len(&raw, &compressed, compressed.len() + 12_345)
        .unwrap()
        .unwrap();
    assert_eq!(padded.len(), compressed.len() + 12_345);
    assert_eq!(
        decompress_payload(PayloadFormat::Lz4Legacy, &padded).unwrap(),
        raw
    );
}

#[test]
fn bzimage_header_treats_zero_setup_sects_as_four() {
    let setup_size = (4 + 1) * 512;
    let payload_offset = 0x100usize;
    let payload_length = 0x200usize;
    let mut bz = vec![0_u8; setup_size + payload_offset + payload_length];
    bz[SETUP_SECTS_OFFSET] = 0;
    bz[BOOT_FLAG_OFFSET..BOOT_FLAG_OFFSET + 2].copy_from_slice(&BOOT_FLAG.to_le_bytes());
    bz[HEADER_MAGIC_OFFSET..HEADER_MAGIC_OFFSET + 4].copy_from_slice(HEADER_MAGIC);
    bz[HEADER_VERSION_OFFSET..HEADER_VERSION_OFFSET + 2]
        .copy_from_slice(&MINIMUM_HEADER_VERSION.to_le_bytes());
    write_u32(&mut bz, PAYLOAD_OFFSET_OFFSET, payload_offset as u32).unwrap();
    write_u32(&mut bz, PAYLOAD_LENGTH_OFFSET, payload_length as u32).unwrap();
    write_u32(&mut bz, INIT_SIZE_OFFSET, 0x10_0000).unwrap();
    write_u32(
        &mut bz,
        SYSSIZE_OFFSET,
        (payload_offset + payload_length).div_ceil(16) as u32,
    )
    .unwrap();

    let header = BzImageHeader::parse(&bz).unwrap();
    assert_eq!(header.setup_size, setup_size);
}

#[test]
fn bzimage_updates_efi_pe_header_and_crc32_trailer() {
    let setup_size = 0x1000usize;
    let payload_offset = 0x300usize;
    let mut raw_content = vec![0_u8; 0x3000];
    for (i, byte) in raw_content[..0x1800].iter_mut().enumerate() {
        *byte = ((i * 41) & 0xff) as u8;
    }
    let payload = compress_payload(PayloadFormat::Lz4Legacy, &raw_content).unwrap();
    let tail_len = 0x100usize;
    let tail_start = payload_offset + payload.len();
    let stub_end = tail_start + tail_len;
    let blob_len = ((stub_end + 4).div_ceil(16)) * 16;

    let mut bz = vec![0_u8; setup_size + blob_len];
    // Minimal MZ + PE32+ header in setup area.
    bz[0..2].copy_from_slice(b"MZ");
    let pe_off = 0x80usize;
    write_u32(&mut bz, 0x3c, pe_off as u32).unwrap();
    bz[pe_off..pe_off + 4].copy_from_slice(b"PE\0\0");
    // COFF: Machine=0x8664, NumberOfSections=1, SizeOfOptionalHeader=0x70
    bz[pe_off + 4..pe_off + 6].copy_from_slice(&0x8664u16.to_le_bytes());
    bz[pe_off + 6..pe_off + 8].copy_from_slice(&1u16.to_le_bytes());
    bz[pe_off + 20..pe_off + 22].copy_from_slice(&0x70u16.to_le_bytes());
    let opt_off = pe_off + 24;
    bz[opt_off..opt_off + 2].copy_from_slice(&0x020bu16.to_le_bytes());
    write_u32(&mut bz, opt_off + 4, blob_len as u32).unwrap(); // SizeOfCode
    write_u32(&mut bz, opt_off + 32, 0x1000).unwrap(); // SectionAlignment
    write_u32(&mut bz, opt_off + 36, 0x200).unwrap(); // FileAlignment
    let orig_init_size = 0x40_0000usize;
    write_u32(&mut bz, opt_off + 56, (0x1000 + orig_init_size) as u32).unwrap(); // SizeOfImage
    let sh_off = opt_off + 0x70;
    bz[sh_off..sh_off + 8].copy_from_slice(b".text\0\0\0");
    write_u32(&mut bz, sh_off + 8, blob_len as u32).unwrap(); // VirtualSize
    write_u32(&mut bz, sh_off + 12, 0x1000).unwrap(); // VirtualAddress
    write_u32(&mut bz, sh_off + 16, blob_len as u32).unwrap(); // SizeOfRawData
    write_u32(&mut bz, sh_off + 20, setup_size as u32).unwrap(); // PointerToRawData

    // x86 boot protocol header fields
    write_u32(&mut bz, SYSSIZE_OFFSET, blob_len.div_ceil(16) as u32).unwrap();
    bz[SETUP_SECTS_OFFSET] = ((setup_size / 512) - 1) as u8;
    bz[BOOT_FLAG_OFFSET..BOOT_FLAG_OFFSET + 2].copy_from_slice(&BOOT_FLAG.to_le_bytes());
    bz[HEADER_MAGIC_OFFSET..HEADER_MAGIC_OFFSET + 4].copy_from_slice(HEADER_MAGIC);
    bz[HEADER_VERSION_OFFSET..HEADER_VERSION_OFFSET + 2]
        .copy_from_slice(&MINIMUM_HEADER_VERSION.to_le_bytes());
    write_u32(&mut bz, PAYLOAD_OFFSET_OFFSET, payload_offset as u32).unwrap();
    write_u32(&mut bz, PAYLOAD_LENGTH_OFFSET, payload.len() as u32).unwrap();
    write_u32(&mut bz, INIT_SIZE_OFFSET, orig_init_size as u32).unwrap();

    let blob = &mut bz[setup_size..];
    blob[0x00..0x02].copy_from_slice(&[0x81, 0xeb]);
    blob[0x02..0x06].copy_from_slice(&(stub_end as u32).to_le_bytes());
    blob[0x06] = 0xea;
    blob[0x07..0x0b].copy_from_slice(&0x200u32.to_le_bytes());
    blob[0x0b..0x0d].copy_from_slice(&0x10u16.to_le_bytes());
    blob[0x200] = 0xb9;
    blob[0x201..0x205].copy_from_slice(&(tail_start as u32).to_le_bytes());
    blob[0x205..0x209].copy_from_slice(&[0x48, 0xc1, 0xe9, 0x03]);
    blob[0x209..0x20c].copy_from_slice(&[0xf3, 0x48, 0xa5]);
    blob[0x20c..0x20f].copy_from_slice(&[0x48, 0x8d, 0x05]);
    let jmp_disp = (tail_start + 0x40) as i32 - 0x213;
    blob[0x20f..0x213].copy_from_slice(&jmp_disp.to_le_bytes());
    blob[0x213..0x215].copy_from_slice(&[0xff, 0xe0]);
    blob[payload_offset..tail_start].copy_from_slice(&payload);
    write_u32(blob, tail_start + 0x10, payload.len() as u32).unwrap();
    write_u32(blob, tail_start + 0x14, raw_content.len() as u32).unwrap();
    blob[tail_start + 0x40] = 0xc3;

    // Append Linux build.c raw CRC-32 trailer.
    let mut crc = flate2::Crc::new();
    crc.update(&bz[..bz.len() - 4]);
    let raw_crc = !crc.sum();
    let bz_len = bz.len();
    write_u32(&mut bz, bz_len - 4, raw_crc).unwrap();

    let orig_header = BzImageHeader::parse(&bz).unwrap();
    let mut grown = raw_content.clone();
    for i in 0..0x2000usize {
        grown.push(((i * 97) & 0xff) as u8);
    }
    let grown_payload = compress_payload(PayloadFormat::Lz4Legacy, &grown).unwrap();
    let (rebuilt, mode) = build_bz_image_with_request(&BzImageBuildRequest {
        original: &bz,
        header: &orig_header,
        format: PayloadFormat::Lz4Legacy,
        old_content_length: raw_content.len(),
        new_content: &grown,
        new_payload: &grown_payload,
        old_tail_padding: 0,
        restore_target: None,
    })
    .unwrap();
    assert_eq!(mode, "cfg-relocate");
    let shift = rebuilt.len() - bz.len();
    assert!(shift > 0);
    assert_eq!(
        read_u32(&rebuilt, opt_off + 4).unwrap() as usize,
        blob_len + shift
    );
    assert_eq!(
        read_u32(&rebuilt, opt_off + 56).unwrap() as usize,
        0x1000 + orig_init_size + shift
    );
    assert_eq!(
        read_u32(&rebuilt, sh_off + 16).unwrap() as usize,
        blob_len + shift
    );
    let mut check_crc = flate2::Crc::new();
    check_crc.update(&rebuilt[..rebuilt.len() - 4]);
    assert_eq!(
        read_u32(&rebuilt, rebuilt.len() - 4).unwrap(),
        !check_crc.sum()
    );
}

#[test]
fn verify_patched_site_returns_not_patched_when_intact() {
    let content = vec![0x11, 0x22, 0x33, 0x44];
    let site = RestoreSite::new(RestoreSiteKind::Immediate, 0, &content).unwrap();
    let err = X86_64_BACKEND
        .verify_patched_site(&content, &site)
        .unwrap_err();
    assert!(
        matches!(err.downcast_ref::<Error>(), Some(Error::NotPatched)),
        "expected Error::NotPatched, got {err:?}"
    );
}

#[test]
fn boot_patched_ranges_merges_intervals_and_checks_boundaries() {
    let patched = BootPatchedRanges::from_ranges(vec![
        (35, 40),
        (10, 20),
        (15, 25),
        (25, 30),
        (50, 60),
        (52, 55),
        (60, 65),
        (80, 80),
        (95, 90),
    ]);
    assert_eq!(patched.ranges(), &[(10, 30), (35, 40), (50, 65)]);

    assert!(!patched.overlaps(0, 10));
    assert!(patched.overlaps(0, 11));
    assert!(patched.overlaps(10, 11));
    assert!(patched.overlaps(20, 25));
    assert!(patched.overlaps(29, 30));
    assert!(!patched.overlaps(30, 35));
    assert!(patched.overlaps(30, 36));
    assert!(patched.overlaps(29, 35));
    assert!(!patched.overlaps(40, 50));
    assert!(patched.overlaps(39, 51));
    assert!(!patched.overlaps(65, 80));
    assert!(patched.overlaps(64, 80));
    assert!(!patched.overlaps(15, 15));
    assert!(!patched.overlaps(25, 20));
}

#[test]
fn yaxpeax_cfg_follows_5level_paging_lretq_trampoline() {
    let payload_offset = 0x300usize;
    let tail_start = 0x500usize;
    let stub_end = 0x620usize;
    let mut blob = vec![0x90_u8; stub_end];

    // 0x200: 48 81 eb <stub_end:u32>   subq $stub_end, %rbx
    blob[0x200..0x203].copy_from_slice(&[0x48, 0x81, 0xeb]);
    blob[0x203..0x207].copy_from_slice(&(stub_end as u32).to_le_bytes());
    // 0x207: 6a 10                     push $0x10
    blob[0x207..0x209].copy_from_slice(&[0x6a, 0x10]);
    // 0x209: 48 8d 05 <disp32 -> 0x220> leaq 0x220(%rip), %rax
    blob[0x209..0x20c].copy_from_slice(&[0x48, 0x8d, 0x05]);
    let cs_reload_disp = 0x220i32 - 0x210;
    blob[0x20c..0x210].copy_from_slice(&cs_reload_disp.to_le_bytes());
    // 0x210: 50                        push %rax
    blob[0x210] = 0x50;
    // 0x211: 48 cb                     lretq (CS reload to 0x220)
    blob[0x211..0x213].copy_from_slice(&[0x48, 0xcb]);

    // 0x220: e8 <rel32 -> tail+0x20>   call trampoline_32bit_src (returns addr in %rax)
    blob[0x220] = 0xe8;
    let call_disp = (tail_start + 0x20) as i32 - 0x225;
    blob[0x221..0x225].copy_from_slice(&call_disp.to_le_bytes());
    // 0x225: 48 89 c1                  movq %rax, %rcx
    blob[0x225..0x228].copy_from_slice(&[0x48, 0x89, 0xc1]);
    // 0x228: 48 8d a1 00 20 00 00      leaq 0x2000(%rcx), %rsp
    blob[0x228..0x22f].copy_from_slice(&[0x48, 0x8d, 0xa1, 0x00, 0x20, 0x00, 0x00]);
    // 0x22f: 55 53 56                  push %rbp; push %rbx; push %rsi
    blob[0x22f..0x232].copy_from_slice(&[0x55, 0x53, 0x56]);
    // 0x232: 48 8d 3d <disp32 -> 0x246> leaq .Lret(%rip), %rdi
    blob[0x232..0x235].copy_from_slice(&[0x48, 0x8d, 0x3d]);
    let ret_disp = 0x246i32 - 0x239;
    blob[0x235..0x239].copy_from_slice(&ret_disp.to_le_bytes());
    // 0x239: 57                        push %rdi
    blob[0x239] = 0x57;
    // 0x23a: 6a 08                     push $0x8
    blob[0x23a..0x23c].copy_from_slice(&[0x6a, 0x08]);
    // 0x23c: 48 8d 80 00 10 00 00      leaq 0x1000(%rax), %rax
    blob[0x23c..0x243].copy_from_slice(&[0x48, 0x8d, 0x80, 0x00, 0x10, 0x00, 0x00]);
    // 0x243: 50                        push %rax
    blob[0x243] = 0x50;
    // 0x244: 48 cb                     lretq (enters 32-bit trampoline, returns to 0x246)
    blob[0x244..0x246].copy_from_slice(&[0x48, 0xcb]);

    // .Lret at 0x246:
    // 0x246: 5e 5b 5d                  pop %rsi; pop %rbx; pop %rbp
    blob[0x246..0x249].copy_from_slice(&[0x5e, 0x5b, 0x5d]);
    // 0x249: 48 8d 35 <disp32 -> tail+0x40> leaq tail+0x40(%rip), %rsi
    blob[0x249..0x24c].copy_from_slice(&[0x48, 0x8d, 0x35]);
    let rsi_disp = (tail_start + 0x40) as i32 - 0x250;
    blob[0x24c..0x250].copy_from_slice(&rsi_disp.to_le_bytes());
    // 0x250: b9 <0x580:u32>            movl $0x580, %ecx
    blob[0x250] = 0xb9;
    blob[0x251..0x255].copy_from_slice(&0x580u32.to_le_bytes());
    // 0x255: c1 e9 03                  shrl $3, %ecx
    blob[0x255..0x258].copy_from_slice(&[0xc1, 0xe9, 0x03]);
    // 0x258: fd                        std
    blob[0x258] = 0xfd;
    // 0x259: f3 48 a5                  rep movsq
    blob[0x259..0x25c].copy_from_slice(&[0xf3, 0x48, 0xa5]);
    // 0x25c: fc                        cld
    blob[0x25c] = 0xfc;
    // 0x25d: 48 8d 83 <tail+0x60:u32>  leaq tail+0x60(%rbx), %rax
    blob[0x25d..0x260].copy_from_slice(&[0x48, 0x8d, 0x83]);
    blob[0x260..0x264].copy_from_slice(&((tail_start + 0x60) as u32).to_le_bytes());
    // 0x264: ff e0                     jmp *%rax
    blob[0x264..0x266].copy_from_slice(&[0xff, 0xe0]);

    // Tail functions:
    blob[tail_start + 0x20] = 0xc3;
    // tail+0x60: 48 8d 3d <rel32 -> 0x280>  leaq 0x280(%rip), %rdi
    blob[tail_start + 0x60..tail_start + 0x63].copy_from_slice(&[0x48, 0x8d, 0x3d]);
    let back_disp = 0x280i32 - (tail_start + 0x67) as i32;
    blob[tail_start + 0x63..tail_start + 0x67].copy_from_slice(&back_disp.to_le_bytes());
    blob[tail_start + 0x67] = 0xc3;

    let analysis = analyze_stub_cfg(&blob, payload_offset, tail_start, stub_end).unwrap();
    assert_eq!(analysis.stub_end_immediates, vec![0x203]);
    assert_eq!(analysis.copy_count_position, Some(0x251));
    let positions: Vec<(usize, ReferenceKind, bool)> = analysis
        .references
        .iter()
        .map(|r| (r.position, r.kind, r.target_in_tail))
        .collect();
    assert!(
        positions.contains(&(0x221, ReferenceKind::RelativeBranch, true)),
        "{positions:?}"
    );
    assert!(
        positions.contains(&(0x24c, ReferenceKind::RipRelative, true)),
        "{positions:?}"
    );
    assert!(
        positions.contains(&(0x260, ReferenceKind::BaseRelative, true)),
        "{positions:?}"
    );
    assert!(
        positions.contains(&(tail_start + 0x63, ReferenceKind::RipRelative, false)),
        "{positions:?}"
    );
}

#[test]
fn init_tail_cave_accepts_zero_and_int3_padding_and_checks_bounds() {
    const BASE: u64 = 0xffff_ffff_8100_0000;
    let mut content = vec![0x90_u8; 0x8000];
    // 5.10-6.12 style 0x00 fill between _einittext (0x5000) and early_top_pgt (0x6000).
    content[0x5000..0x6000].fill(0x00);

    let symbols = SymbolMap::new(vec![
        MapSymbol {
            address: BASE,
            name: "_text".into(),
        },
        MapSymbol {
            address: BASE + 0x5000,
            name: "_einittext".into(),
        },
        MapSymbol {
            address: BASE + 0x6000,
            name: "early_top_pgt".into(),
        },
    ])
    .unwrap();
    let rx_layout = KernelImageLayout {
        segments: vec![
            ProgramSegment {
                file_offset: 0,
                memory_offset: 0,
                file_size: 0x4000,
                memory_size: 0x4000,
                flags: PF_R | PF_X,
            },
            ProgramSegment {
                file_offset: 0x4000,
                memory_offset: 0x4000,
                file_size: 0x4000,
                memory_size: 0x4000,
                flags: PF_R | PF_X | 2,
            },
        ],
        kernel_total_size: 0x8000,
    };
    let empty_boot = BootPatchedRanges::from_ranges(vec![]);
    let call_sites = [BASE + 0x100, BASE + 0x200, BASE + 0x300];

    let (cave_off, cave_size, fill) = find_x86_init_tail_cave(
        &rx_layout,
        &content,
        &symbols,
        &empty_boot,
        BASE,
        0x400,
        &call_sites,
    )
    .expect("0x00 init tail cave should be found");
    assert_eq!(cave_off, 0x5040);
    assert_eq!(cave_size, 0x6000 - 0x5040);
    assert_eq!(fill, 0x00);

    // 6.18 style 0xcc fill with non-fill bytes right after _einittext (0x5000..0x5010).
    content[0x5000..0x5010].fill(0x90);
    content[0x5010..0x6000].fill(TEXT_PADDING_BYTE);
    let (cave_off, cave_size, fill) = find_x86_init_tail_cave(
        &rx_layout,
        &content,
        &symbols,
        &empty_boot,
        BASE,
        0x400,
        &call_sites,
    )
    .expect("0xcc init tail cave should be found");
    assert_eq!(cave_off, 0x5050);
    assert_eq!(cave_size, 0x6000 - 0x5050);
    assert_eq!(fill, TEXT_PADDING_BYTE);

    // Reject if BootPatchedRanges overlaps the cave.
    let overlapping_boot = BootPatchedRanges::from_ranges(vec![(0x5200, 0x5210)]);
    assert!(
        find_x86_init_tail_cave(
            &rx_layout,
            &content,
            &symbols,
            &overlapping_boot,
            BASE,
            0x400,
            &call_sites,
        )
        .is_none()
    );

    // Reject if the call site is outside ±2 GiB CallRel32 range.
    let far_call_sites = [BASE - 0x9000_0000];
    assert!(
        find_x86_init_tail_cave(
            &rx_layout,
            &content,
            &symbols,
            &empty_boot,
            BASE,
            0x400,
            &far_call_sites,
        )
        .is_none()
    );

    // Reject if the segment covering _einittext..next_sym is not executable.
    let non_exec_layout = KernelImageLayout {
        segments: vec![ProgramSegment {
            file_offset: 0,
            memory_offset: 0,
            file_size: 0x8000,
            memory_size: 0x8000,
            flags: PF_R | 2,
        }],
        kernel_total_size: 0x8000,
    };
    assert!(
        find_x86_init_tail_cave(
            &non_exec_layout,
            &content,
            &symbols,
            &empty_boot,
            BASE,
            0x400,
            &call_sites,
        )
        .is_none()
    );
}

#[test]
fn analyze_and_plan_prefers_init_tail_then_falls_back_to_text() {
    const BASE: u64 = 0xffff_ffff_8100_0000;
    let mut content = vec![0x90_u8; 0x9000];
    let async_addr = BASE + 0x200;
    let strndup_addr = BASE + 0x220;
    let memblock_addr = BASE + 0x240;

    let mut symbols_vec = vec![
        MapSymbol {
            address: BASE,
            name: "_text".into(),
        },
        MapSymbol {
            address: BASE + 0x100,
            name: "_stext".into(),
        },
        MapSymbol {
            address: BASE + 0x120,
            name: "early_reserve_memory".into(),
        },
        MapSymbol {
            address: BASE + 0x160,
            name: "kernel_init".into(),
        },
        MapSymbol {
            address: BASE + 0x1a0,
            name: "load_module".into(),
        },
        MapSymbol {
            address: async_addr,
            name: "async_synchronize_full".into(),
        },
        MapSymbol {
            address: strndup_addr,
            name: "strndup_user".into(),
        },
        MapSymbol {
            address: memblock_addr,
            name: "memblock_reserve".into(),
        },
        MapSymbol {
            address: BASE + 0x250,
            name: "text_poke_early".into(),
        },
        MapSymbol {
            address: BASE + 0x260,
            name: "vmalloc".into(),
        },
        MapSymbol {
            address: BASE + 0x280,
            name: "memcpy".into(),
        },
        MapSymbol {
            address: BASE + 0x2a0,
            name: "kstrdup".into(),
        },
        MapSymbol {
            address: BASE + 0x2c0,
            name: "linux_banner".into(),
        },
        MapSymbol {
            address: BASE + 0x2e0,
            name: "page_offset_base".into(),
        },
        MapSymbol {
            address: BASE + 0x300,
            name: "phys_base".into(),
        },
        MapSymbol {
            address: BASE + 0x320,
            name: "__end_of_kernel_reserve".into(),
        },
        MapSymbol {
            address: BASE + 0x4000,
            name: "_etext".into(),
        },
        MapSymbol {
            address: BASE + 0x5000,
            name: "_einittext".into(),
        },
        MapSymbol {
            address: BASE + 0x6000,
            name: "early_top_pgt".into(),
        },
        MapSymbol {
            address: BASE + 0x9000,
            name: "_end".into(),
        },
    ];
    symbols_vec.sort_by_key(|s| s.address);
    let symbols = SymbolMap::new(symbols_vec).unwrap();
    let specs = all_symbols(&X86_64_BACKEND);
    let required = RequiredSymbols::resolve(&specs, &symbols).unwrap();
    let layout = identity_layout(content.len());

    for (off, target_va) in [
        (0x128, memblock_addr),
        (0x168, async_addr),
        (0x1a8, strndup_addr),
    ] {
        let bytes = CallRel32::encode(BASE + off as u64, target_va).unwrap();
        content[off..off + 5].copy_from_slice(&bytes);
    }
    content[0x8fe8..0x8fec].copy_from_slice(&0u32.to_le_bytes());
    content[0x8fec..0x8ff0].copy_from_slice(&1u32.to_le_bytes());
    content[0x8ff0..0x8ff4].copy_from_slice(&0u32.to_le_bytes());
    content[0x8ff4..0x8ff8].copy_from_slice(&2u32.to_le_bytes());
    content[0x8ff8..0x8ffc].copy_from_slice(&0u32.to_le_bytes());
    content[0x8ffc..0x9000].copy_from_slice(&3u32.to_le_bytes());

    // Both .text int3 cave and .init.text 0xcc tail cave exist -> init tail wins!
    content[0x1000..0x2000].fill(TEXT_PADDING_BYTE);
    content[0x5000..0x6000].fill(TEXT_PADDING_BYTE);

    let target = X86_64Target {
        original: vec![],
        header: BzImageHeader {
            setup_size: 0x1000,
            version: MINIMUM_HEADER_VERSION,
            syssize: 0,
            payload_offset: 0x200,
            payload_length: 0x100,
            init_size: 0x40_0000,
        },
        format: PayloadFormat::Lz4Legacy,
        layout: layout.clone(),
        unpacked_content_len: content.len(),
        content_len: content.len(),
        old_tail_padding: 0,
        used_init_cave: AtomicBool::new(false),
    };

    let init_plan = target
        .analyze_and_plan(
            &content,
            &symbols,
            &required,
            BootstrapLayoutSpec { total_size: 0x400 },
            None,
        )
        .unwrap();
    assert_eq!(init_plan.code_offset, 0x5040);
    assert_eq!(init_plan.caves[0].padding_pattern, vec![TEXT_PADDING_BYTE]);

    // When .init.text tail is non-padding, fall back to .text int3 cave.
    content[0x5000..0x6000].fill(0x90);
    let fallback_plan = target
        .analyze_and_plan(
            &content,
            &symbols,
            &required,
            BootstrapLayoutSpec { total_size: 0x400 },
            None,
        )
        .unwrap();
    assert!(fallback_plan.code_offset >= 0x1000 && fallback_plan.code_offset < 0x2000);
    assert_eq!(
        fallback_plan.caves[0].padding_pattern,
        vec![TEXT_PADDING_BYTE]
    );
}
