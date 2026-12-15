#![allow(clippy::too_many_arguments)]

use std::collections::{HashMap, VecDeque};

use anyhow::{Context, Result, ensure};
use yaxpeax_arch::annotation::{AnnotatingDecoder, VecSink};
use yaxpeax_arch::{LengthedInstruction, U8Reader};
use yaxpeax_x86::{long_mode, protected_mode};

use crate::bytes::{find_subslice, read_i32, read_u32};

pub const STARTUP_64_OFFSET: usize = 0x200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReferenceKind {
    /// `disp32` of a RIP-relative operand, applied at `position`.
    RipRelative,
    /// `disp32` of a `[rbx+disp32]`/`[rbp+disp32]` operand.
    BaseRelative,
    /// `rel32` of a direct `call`/`jmp`/`jcc`, applied at `position`.
    RelativeBranch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StubReference {
    pub position: usize,
    pub kind: ReferenceKind,
    pub target_in_tail: bool,
}

#[derive(Debug)]
pub(crate) struct StubCfgAnalysis {
    pub(crate) references: Vec<StubReference>,
    pub(crate) stub_end_immediates: Vec<usize>,
    pub(crate) copy_count_position: Option<usize>,
}

/// Intermediate CFG state from walking the stub head (`[0..payload_offset)`)
/// once, before `stub_end` has been resolved from `sub[lq] $_end, %[er]bx`.
#[derive(Debug)]
pub(crate) struct StubHeadAnalysis {
    visited: Vec<bool>,
    head_refs: Vec<(StubReference, u64)>,
    head_tail_entries: Vec<u64>,
    pub(crate) stub_end_immediates: Vec<usize>,
    copy_count_candidates: Vec<usize>,
}

#[derive(Clone, Copy)]
struct CfgRegion {
    start: usize,
    end: usize,
    is_head: bool,
    payload_offset: usize,
    tail_start: usize,
    stub_end: Option<usize>,
}

struct CfgWalkState<'a> {
    visited: &'a mut [bool],
    tail_entries: &'a mut VecDeque<u64>,
    references: &'a mut Vec<(StubReference, u64)>,
    stub_end_immediates: &'a mut Vec<usize>,
    copy_count_candidates: &'a mut Vec<usize>,
}

fn matches_encoded_32(blob: &[u8], pos: usize, expected_val: i64) -> bool {
    if let Ok(expected) = i32::try_from(expected_val) {
        return read_i32(blob, pos).ok() == Some(expected);
    }
    if let Ok(expected) = u32::try_from(expected_val) {
        return read_u32(blob, pos).ok() == Some(expected);
    }
    false
}

fn find_lm_field_offset(
    blob: &[u8],
    inst_addr: usize,
    sink: &VecSink<long_mode::FieldDescription>,
    expected_val: i64,
    is_disp: bool,
) -> Option<usize> {
    for &(start, end, ref desc) in &sink.records {
        if end < start + 31 || !start.is_multiple_of(8) {
            continue;
        }
        let matched = match *desc.desc() {
            long_mode::InnerDescription::Number(label, value) => {
                let label_ok = if is_disp {
                    label == "displacement"
                } else {
                    label == "imm" || label == "4-byte immediate"
                };
                label_ok && value == expected_val
            }
            _ => false,
        };
        if !matched {
            continue;
        }
        let pos = inst_addr + (start / 8) as usize;
        if matches_encoded_32(blob, pos, expected_val) {
            return Some(pos);
        }
    }
    None
}

fn find_pm_field_offset(
    blob: &[u8],
    inst_addr: usize,
    sink: &VecSink<protected_mode::FieldDescription>,
    expected_val: i64,
    is_disp: bool,
) -> Option<usize> {
    for &(start, end, ref desc) in &sink.records {
        if end < start + 31 || !start.is_multiple_of(8) {
            continue;
        }
        let matched = match *desc.desc() {
            protected_mode::InnerDescription::Number(label, value) => {
                let label_ok = if is_disp {
                    label == "displacement"
                } else {
                    label == "imm" || label == "4-byte immediate"
                };
                label_ok && value == expected_val
            }
            _ => false,
        };
        if !matched {
            continue;
        }
        let pos = inst_addr + (start / 8) as usize;
        if matches_encoded_32(blob, pos, expected_val) {
            return Some(pos);
        }
    }
    None
}

fn lm_is_branch(opcode: long_mode::Opcode) -> bool {
    matches!(
        opcode,
        long_mode::Opcode::CALL
            | long_mode::Opcode::JMP
            | long_mode::Opcode::LOOPNZ
            | long_mode::Opcode::LOOPZ
            | long_mode::Opcode::LOOP
            | long_mode::Opcode::JRCXZ
    ) || opcode.condition().is_some()
}

const fn lm_terminates_fallthrough(opcode: long_mode::Opcode) -> bool {
    matches!(
        opcode,
        long_mode::Opcode::JMP
            | long_mode::Opcode::JMPF
            | long_mode::Opcode::RETURN
            | long_mode::Opcode::RETF
            | long_mode::Opcode::IRET
            | long_mode::Opcode::IRETD
            | long_mode::Opcode::IRETQ
            | long_mode::Opcode::HLT
            | long_mode::Opcode::UD2
            | long_mode::Opcode::Invalid
    )
}

fn pm_is_branch(opcode: protected_mode::Opcode) -> bool {
    matches!(
        opcode,
        protected_mode::Opcode::CALL
            | protected_mode::Opcode::JMP
            | protected_mode::Opcode::LOOPNZ
            | protected_mode::Opcode::LOOPZ
            | protected_mode::Opcode::LOOP
            | protected_mode::Opcode::JECXZ
            | protected_mode::Opcode::JCXZ
    ) || opcode.condition().is_some()
}

const fn pm_terminates_fallthrough(opcode: protected_mode::Opcode) -> bool {
    matches!(
        opcode,
        protected_mode::Opcode::JMP
            | protected_mode::Opcode::JMPF
            | protected_mode::Opcode::RETURN
            | protected_mode::Opcode::RETF
            | protected_mode::Opcode::IRET
            | protected_mode::Opcode::IRETD
            | protected_mode::Opcode::HLT
            | protected_mode::Opcode::UD2
            | protected_mode::Opcode::Invalid
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StackSlot {
    /// Tracked code/stub address computed via `lea` (or register propagation).
    Target(u64),
    /// Immediate value pushed onto the stack (e.g. `push $cs` before `lret`/`lretq`).
    Imm,
    /// Any other register, flags, or dynamic value.
    Unknown,
}

fn pop_return_target(
    stack: &mut Vec<StackSlot>,
    is_far_return: bool,
    region: CfgRegion,
) -> Option<u64> {
    let ip = stack.pop();
    if !is_far_return {
        return match ip {
            Some(StackSlot::Target(target)) => Some(target),
            _ => None,
        };
    }
    let cs = stack.pop();
    if let Some(StackSlot::Target(target)) = ip {
        return Some(target);
    }
    // 5-level paging trampoline in head_64.S pushes a return address before
    // pushing $__KERNEL32_CS and an unknown dynamic trampoline target for `lretq`:
    //   `leaq .Lret(%rip), %rdi; pushq %rdi; pushq $0x8; lea 0x1000(%rax), %rax; pushq %rax; lretq`
    // Continue CFG exploration at `.Lret` within the current region.
    if matches!(cs, Some(StackSlot::Imm))
        && let Some(&StackSlot::Target(ret_target)) = stack.last()
        && ret_target >= region.start as u64
        && ret_target < region.end as u64
    {
        stack.pop();
        return Some(ret_target);
    }
    None
}

const fn in_tail_bounds(target: u64, tail_start: usize, stub_end: Option<usize>) -> bool {
    target >= tail_start as u64
        && match stub_end {
            Some(end) => target <= end as u64,
            None => true,
        }
}

fn enqueue_cfg_target(
    target: u64,
    region: CfgRegion,
    blob_len: usize,
    worklist: &mut VecDeque<usize>,
    tail_entries: &mut VecDeque<u64>,
) {
    if target >= region.start as u64 && target < region.end as u64 {
        worklist.push_back(target as usize);
    } else if region.is_head
        && in_tail_bounds(target, region.tail_start, region.stub_end)
        && (target as usize) < blob_len
    {
        tail_entries.push_back(target);
    }
}

const fn is_tracked_stub_target(target: u64, region: CfgRegion) -> bool {
    (target >= region.start as u64 && target < region.end as u64)
        || (region.is_head && in_tail_bounds(target, region.tail_start, region.stub_end))
}

fn walk_protected_mode_cfg(
    blob: &[u8],
    entry: usize,
    region: CfgRegion,
    state: &mut CfgWalkState<'_>,
) {
    let decoder = protected_mode::InstDecoder::default();
    let mut inst = protected_mode::Instruction::default();
    let mut sink = VecSink::new();
    let mut worklist = VecDeque::new();
    if entry >= region.start && entry < region.end {
        worklist.push_back(entry);
    }

    while let Some(start_pc) = worklist.pop_front() {
        let mut pc = start_pc;
        let mut lea_targets: HashMap<u8, u64> = HashMap::new();
        let mut pushed_targets: Vec<StackSlot> = Vec::new();

        while pc >= region.start && pc < region.end && !state.visited[pc] {
            state.visited[pc] = true;
            sink.records.clear();
            let mut reader = U8Reader::new(&blob[pc..region.end]);
            if decoder
                .decode_with_annotation(&mut inst, &mut reader, &mut sink)
                .is_err()
            {
                break;
            }
            let len = inst.len().to_const() as usize;
            if len == 0 || pc + len > region.end {
                break;
            }
            let opcode = inst.opcode();

            // Capture `subl $_end, %ebx` immediate in startup_32.
            if opcode == protected_mode::Opcode::SUB
                && inst.operand_count() >= 2
                && inst.operand(0)
                    == (protected_mode::Operand::Register {
                        reg: protected_mode::RegSpec::ebx(),
                    })
                && let protected_mode::Operand::ImmediateI32 { imm } = inst.operand(1)
                && usize::try_from(imm).is_ok_and(|v| v > region.payload_offset)
                && let Some(pos) = find_pm_field_offset(blob, pc, &sink, i64::from(imm), false)
            {
                state.stub_end_immediates.push(pos);
            }

            // Inspect `[ebx+disp32]` / `[ebp+disp32]` operands.
            let mut recorded_lea_target = None;
            for idx in 0..inst.operand_count() {
                if let protected_mode::Operand::Disp { base, disp } = inst.operand(idx)
                    && (base == protected_mode::RegSpec::ebx()
                        || base == protected_mode::RegSpec::ebp())
                {
                    let value = u64::from(disp as u32);
                    if in_tail_bounds(value, region.tail_start, region.stub_end)
                        && let Some(pos) =
                            find_pm_field_offset(blob, pc, &sink, i64::from(disp), true)
                    {
                        state.references.push((
                            StubReference {
                                position: pos,
                                kind: ReferenceKind::BaseRelative,
                                target_in_tail: true,
                            },
                            value,
                        ));
                    }
                    if opcode == protected_mode::Opcode::LEA
                        && inst.operand_count() >= 1
                        && let protected_mode::Operand::Register { reg } = inst.operand(0)
                        && is_tracked_stub_target(value, region)
                    {
                        recorded_lea_target = Some((reg.num(), value));
                    }
                }
            }
            if let Some((reg_num, target)) = recorded_lea_target {
                lea_targets.insert(reg_num, target);
                if reg_num == protected_mode::RegSpec::esp().num() {
                    pushed_targets.clear();
                }
            } else if opcode == protected_mode::Opcode::PUSH && inst.operand_count() >= 1 {
                let pushed = match inst.operand(0) {
                    protected_mode::Operand::Register { reg } => lea_targets
                        .get(&reg.num())
                        .copied()
                        .map_or(StackSlot::Unknown, StackSlot::Target),
                    protected_mode::Operand::ImmediateI8 { .. }
                    | protected_mode::Operand::ImmediateU8 { .. }
                    | protected_mode::Operand::ImmediateI16 { .. }
                    | protected_mode::Operand::ImmediateU16 { .. }
                    | protected_mode::Operand::ImmediateI32 { .. }
                    | protected_mode::Operand::ImmediateU32 { .. } => StackSlot::Imm,
                    _ => StackSlot::Unknown,
                };
                pushed_targets.push(pushed);
            } else if opcode == protected_mode::Opcode::PUSHF {
                pushed_targets.push(StackSlot::Unknown);
            } else if matches!(
                opcode,
                protected_mode::Opcode::POP | protected_mode::Opcode::POPF
            ) {
                pushed_targets.pop();
                if opcode == protected_mode::Opcode::POP
                    && inst.operand_count() >= 1
                    && let protected_mode::Operand::Register { reg } = inst.operand(0)
                {
                    lea_targets.remove(&reg.num());
                }
            } else if matches!(
                opcode,
                protected_mode::Opcode::RETF | protected_mode::Opcode::RETURN
            ) {
                let is_far_return = opcode == protected_mode::Opcode::RETF;
                if let Some(target) = pop_return_target(&mut pushed_targets, is_far_return, region)
                {
                    enqueue_cfg_target(
                        target,
                        region,
                        blob.len(),
                        &mut worklist,
                        state.tail_entries,
                    );
                }
            } else if matches!(
                opcode,
                protected_mode::Opcode::JMP | protected_mode::Opcode::CALL
            ) && inst.operand_count() >= 1
                && let protected_mode::Operand::Register { reg } = inst.operand(0)
                && let Some(&target) = lea_targets.get(&reg.num())
            {
                enqueue_cfg_target(
                    target,
                    region,
                    blob.len(),
                    &mut worklist,
                    state.tail_entries,
                );
            } else if opcode == protected_mode::Opcode::MOV
                && inst.operand_count() >= 2
                && let protected_mode::Operand::Register { reg: dst } = inst.operand(0)
            {
                if let protected_mode::Operand::Register { reg: src } = inst.operand(1)
                    && let Some(&target) = lea_targets.get(&src.num())
                {
                    lea_targets.insert(dst.num(), target);
                } else {
                    lea_targets.remove(&dst.num());
                }
            } else if matches!(
                opcode,
                protected_mode::Opcode::ADD | protected_mode::Opcode::SUB
            ) && inst.operand_count() >= 2
                && let protected_mode::Operand::Register { reg: dst } = inst.operand(0)
            {
                if let Some(&existing) = lea_targets.get(&dst.num()) {
                    let is_reloc_reg_adjust =
                        matches!(inst.operand(1), protected_mode::Operand::Register { .. })
                            && existing >= region.tail_start as u64;
                    if !is_reloc_reg_adjust {
                        lea_targets.remove(&dst.num());
                    }
                }
            } else if matches!(
                opcode,
                protected_mode::Opcode::LEA | protected_mode::Opcode::XOR
            ) && inst.operand_count() >= 1
                && let protected_mode::Operand::Register { reg } = inst.operand(0)
            {
                lea_targets.remove(&reg.num());
            }

            // Direct branches.
            if pm_is_branch(opcode) && inst.operand_count() >= 1 {
                let target = match inst.operand(0) {
                    protected_mode::Operand::ImmediateI8 { imm } => {
                        Some(((pc as i64 + len as i64 + i64::from(imm)) as u64, None))
                    }
                    protected_mode::Operand::ImmediateI32 { imm } => {
                        let tgt = (pc as i64 + len as i64 + i64::from(imm)) as u64;
                        let pos = find_pm_field_offset(blob, pc, &sink, i64::from(imm), false);
                        Some((tgt, pos))
                    }
                    _ => None,
                };
                if let Some((target, imm_pos)) = target {
                    if target >= region.start as u64 && target < region.end as u64 {
                        worklist.push_back(target as usize);
                    } else if in_tail_bounds(target, region.tail_start, region.stub_end) {
                        if let Some(pos) = imm_pos {
                            state.references.push((
                                StubReference {
                                    position: pos,
                                    kind: ReferenceKind::RelativeBranch,
                                    target_in_tail: true,
                                },
                                target,
                            ));
                        }
                        if (target as usize) < blob.len() {
                            state.tail_entries.push_back(target);
                        }
                    }
                }
            }

            if pm_terminates_fallthrough(opcode) {
                break;
            }
            pc += len;
        }
    }
}

fn walk_long_mode_cfg(
    blob: &[u8],
    entries: &[usize],
    region: CfgRegion,
    state: &mut CfgWalkState<'_>,
) {
    let decoder = long_mode::InstDecoder::default();
    let mut inst = long_mode::Instruction::default();
    let mut sink = VecSink::new();
    let mut worklist: VecDeque<usize> = entries
        .iter()
        .copied()
        .filter(|&e| e >= region.start && e < region.end)
        .collect();

    while let Some(start_pc) = worklist.pop_front() {
        let mut pc = start_pc;
        let mut lea_targets: HashMap<u8, u64> = HashMap::new();
        let mut pushed_targets: Vec<StackSlot> = Vec::new();
        let mut last_mov_ecx_imm: Option<(usize, usize)> = None;
        let mut saw_shr_ecx_3_at: Option<usize> = None;

        while pc >= region.start && pc < region.end && !state.visited[pc] {
            state.visited[pc] = true;
            sink.records.clear();
            let mut reader = U8Reader::new(&blob[pc..region.end]);
            if decoder
                .decode_with_annotation(&mut inst, &mut reader, &mut sink)
                .is_err()
            {
                break;
            }
            let len = inst.len().to_const() as usize;
            if len == 0 || pc + len > region.end {
                break;
            }
            let opcode = inst.opcode();

            if region.is_head {
                let is_bx_reg = |op| {
                    op == long_mode::Operand::Register {
                        reg: long_mode::RegSpec::ebx(),
                    } || op
                        == long_mode::Operand::Register {
                            reg: long_mode::RegSpec::rbx(),
                        }
                };
                // Capture `subl $_end, %ebx` or `subq $_end, %rbx` in startup_64.
                if opcode == long_mode::Opcode::SUB
                    && inst.operand_count() >= 2
                    && is_bx_reg(inst.operand(0))
                {
                    let imm_val = match inst.operand(1) {
                        long_mode::Operand::ImmediateI32 { imm } => Some(i64::from(imm)),
                        long_mode::Operand::ImmediateU32 { imm } => Some(i64::from(imm)),
                        long_mode::Operand::ImmediateI64 { imm } => Some(imm),
                        _ => None,
                    };
                    if let Some(imm) = imm_val
                        && usize::try_from(imm).is_ok_and(|v| v > region.payload_offset)
                        && let Some(pos) = find_lm_field_offset(blob, pc, &sink, imm, false)
                    {
                        state.stub_end_immediates.push(pos);
                    }
                }

                let is_cx_reg = |op| {
                    op == long_mode::Operand::Register {
                        reg: long_mode::RegSpec::ecx(),
                    } || op
                        == long_mode::Operand::Register {
                            reg: long_mode::RegSpec::rcx(),
                        }
                };
                // Capture `movl $copy_count, %ecx; shr[lq] $3, %[er]cx; std; rep movsq`.
                if opcode == long_mode::Opcode::MOV
                    && inst.operand_count() >= 2
                    && is_cx_reg(inst.operand(0))
                {
                    let imm_val = match inst.operand(1) {
                        long_mode::Operand::ImmediateI32 { imm } => Some(i64::from(imm)),
                        long_mode::Operand::ImmediateU32 { imm } => Some(i64::from(imm)),
                        long_mode::Operand::ImmediateI64 { imm } => Some(imm),
                        _ => None,
                    };
                    if let Some(val) = imm_val
                        && let Some(pos) = find_lm_field_offset(blob, pc, &sink, val, false)
                    {
                        last_mov_ecx_imm = Some((pc, pos));
                        saw_shr_ecx_3_at = None;
                    }
                } else if opcode == long_mode::Opcode::SHR
                    && inst.operand_count() >= 2
                    && is_cx_reg(inst.operand(0))
                    && last_mov_ecx_imm.is_some_and(|(mov_pc, _)| pc.saturating_sub(mov_pc) <= 12)
                {
                    saw_shr_ecx_3_at = Some(pc);
                } else if opcode == long_mode::Opcode::MOVS
                    && let Some(shr_pc) = saw_shr_ecx_3_at
                    && pc.saturating_sub(shr_pc) <= 8
                    && let Some((_, pos)) = last_mov_ecx_imm
                {
                    state.copy_count_candidates.push(pos);
                }
            }

            // Inspect RIP-relative and `[rbx/rbp+disp32]` operands.
            let mut recorded_lea_target = None;
            for idx in 0..inst.operand_count() {
                if let long_mode::Operand::Disp { base, disp } = inst.operand(idx) {
                    if base == long_mode::RegSpec::rip() || base == long_mode::RegSpec::eip() {
                        let target = (pc as i64 + len as i64 + i64::from(disp)) as u64;
                        let crosses = if region.is_head {
                            in_tail_bounds(target, region.tail_start, region.stub_end)
                        } else {
                            target < region.tail_start as u64
                        };
                        if crosses
                            && let Some(pos) =
                                find_lm_field_offset(blob, pc, &sink, i64::from(disp), true)
                        {
                            state.references.push((
                                StubReference {
                                    position: pos,
                                    kind: ReferenceKind::RipRelative,
                                    target_in_tail: region.is_head,
                                },
                                target,
                            ));
                        }
                        if opcode == long_mode::Opcode::LEA
                            && inst.operand_count() >= 1
                            && let long_mode::Operand::Register { reg } = inst.operand(0)
                            && is_tracked_stub_target(target, region)
                        {
                            recorded_lea_target = Some((reg.num(), target));
                        }
                    } else if region.is_head
                        && (base == long_mode::RegSpec::rbx()
                            || base == long_mode::RegSpec::rbp()
                            || base == long_mode::RegSpec::ebx()
                            || base == long_mode::RegSpec::ebp())
                    {
                        let value = u64::from(disp as u32);
                        if in_tail_bounds(value, region.tail_start, region.stub_end)
                            && let Some(pos) =
                                find_lm_field_offset(blob, pc, &sink, i64::from(disp), true)
                        {
                            state.references.push((
                                StubReference {
                                    position: pos,
                                    kind: ReferenceKind::BaseRelative,
                                    target_in_tail: true,
                                },
                                value,
                            ));
                        }
                        if opcode == long_mode::Opcode::LEA
                            && inst.operand_count() >= 1
                            && let long_mode::Operand::Register { reg } = inst.operand(0)
                            && is_tracked_stub_target(value, region)
                        {
                            recorded_lea_target = Some((reg.num(), value));
                        }
                    }
                }
            }
            if let Some((reg_num, target)) = recorded_lea_target {
                lea_targets.insert(reg_num, target);
                if reg_num == long_mode::RegSpec::rsp().num() {
                    pushed_targets.clear();
                }
            } else if opcode == long_mode::Opcode::PUSH && inst.operand_count() >= 1 {
                let pushed = match inst.operand(0) {
                    long_mode::Operand::Register { reg } => lea_targets
                        .get(&reg.num())
                        .copied()
                        .map_or(StackSlot::Unknown, StackSlot::Target),
                    long_mode::Operand::ImmediateI8 { .. }
                    | long_mode::Operand::ImmediateU8 { .. }
                    | long_mode::Operand::ImmediateI16 { .. }
                    | long_mode::Operand::ImmediateU16 { .. }
                    | long_mode::Operand::ImmediateI32 { .. }
                    | long_mode::Operand::ImmediateU32 { .. }
                    | long_mode::Operand::ImmediateI64 { .. } => StackSlot::Imm,
                    _ => StackSlot::Unknown,
                };
                pushed_targets.push(pushed);
            } else if opcode == long_mode::Opcode::PUSHF {
                pushed_targets.push(StackSlot::Unknown);
            } else if matches!(opcode, long_mode::Opcode::POP | long_mode::Opcode::POPF) {
                pushed_targets.pop();
                if opcode == long_mode::Opcode::POP
                    && inst.operand_count() >= 1
                    && let long_mode::Operand::Register { reg } = inst.operand(0)
                {
                    lea_targets.remove(&reg.num());
                }
            } else if matches!(opcode, long_mode::Opcode::RETF | long_mode::Opcode::RETURN) {
                let is_far_return = opcode == long_mode::Opcode::RETF;
                if let Some(target) = pop_return_target(&mut pushed_targets, is_far_return, region)
                {
                    enqueue_cfg_target(
                        target,
                        region,
                        blob.len(),
                        &mut worklist,
                        state.tail_entries,
                    );
                } else if is_far_return && region.is_head {
                    // Fallback for an unresolved far-return trampoline: continue at
                    // the static successor and any tracked targets still on stack.
                    let next_offset = pc + len;
                    if next_offset >= region.start
                        && next_offset < region.payload_offset
                        && !state.visited[next_offset]
                    {
                        worklist.push_back(next_offset);
                    }
                    for slot in pushed_targets.drain(..) {
                        if let StackSlot::Target(entry) = slot {
                            enqueue_cfg_target(
                                entry,
                                region,
                                blob.len(),
                                &mut worklist,
                                state.tail_entries,
                            );
                        }
                    }
                }
            } else if matches!(opcode, long_mode::Opcode::JMP | long_mode::Opcode::CALL)
                && inst.operand_count() >= 1
                && let long_mode::Operand::Register { reg } = inst.operand(0)
                && let Some(&target) = lea_targets.get(&reg.num())
            {
                enqueue_cfg_target(
                    target,
                    region,
                    blob.len(),
                    &mut worklist,
                    state.tail_entries,
                );
            } else if opcode == long_mode::Opcode::MOV
                && inst.operand_count() >= 2
                && let long_mode::Operand::Register { reg: dst } = inst.operand(0)
            {
                if let long_mode::Operand::Register { reg: src } = inst.operand(1)
                    && let Some(&target) = lea_targets.get(&src.num())
                {
                    lea_targets.insert(dst.num(), target);
                } else {
                    lea_targets.remove(&dst.num());
                }
            } else if matches!(opcode, long_mode::Opcode::ADD | long_mode::Opcode::SUB)
                && inst.operand_count() >= 2
                && let long_mode::Operand::Register { reg: dst } = inst.operand(0)
            {
                if let Some(&existing) = lea_targets.get(&dst.num()) {
                    let sign = if opcode == long_mode::Opcode::ADD {
                        1i64
                    } else {
                        -1i64
                    };
                    match inst.operand(1) {
                        // Preserve tail addresses across register-based relocation offset
                        // adjustments such as `leaq .Lrelocated(%rip), %rax; addq %rbp, %rax`.
                        long_mode::Operand::Register { .. }
                            if existing >= region.tail_start as u64 => {}
                        long_mode::Operand::ImmediateI8 { imm } => {
                            let delta = sign * i64::from(imm);
                            if let Some(updated) = existing.checked_add_signed(delta)
                                && is_tracked_stub_target(updated, region)
                            {
                                lea_targets.insert(dst.num(), updated);
                            } else {
                                lea_targets.remove(&dst.num());
                            }
                        }
                        long_mode::Operand::ImmediateI32 { imm } => {
                            let delta = sign * i64::from(imm);
                            if let Some(updated) = existing.checked_add_signed(delta)
                                && is_tracked_stub_target(updated, region)
                            {
                                lea_targets.insert(dst.num(), updated);
                            } else {
                                lea_targets.remove(&dst.num());
                            }
                        }
                        _ => {
                            lea_targets.remove(&dst.num());
                        }
                    }
                }
            } else if opcode == long_mode::Opcode::LEA
                && inst.operand_count() >= 2
                && let long_mode::Operand::Register { reg: dst } = inst.operand(0)
            {
                let propagated = match inst.operand(1) {
                    long_mode::Operand::Disp { base, disp } => lea_targets
                        .get(&base.num())
                        .copied()
                        .and_then(|t| t.checked_add_signed(i64::from(disp)))
                        .filter(|&t| is_tracked_stub_target(t, region)),
                    long_mode::Operand::MemBaseIndexScale {
                        base,
                        index,
                        scale: 1,
                    } => lea_targets
                        .get(&base.num())
                        .copied()
                        .filter(|&t| t >= region.tail_start as u64)
                        .or_else(|| {
                            lea_targets
                                .get(&index.num())
                                .copied()
                                .filter(|&t| t >= region.tail_start as u64)
                        }),
                    long_mode::Operand::MemBaseIndexScaleDisp {
                        base,
                        index,
                        scale,
                        disp,
                    } if scale == 1 && disp == 0 => lea_targets
                        .get(&base.num())
                        .copied()
                        .filter(|&t| t >= region.tail_start as u64)
                        .or_else(|| {
                            lea_targets
                                .get(&index.num())
                                .copied()
                                .filter(|&t| t >= region.tail_start as u64)
                        }),
                    _ => None,
                };
                if dst.num() == long_mode::RegSpec::rsp().num()
                    && !matches!(
                        inst.operand(1),
                        long_mode::Operand::Disp { base, .. }
                            if base == long_mode::RegSpec::rsp()
                                || base == long_mode::RegSpec::esp()
                    )
                {
                    pushed_targets.clear();
                }
                if let Some(target) = propagated {
                    lea_targets.insert(dst.num(), target);
                } else {
                    lea_targets.remove(&dst.num());
                }
            } else if opcode == long_mode::Opcode::XOR
                && inst.operand_count() >= 1
                && let long_mode::Operand::Register { reg } = inst.operand(0)
            {
                lea_targets.remove(&reg.num());
            }

            // Direct branches.
            if lm_is_branch(opcode) && inst.operand_count() >= 1 {
                let target = match inst.operand(0) {
                    long_mode::Operand::ImmediateI8 { imm } => {
                        Some(((pc as i64 + len as i64 + i64::from(imm)) as u64, None))
                    }
                    long_mode::Operand::ImmediateI32 { imm } => {
                        let tgt = (pc as i64 + len as i64 + i64::from(imm)) as u64;
                        let pos = find_lm_field_offset(blob, pc, &sink, i64::from(imm), false);
                        Some((tgt, pos))
                    }
                    _ => None,
                };
                if let Some((target, imm_pos)) = target {
                    if target >= region.start as u64 && target < region.end as u64 {
                        worklist.push_back(target as usize);
                    } else if region.is_head
                        && in_tail_bounds(target, region.tail_start, region.stub_end)
                    {
                        if let Some(pos) = imm_pos {
                            state.references.push((
                                StubReference {
                                    position: pos,
                                    kind: ReferenceKind::RelativeBranch,
                                    target_in_tail: true,
                                },
                                target,
                            ));
                        }
                        if (target as usize) < blob.len() {
                            state.tail_entries.push_back(target);
                        }
                    } else if !region.is_head
                        && target < region.tail_start as u64
                        && let Some(pos) = imm_pos
                    {
                        state.references.push((
                            StubReference {
                                position: pos,
                                kind: ReferenceKind::RelativeBranch,
                                target_in_tail: false,
                            },
                            target,
                        ));
                    }
                }
            }

            if lm_terminates_fallthrough(opcode) {
                break;
            }
            pc += len;
        }
    }
}

/// Walk the stub head (`[0..payload_offset)`) once, capturing `_end` immediates,
/// the copy-count immediate, and candidate head-to-tail references/entries.
pub(crate) fn analyze_stub_head(
    blob: &[u8],
    payload_offset: usize,
    tail_start: usize,
) -> StubHeadAnalysis {
    let mut visited = vec![false; blob.len()];
    let mut tail_entries = VecDeque::new();
    let mut head_refs = Vec::new();
    let mut stub_end_immediates = Vec::new();
    let mut copy_count_candidates = Vec::new();

    {
        let mut state = CfgWalkState {
            visited: &mut visited,
            tail_entries: &mut tail_entries,
            references: &mut head_refs,
            stub_end_immediates: &mut stub_end_immediates,
            copy_count_candidates: &mut copy_count_candidates,
        };

        if payload_offset > STARTUP_64_OFFSET {
            walk_protected_mode_cfg(
                blob,
                0,
                CfgRegion {
                    start: 0,
                    end: STARTUP_64_OFFSET.min(payload_offset),
                    is_head: true,
                    payload_offset,
                    tail_start,
                    stub_end: None,
                },
                &mut state,
            );
            walk_long_mode_cfg(
                blob,
                &[STARTUP_64_OFFSET],
                CfgRegion {
                    start: STARTUP_64_OFFSET,
                    end: payload_offset,
                    is_head: true,
                    payload_offset,
                    tail_start,
                    stub_end: None,
                },
                &mut state,
            );
        } else {
            walk_long_mode_cfg(
                blob,
                &[0],
                CfgRegion {
                    start: 0,
                    end: payload_offset,
                    is_head: true,
                    payload_offset,
                    tail_start,
                    stub_end: None,
                },
                &mut state,
            );
        }
    }

    StubHeadAnalysis {
        visited,
        head_refs,
        head_tail_entries: tail_entries.into_iter().collect(),
        stub_end_immediates,
        copy_count_candidates,
    }
}

/// Complete CFG analysis across the stub tail using a previously walked head.
pub(crate) fn finish_stub_cfg(
    blob: &[u8],
    payload_offset: usize,
    tail_start: usize,
    stub_end: usize,
    mut head: StubHeadAnalysis,
) -> Result<StubCfgAnalysis> {
    let mut references: Vec<StubReference> = head
        .head_refs
        .into_iter()
        .filter_map(|(reference, target)| {
            (!reference.target_in_tail || target <= stub_end as u64).then_some(reference)
        })
        .collect();

    let mut initial_tail: Vec<usize> = head
        .head_tail_entries
        .into_iter()
        .filter(|&target| target <= stub_end as u64 && (target as usize) < blob.len())
        .map(|target| target as usize)
        .collect();
    initial_tail.sort_unstable();
    initial_tail.dedup();

    if tail_start < blob.len() {
        ensure!(
            !initial_tail.is_empty(),
            "x86-64 compressed stub CFG found no tail entry points"
        );
        let mut dummy_tail_entries = VecDeque::new();
        let mut tail_refs = Vec::new();
        let mut state = CfgWalkState {
            visited: &mut head.visited,
            tail_entries: &mut dummy_tail_entries,
            references: &mut tail_refs,
            stub_end_immediates: &mut head.stub_end_immediates,
            copy_count_candidates: &mut head.copy_count_candidates,
        };
        walk_long_mode_cfg(
            blob,
            &initial_tail,
            CfgRegion {
                start: tail_start,
                end: blob.len(),
                is_head: false,
                payload_offset,
                tail_start,
                stub_end: Some(stub_end),
            },
            &mut state,
        );
        references.extend(tail_refs.into_iter().map(|(reference, _)| reference));
    }

    references.sort_by_key(|r| r.position);
    references.dedup_by_key(|r| r.position);
    head.stub_end_immediates.sort_unstable();
    head.stub_end_immediates.dedup();
    head.copy_count_candidates.sort_unstable();
    head.copy_count_candidates.dedup();

    Ok(StubCfgAnalysis {
        references,
        stub_end_immediates: head.stub_end_immediates,
        copy_count_position: (head.copy_count_candidates.len() == 1)
            .then(|| head.copy_count_candidates[0]),
    })
}

#[cfg(test)]
pub(crate) fn analyze_stub_cfg(
    blob: &[u8],
    payload_offset: usize,
    tail_start: usize,
    stub_end: usize,
) -> Result<StubCfgAnalysis> {
    let head = analyze_stub_head(blob, payload_offset, tail_start);
    finish_stub_cfg(blob, payload_offset, tail_start, stub_end, head)
}

pub(crate) fn extract_stub_end_from_immediates(blob: &[u8], immediates: &[usize]) -> Result<usize> {
    ensure!(
        !immediates.is_empty(),
        "cannot recover the compressed stub's _end"
    );
    let mut matches = Vec::with_capacity(immediates.len());
    for &position in immediates {
        matches.push(usize::try_from(read_u32(blob, position)?)?);
    }
    matches.sort_unstable();
    matches.dedup();
    let candidate = matches
        .first()
        .copied()
        .context("cannot recover the compressed stub's _end")?;
    ensure!(
        matches.len() == 1,
        "ambiguous compressed stub _end ({} candidates)",
        matches.len()
    );
    Ok(candidate)
}

/// Every reference that crosses the payload boundary has to be adjusted when
/// the stub data after the payload moves.
#[cfg(test)]
#[allow(dead_code)]
pub fn collect_stub_references(
    blob: &[u8],
    payload_offset: usize,
    payload_length: usize,
    stub_end: usize,
) -> Result<Vec<StubReference>> {
    let tail_start = payload_offset + payload_length;
    ensure!(
        stub_end > tail_start,
        "compressed stub end 0x{stub_end:x} is not past the payload; unsupported layout"
    );
    Ok(analyze_stub_cfg(blob, payload_offset, tail_start, stub_end)?.references)
}

/// Positions of the immediates of the `sub[lq] $_end, %[er]bx` instructions in
/// the stub head, discovered via CFG decoding.
#[cfg(test)]
#[allow(dead_code)]
pub fn find_stub_end_immediates(blob: &[u8], payload_offset: usize) -> Result<Vec<usize>> {
    let mut immediates = analyze_stub_head(blob, payload_offset, blob.len()).stub_end_immediates;
    immediates.sort_unstable();
    immediates.dedup();
    ensure!(
        !immediates.is_empty(),
        "cannot recover the compressed stub's _end"
    );
    Ok(immediates)
}

/// The stub stores `_end - startup_32` in `%ebx`/`%rbx`; `_end` is the end
/// of the stub's own image and bounds every link-time offset.
#[cfg(test)]
#[allow(dead_code)]
pub fn find_stub_end(blob: &[u8], payload_offset: usize) -> Result<usize> {
    let immediates = find_stub_end_immediates(blob, payload_offset)?;
    extract_stub_end_from_immediates(blob, &immediates)
}

/// `input_len`/`output_len` are two adjacent 32-bit values in the stub's
/// rodata: the compressed payload size and the decompressed image size.
pub fn find_stub_lengths(
    blob: &[u8],
    payload_offset: usize,
    payload_length: usize,
    old_content_length: usize,
) -> Result<usize> {
    let mut needle = Vec::with_capacity(8);
    needle.extend_from_slice(&u32::try_from(payload_length)?.to_le_bytes());
    needle.extend_from_slice(&u32::try_from(old_content_length)?.to_le_bytes());
    let mut matches = Vec::new();
    let mut search_from = payload_offset + payload_length;
    while let Some(position) = find_subslice(blob, &needle, search_from) {
        matches.push(position);
        search_from = position + 1;
    }
    ensure!(
        matches.len() == 1,
        "cannot uniquely locate the compressed stub's input_len/output_len ({} matches)",
        matches.len()
    );
    Ok(matches[0])
}
