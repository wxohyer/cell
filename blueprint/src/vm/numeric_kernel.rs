//! 无装箱、跨样本零分配复用的标量数值批处理内核（`NumericBatch` 高速通道）。
//!
//! 复用于 `PreparedProgram::prepare()` 编译出的不可变 `BytecodeModule`，针对
//! `CheckedNumericFunction`（纯标量输入、局部变量、算术、比较、`MathExpression`、
//! `Branch`/`Select`、非递归纯函数调用以及无状态内建 `LibraryFunction`）：
//! - 整个批次（如 4096 点曲线采样）仅分配一次寄存器栈与轻量调用栈，样本间原位重置；
//! - 零 `ProgramInvocation` 重建、零 `BTreeMap` 拷贝、零 `RunBudget` 原子 CAS、零 `Value` 装箱；
//! - 严格遵守每切片 `slice_steps` 公平抢占（支持在单样本内部任意基本块挂起续跑）与累计总步数预算。

use super::chunk::{BytecodeModule, CompiledChunk, EffectBitset};
use super::exec_fast::{cast_value_in, cast_vm_val_to_i64, checked_f64, eval_math_binary, eval_math_unary, read_f64};
use super::opcode::{MathBinaryOp, MathUnaryOp, Opcode, decode_compare_mode};
use super::value::VmVal;
use crate::{
    CheckedNumericFunction, EffectCallId, EntryKey, ExecutionLimits, Host, InvocationScope,
    LibraryCallError, LibraryCallErrorKind, NamedValues, NumericEvalSliceOutcome,
    NumericScalarSample, PreparedProgram, SourceLocation, Value, ValueType,
};
use blueprint_definition::CompareMode;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use std::collections::BTreeMap;
use std::sync::Arc;

/// 轻量标量调用帧（32 字节级，无 HashMap / 无续体 / 无延迟队列）。
#[derive(Clone, Debug)]
struct NumericFrame {
    chunk_idx: u16,
    pc: u32,
    base: usize,
    caller_call_desc: Option<u16>,
    /// Effect 就绪位图（共享 `EffectBitset`，越界自动扩展，避免静默丢弃）。
    effect_bits: EffectBitset,
}

impl NumericFrame {
    #[inline]
    fn new(chunk_idx: u16, base: usize, caller_call_desc: Option<u16>, effect_slots: u16) -> Self {
        Self {
            chunk_idx,
            pc: 0,
            base,
            caller_call_desc,
            effect_bits: EffectBitset::with_capacity(effect_slots),
        }
    }

    #[inline]
    fn reset_in_place(&mut self) {
        self.pc = 0;
        self.effect_bits.clear();
    }

    #[inline]
    fn mark_effect_ready(&mut self, slot: u16) {
        self.effect_bits.mark_ready(slot);
    }

    #[inline]
    fn is_effect_ready(&self, slot: u16) -> bool {
        self.effect_bits.is_ready(slot)
    }
}

/// 直线型无装箱 `f64` 指令操作码（全值 `Copy`，零 `VmVal` 判别、零 `Arc` Drop 检查）。
#[derive(Clone, Copy, Debug)]
enum F64OpKind {
    Move,
    /// `bool` 标志表示是否来自 MathExpression（要求结果有限）。
    Add(bool),
    Sub,
    Mul(bool),
    Div,
    Rem,
    Pow,
    Neg,
    Square,
    Unary(MathUnaryOp),
    Binary(MathBinaryOp),
    Clamp,
    Lerp,
    NearlyEq,
    EnsureFinite,
    Cmp(CompareMode),
    NotBool,
    XorBool,
    CastToBool,
}

/// 直线型无装箱 `f64` 指令条目（16 字节紧凑只读结构）。
#[derive(Clone, Copy, Debug)]
struct F64Op {
    kind: F64OpKind,
    dst: u16,
    a: u16,
    b: u16,
    c: u16,
    /// 原始字节码 PC（仅在故障时用于反查冷表 `SourceLocation`）。
    src_pc: u32,
}

/// 单块无分支纯 `f64`/布尔函数的真无装箱执行计划。
///
/// - 寄存器区为紧凑连续的 `Vec<f64>`（每槽 8 字节，无 Drop 粘滞代码）；
/// - 固定参数与常量在构造期预载并做副本/冗余有限校验折叠；
/// - 每次采样仅写 `regs[x_slot] = x` 后直跑紧凑 `f64` 指令流。
struct UnboxedF64Plan {
    ops: Box<[F64Op]>,
    regs: Vec<f64>,
    x_slot: usize,
    y_reg: usize,
    valid_reg: Option<usize>,
    /// 单样本固定逻辑步数（与 `CompiledChunk` 全路径 `ChargeBlock` 之和完全一致）。
    fixed_steps: u32,
    /// 有局部变量时的默认值重置表（纯数学公式通常为空，零开销）。
    local_resets: Box<[(usize, f64)]>,
}

impl UnboxedF64Plan {
    fn try_build(
        chunk: &CompiledChunk,
        init_stack: &[VmVal],
        x_slot: u16,
        y_out_idx: usize,
        valid_out_idx: Option<usize>,
        budget_remaining: usize,
    ) -> Option<Self> {
        let reg_count = chunk.reg_count as usize;
        // 构造前先估算计划与分析表保守上界并校验剩余私有预算，防止先分配后检查造成内存峰值超限。
        let est_plan_bytes = std::mem::size_of::<UnboxedF64Plan>()
            .saturating_add(chunk.code.len().saturating_mul(std::mem::size_of::<F64Op>()))
            .saturating_add(reg_count.saturating_mul(std::mem::size_of::<f64>()))
            .saturating_add(
                chunk
                    .local_defaults
                    .len()
                    .saturating_mul(std::mem::size_of::<(usize, f64)>()),
            );
        if est_plan_bytes > budget_remaining {
            return None;
        }
        // 1. 预扫线性路径（跟随无条件 Jump，拦截环或任意分支/调用）并统计寄存器写入次数。
        let mut linear_pcs = Vec::with_capacity(chunk.code.len());
        let mut visited = vec![false; chunk.code.len()];
        let mut write_counts = vec![0u32; reg_count];
        let mut pc = 0usize;
        let mut fixed_steps = 0u32;
        let mut ret_instr: Option<(u16, u16)> = None;

        while pc < chunk.code.len() {
            if visited[pc] {
                return None;
            }
            visited[pc] = true;
            let instr = chunk.code[pc];
            match instr.op {
                Opcode::Jump => {
                    pc = instr.jump_target() as usize;
                    continue;
                }
                Opcode::ChargeBlock => {
                    fixed_steps = fixed_steps.checked_add(u32::from(instr.a))?;
                    pc += 1;
                    continue;
                }
                Opcode::Return => {
                    ret_instr = Some((instr.a, instr.b));
                    break;
                }
                Opcode::MarkEffectReady | Opcode::CheckEffectReady => {
                    // 直线无分支路径若遇到 CheckEffectReady 直接交通用内核校验以保证语义严密。
                    if instr.op == Opcode::CheckEffectReady {
                        return None;
                    }
                    pc += 1;
                    continue;
                }
                Opcode::LoadConst
                | Opcode::LoadBool
                | Opcode::Move
                | Opcode::SetLocal
                | Opcode::AddF64
                | Opcode::SubF64
                | Opcode::MulF64
                | Opcode::DivF64
                | Opcode::RemF64
                | Opcode::PowF64
                | Opcode::NegF64
                | Opcode::CmpF64
                | Opcode::MathUnaryF64
                | Opcode::MathBinaryF64
                | Opcode::ClampF64
                | Opcode::LerpF64
                | Opcode::NearlyEqF64
                | Opcode::EnsureFiniteF64
                | Opcode::NotBool
                | Opcode::XorBool
                | Opcode::CastToBool => {
                    let dst = instr.a as usize;
                    if dst >= reg_count {
                        return None;
                    }
                    write_counts[dst] = write_counts[dst].saturating_add(1);
                    linear_pcs.push(pc);
                    pc += 1;
                }
                _ => return None,
            }
        }
        let (ret_base, ret_count) = ret_instr?;
        if y_out_idx >= ret_count as usize
            || valid_out_idx.is_some_and(|idx| idx >= ret_count as usize)
        {
            return None;
        }
        if fixed_steps == 0 {
            return None;
        }

        // 2. 初始化扁平 `Vec<f64>` 寄存器与常量/别名表。
        let mut regs = vec![0.0f64; reg_count];
        let mut is_const = vec![false; reg_count];
        let mut alias: Vec<u16> = (0..reg_count as u16).collect();
        for (slot, val) in init_stack.iter().enumerate().take(chunk.inputs.len()) {
            if slot == x_slot as usize {
                continue;
            }
            match val {
                VmVal::Float(v) if v.is_finite() => {
                    regs[slot] = *v;
                    is_const[slot] = true;
                }
                _ => return None,
            }
        }
        let mut local_resets = Vec::with_capacity(chunk.local_defaults.len());
        let local_base = chunk.local_base as usize;
        for (i, default_val) in chunk.local_defaults.iter().enumerate() {
            // 遇到 None 局部默认值直接回退通用内核，禁止静默将未初始化 None 强制转成 0.0。
            let v = match default_val {
                VmVal::Float(f) if f.is_finite() => *f,
                VmVal::Bool(b) => {
                    if *b {
                        1.0
                    } else {
                        0.0
                    }
                }
                _ => return None,
            };
            regs[local_base + i] = v;
            local_resets.push((local_base + i, v));
        }

        // 3. 降级为无装箱 `F64Op` 序列，同时折叠静态常量、固定参数 `EnsureFiniteF64` 与一次性 `Move`。
        let mut ops = Vec::with_capacity(linear_pcs.len());
        for src_pc in linear_pcs {
            let instr = chunk.code[src_pc];
            let dst = instr.a;
            let single_write = write_counts[dst as usize] == 1
                && !(dst as usize >= local_base
                    && (dst as usize) < local_base + chunk.local_defaults.len());
            match instr.op {
                Opcode::LoadConst => {
                    let v = match &chunk.consts[instr.b as usize] {
                        VmVal::Float(f) if f.is_finite() => *f,
                        VmVal::Bool(b) => {
                            if *b {
                                1.0
                            } else {
                                0.0
                            }
                        }
                        _ => return None,
                    };
                    if single_write {
                        regs[dst as usize] = v;
                        is_const[dst as usize] = true;
                    } else {
                        return None;
                    }
                }
                Opcode::LoadBool => {
                    let v = if instr.flags != 0 { 1.0 } else { 0.0 };
                    if single_write {
                        regs[dst as usize] = v;
                        is_const[dst as usize] = true;
                    } else {
                        return None;
                    }
                }
                Opcode::EnsureFiniteF64 => {
                    let src = alias[instr.b as usize];
                    let src_is_local = (src as usize) >= local_base
                        && (src as usize) < local_base + chunk.local_defaults.len();
                    let src_immutable =
                        !src_is_local && (is_const[src as usize] || src == x_slot);
                    // 仅当源寄存器为不可变常量或每次样本入口已校验有限的 x 时才能别名消除，
                    // 否则保留 EnsureFinite 运行时校验，避免可变局部变量覆写或非有限值泄漏。
                    if single_write && src_immutable {
                        alias[dst as usize] = src;
                        is_const[dst as usize] = is_const[src as usize];
                    } else {
                        ops.push(F64Op {
                            kind: F64OpKind::EnsureFinite,
                            dst,
                            a: src,
                            b: 0,
                            c: 0,
                            src_pc: src_pc as u32,
                        });
                    }
                }
                Opcode::Move => {
                    let src = alias[instr.b as usize];
                    let src_is_local = (src as usize) >= local_base
                        && (src as usize) < local_base + chunk.local_defaults.len();
                    let src_immutable = !src_is_local
                        && (is_const[src as usize]
                            || src == x_slot
                            || write_counts[src as usize] <= 1);
                    if single_write && src_immutable {
                        alias[dst as usize] = src;
                        is_const[dst as usize] = is_const[src as usize];
                    } else {
                        ops.push(F64Op {
                            kind: F64OpKind::Move,
                            dst,
                            a: src,
                            b: 0,
                            c: 0,
                            src_pc: src_pc as u32,
                        });
                    }
                }
                Opcode::SetLocal => {
                    let src = alias[instr.b as usize];
                    ops.push(F64Op {
                        kind: F64OpKind::Move,
                        dst,
                        a: src,
                        b: 0,
                        c: 0,
                        src_pc: src_pc as u32,
                    });
                }
                Opcode::AddF64
                | Opcode::SubF64
                | Opcode::MulF64
                | Opcode::DivF64
                | Opcode::RemF64
                | Opcode::PowF64 => {
                    let a = alias[instr.b as usize];
                    let b = alias[instr.c as usize];
                    let kind = match instr.op {
                        Opcode::AddF64 => F64OpKind::Add(instr.flags != 0),
                        Opcode::SubF64 => F64OpKind::Sub,
                        Opcode::MulF64 => F64OpKind::Mul(instr.flags != 0),
                        Opcode::DivF64 => F64OpKind::Div,
                        Opcode::RemF64 => F64OpKind::Rem,
                        _ => F64OpKind::Pow,
                    };
                    ops.push(F64Op {
                        kind,
                        dst,
                        a,
                        b,
                        c: 0,
                        src_pc: src_pc as u32,
                    });
                }
                Opcode::NegF64 => {
                    let a = alias[instr.b as usize];
                    ops.push(F64Op {
                        kind: F64OpKind::Neg,
                        dst,
                        a,
                        b: 0,
                        c: 0,
                        src_pc: src_pc as u32,
                    });
                }
                Opcode::MathUnaryF64 => {
                    let a = alias[instr.b as usize];
                    let op = MathUnaryOp::from_u8(instr.flags)?;
                    let kind = if op == MathUnaryOp::Square {
                        F64OpKind::Square
                    } else {
                        F64OpKind::Unary(op)
                    };
                    ops.push(F64Op {
                        kind,
                        dst,
                        a,
                        b: 0,
                        c: 0,
                        src_pc: src_pc as u32,
                    });
                }
                Opcode::MathBinaryF64 => {
                    let a = alias[instr.b as usize];
                    let b = alias[instr.c as usize];
                    let op = MathBinaryOp::from_u8(instr.flags)?;
                    ops.push(F64Op {
                        kind: F64OpKind::Binary(op),
                        dst,
                        a,
                        b,
                        c: 0,
                        src_pc: src_pc as u32,
                    });
                }
                Opcode::ClampF64 | Opcode::LerpF64 | Opcode::NearlyEqF64 => {
                    let [r0, r1, r2] = chunk.ternary_descs[instr.b as usize];
                    let kind = match instr.op {
                        Opcode::ClampF64 => F64OpKind::Clamp,
                        Opcode::LerpF64 => F64OpKind::Lerp,
                        _ => F64OpKind::NearlyEq,
                    };
                    ops.push(F64Op {
                        kind,
                        dst,
                        a: alias[r0 as usize],
                        b: alias[r1 as usize],
                        c: alias[r2 as usize],
                        src_pc: src_pc as u32,
                    });
                }
                Opcode::CmpF64 => {
                    let a = alias[instr.b as usize];
                    let b = alias[instr.c as usize];
                    let mode = decode_compare_mode(instr.flags)?;
                    ops.push(F64Op {
                        kind: F64OpKind::Cmp(mode),
                        dst,
                        a,
                        b,
                        c: 0,
                        src_pc: src_pc as u32,
                    });
                }
                Opcode::NotBool => {
                    ops.push(F64Op {
                        kind: F64OpKind::NotBool,
                        dst,
                        a: alias[instr.b as usize],
                        b: 0,
                        c: 0,
                        src_pc: src_pc as u32,
                    });
                }
                Opcode::XorBool => {
                    ops.push(F64Op {
                        kind: F64OpKind::XorBool,
                        dst,
                        a: alias[instr.b as usize],
                        b: alias[instr.c as usize],
                        c: 0,
                        src_pc: src_pc as u32,
                    });
                }
                Opcode::CastToBool => {
                    ops.push(F64Op {
                        kind: F64OpKind::CastToBool,
                        dst,
                        a: alias[instr.b as usize],
                        b: 0,
                        c: 0,
                        src_pc: src_pc as u32,
                    });
                }
                _ => return None,
            }
        }

        let y_reg = alias[ret_base as usize + y_out_idx] as usize;
        let valid_reg = valid_out_idx.map(|i| alias[ret_base as usize + i] as usize);
        Some(Self {
            ops: ops.into_boxed_slice(),
            regs,
            x_slot: x_slot as usize,
            y_reg,
            valid_reg,
            fixed_steps,
            local_resets: local_resets.into_boxed_slice(),
        })
    }

    /// 极速直线批量循环：直接操作 `&mut [f64]`，返回 `(next_index, completed_all)` 或 `(Option<fault_pc>, err)`。
    #[inline]
    fn eval_batch<F: FnMut(NumericScalarSample)>(
        &mut self,
        xs: &[f64],
        mut cur_index: usize,
        remaining: &mut u32,
        consumed: &mut u32,
        total_steps: &mut u64,
        on_sample: &mut F,
    ) -> Result<(usize, bool), (Option<u32>, String)> {
        let fixed_steps = self.fixed_steps;
        let x_slot = self.x_slot;
        let y_reg = self.y_reg;
        let valid_reg = self.valid_reg;
        let ops = &self.ops;
        let local_resets = &self.local_resets;
        let regs = &mut self.regs;

        while cur_index < xs.len() && *remaining >= fixed_steps {
            // 输入有限性校验严格先于整样本步数预扣，保证与通用内核故障计费口径一致。
            let x = xs[cur_index];
            if !x.is_finite() {
                return Err((None, "numeric sample input x must be finite Number".into()));
            }
            *remaining -= fixed_steps;
            *consumed = consumed.saturating_add(fixed_steps);
            *total_steps = total_steps.saturating_add(u64::from(fixed_steps));

            if !local_resets.is_empty() {
                for &(slot, val) in local_resets.iter() {
                    regs[slot] = val;
                }
            }
            regs[x_slot] = x;

            for op in ops.iter() {
                let val = match op.kind {
                    F64OpKind::Move => regs[op.a as usize],
                    F64OpKind::Add(require_finite) => {
                        let v = regs[op.a as usize] + regs[op.b as usize];
                        if require_finite && !v.is_finite() {
                            return Err((
                                Some(op.src_pc),
                                "数学表达式产生非有限数值（NaN 或无穷大）".into(),
                            ));
                        }
                        v
                    }
                    F64OpKind::Sub => {
                        let v = regs[op.a as usize] - regs[op.b as usize];
                        if !v.is_finite() {
                            return Err((Some(op.src_pc), "nonfinite subtraction".into()));
                        }
                        v
                    }
                    F64OpKind::Mul(require_finite) => {
                        let v = regs[op.a as usize] * regs[op.b as usize];
                        if require_finite && !v.is_finite() {
                            return Err((
                                Some(op.src_pc),
                                "数学表达式产生非有限数值（NaN 或无穷大）".into(),
                            ));
                        }
                        v
                    }
                    F64OpKind::Div => {
                        let r = regs[op.b as usize];
                        if r == 0.0 {
                            return Err((Some(op.src_pc), "division by zero".into()));
                        }
                        let v = regs[op.a as usize] / r;
                        if !v.is_finite() {
                            return Err((Some(op.src_pc), "nonfinite division".into()));
                        }
                        v
                    }
                    F64OpKind::Rem => {
                        let r = regs[op.b as usize];
                        if r == 0.0 {
                            return Err((Some(op.src_pc), "数学表达式取模除数为 0".into()));
                        }
                        checked_f64(regs[op.a as usize] % r).map_err(|e| (Some(op.src_pc), e))?
                    }
                    F64OpKind::Pow => checked_f64(regs[op.a as usize].powf(regs[op.b as usize]))
                        .map_err(|e| (Some(op.src_pc), e))?,
                    F64OpKind::Neg => {
                        checked_f64(-regs[op.a as usize]).map_err(|e| (Some(op.src_pc), e))?
                    }
                    F64OpKind::Square => {
                        let x0 = regs[op.a as usize];
                        let v = x0 * x0;
                        if !v.is_finite() {
                            return Err((
                                Some(op.src_pc),
                                "数学表达式产生非有限数值（NaN 或无穷大）".into(),
                            ));
                        }
                        v
                    }
                    F64OpKind::Unary(uop) => {
                        eval_math_unary(uop, regs[op.a as usize]).map_err(|e| (Some(op.src_pc), e))?
                    }
                    F64OpKind::Binary(bop) => {
                        eval_math_binary(bop, regs[op.a as usize], regs[op.b as usize])
                            .map_err(|e| (Some(op.src_pc), e))?
                    }
                    F64OpKind::Clamp => {
                        let v = regs[op.a as usize];
                        if !v.is_finite() {
                            return Err((Some(op.src_pc), "Clamp expects finite value".into()));
                        }
                        let lo = regs[op.b as usize];
                        let hi = regs[op.c as usize];
                        let lo = if lo.is_finite() { lo } else { 0.0 };
                        let hi = if hi.is_finite() { hi } else { 1.0 };
                        let (a, b) = if lo <= hi { (lo, hi) } else { (hi, lo) };
                        v.clamp(a, b)
                    }
                    F64OpKind::Lerp => {
                        let x0 = regs[op.a as usize];
                        let y0 = regs[op.b as usize];
                        let alpha = regs[op.c as usize];
                        checked_f64(x0 + (y0 - x0) * alpha).map_err(|e| (Some(op.src_pc), e))?
                    }
                    F64OpKind::NearlyEq => {
                        let l = regs[op.a as usize];
                        let r = regs[op.b as usize];
                        let raw_tol = regs[op.c as usize];
                        let tol = if raw_tol.is_finite() {
                            raw_tol.max(0.0)
                        } else {
                            1e-4
                        };
                        if l.is_finite() && r.is_finite() && (l - r).abs() <= tol {
                            1.0
                        } else {
                            0.0
                        }
                    }
                    F64OpKind::EnsureFinite => {
                        let v = regs[op.a as usize];
                        if !v.is_finite() {
                            return Err((
                                Some(op.src_pc),
                                "数学表达式输入包含非有限数值（NaN 或无穷大）".into(),
                            ));
                        }
                        v
                    }
                    F64OpKind::Cmp(mode) => {
                        let l = regs[op.a as usize];
                        let r = regs[op.b as usize];
                        let ok = match mode {
                            CompareMode::Equal => l == r,
                            CompareMode::NotEqual => l != r,
                            _ => {
                                if !l.is_finite() || !r.is_finite() {
                                    return Err((
                                        Some(op.src_pc),
                                        "Compare order expects finite compatible numbers".into(),
                                    ));
                                }
                                match mode {
                                    CompareMode::Less => l < r,
                                    CompareMode::LessEqual => l <= r,
                                    CompareMode::Greater => l > r,
                                    CompareMode::GreaterEqual => l >= r,
                                    _ => unreachable!(),
                                }
                            }
                        };
                        if ok { 1.0 } else { 0.0 }
                    }
                    F64OpKind::NotBool => {
                        if regs[op.a as usize] == 0.0 {
                            1.0
                        } else {
                            0.0
                        }
                    }
                    F64OpKind::XorBool => {
                        let l = regs[op.a as usize] != 0.0;
                        let r = regs[op.b as usize] != 0.0;
                        if l ^ r { 1.0 } else { 0.0 }
                    }
                    F64OpKind::CastToBool => {
                        if regs[op.a as usize] != 0.0 {
                            1.0
                        } else {
                            0.0
                        }
                    }
                };
                regs[op.dst as usize] = val;
            }

            let y = regs[y_reg];
            if !y.is_finite() {
                return Err((None, "numeric result y must be finite Number".into()));
            }
            let valid = valid_reg.is_none_or(|r| regs[r] != 0.0);
            on_sample(NumericScalarSample { x, y, valid });
            cur_index += 1;
        }
        Ok((cur_index, cur_index >= xs.len()))
    }
}

/// 可跨样本零分配复用的无装箱标量字节码求值器内核。
pub(crate) struct NumericKernel {
    prepared: Arc<PreparedProgram>,
    module: Arc<BytecodeModule>,
    root_chunk_idx: u16,
    x_slot: u16,
    y_out_idx: usize,
    valid_out_idx: Option<usize>,
    limits: ExecutionLimits,
    /// 单块纯 `f64` 直线无装箱高速路径（命中时绕过 16 字节 `VmVal` 枚举判别与 Drop 检查）。
    unboxed_plan: Option<UnboxedF64Plan>,
    /// 跨样本共享的扁平寄存器栈（永不释放容量）。
    value_stack: Vec<VmVal>,
    /// 跨样本复用的调用栈。
    frames: Vec<NumericFrame>,
    /// 当前是否正处于一个尚未完成的样本内部。
    sample_active: bool,
    /// 当前挂起样本对应的批次游标（续跑时强校验绑定，防止错位续跑）。
    sample_index: usize,
    /// 当前正在求值的样本输入 `x`。
    current_x: f64,
    /// 跨切片未偿清的基本块步数欠账（确保小切片下绝不超发步数且总步数精确）。
    step_debt: u32,
    /// 批次累计已消耗步数。
    total_steps: u64,
    /// 批次累计占用逻辑字节数（构造时一次性计费，跨样本零重复增长）。
    retained_bytes: usize,
    /// 供极少数调用内建 `LibraryFunction` 的数值函数生成确定性 `EffectCallId`。
    ordinal: u64,
    /// 最近一次调用内建函数库产生的结构化错误。
    last_library_error: Option<LibraryCallError>,
}

impl NumericKernel {
    /// 尝试基于已校验的 `CheckedNumericFunction` 构造批处理标量内核。
    ///
    /// 若程序未编译出字节码模块（如旧式无执行流入口），返回 `Ok(None)` 交由调用方回退。
    pub(crate) fn try_new(
        checked: &CheckedNumericFunction,
        parameters: &NamedValues,
        limits: ExecutionLimits,
    ) -> Result<Option<Self>, String> {
        checked.validate_parameters(parameters)?;
        let prepared = checked.prepared().clone();
        let selector = checked.selector().clone();
        if limits.steps == 0
            || limits.steps > 100_000
            || limits.depth == 0
            || limits.depth > 64
            || limits.retained_bytes > 16 * 1024 * 1024
            || limits.value_bytes > 1024 * 1024
        {
            return Err("execution limits exceed the supported invocation bounds".into());
        }
        let Some(module) = prepared.bytecode().cloned() else {
            return Ok(None);
        };
        let Some(root_chunk_idx) = module.chunk_index(EntryKey::Function(selector.function)) else {
            return Ok(None);
        };
        let root_chunk = module.chunk(root_chunk_idx);

        // 静态解析 x 输入槽位与 y / valid 输出偏移。
        let Some(x_slot_usize) = root_chunk
            .inputs
            .iter()
            .position(|(port, _)| *port == selector.x)
        else {
            return Ok(None);
        };
        let Some(y_out_idx) = root_chunk
            .outputs
            .iter()
            .position(|(port, _)| *port == selector.y)
        else {
            return Ok(None);
        };
        let valid_out_idx = match selector.valid {
            None => None,
            Some(v_port) => match root_chunk.outputs.iter().position(|(p, _)| *p == v_port) {
                Some(idx) => Some(idx),
                None => return Ok(None),
            },
        };

        // 一次性预分配根帧寄存器并写入固定参数快照（输入寄存器槽位只读，跨样本直接复用）。
        let reg_count = root_chunk.reg_count as usize;
        let initial_bytes = std::mem::size_of::<Self>()
            .saturating_add(reg_count.saturating_mul(std::mem::size_of::<VmVal>()))
            .saturating_add(std::mem::size_of::<NumericFrame>() * 4)
            .saturating_add(128);
        if initial_bytes > limits.retained_bytes {
            return Err("invocation private control budget exhausted".into());
        }

        let mut value_stack = vec![VmVal::None; reg_count];
        for (slot, (port_id, _)) in root_chunk.inputs.iter().enumerate() {
            if *port_id == selector.x {
                continue;
            }
            let Some(Value::Float(v)) = parameters.get(port_id) else {
                return Err(
                    "numeric function requires an exact finite Number parameter snapshot".into(),
                );
            };
            if !v.is_finite() {
                return Err(
                    "numeric function requires an exact finite Number parameter snapshot".into(),
                );
            }
            value_stack[slot] = VmVal::Float(*v);
        }

        let plan_budget_remaining = limits.retained_bytes.saturating_sub(initial_bytes);
        let mut unboxed_plan = UnboxedF64Plan::try_build(
            root_chunk,
            &value_stack,
            x_slot_usize as u16,
            y_out_idx,
            valid_out_idx,
            plan_budget_remaining,
        );
        let mut retained_bytes = initial_bytes;
        if let Some(plan) = &unboxed_plan {
            let plan_bytes = std::mem::size_of::<UnboxedF64Plan>()
                .saturating_add(plan.ops.len().saturating_mul(std::mem::size_of::<F64Op>()))
                .saturating_add(plan.regs.len().saturating_mul(std::mem::size_of::<f64>()))
                .saturating_add(
                    plan.local_resets
                        .len()
                        .saturating_mul(std::mem::size_of::<(usize, f64)>()),
                );
            let with_plan = retained_bytes.saturating_add(plan_bytes);
            if with_plan <= limits.retained_bytes {
                retained_bytes = with_plan;
            } else {
                // 特化计划本身超私有预算时降级回通用字节码内核，确保总占用严格不突破上限。
                unboxed_plan = None;
            }
        }

        let mut frames = Vec::with_capacity(4);
        frames.push(NumericFrame::new(
            root_chunk_idx,
            0,
            None,
            root_chunk.effect_slot_count,
        ));

        Ok(Some(Self {
            prepared,
            module,
            root_chunk_idx,
            x_slot: x_slot_usize as u16,
            y_out_idx,
            valid_out_idx,
            limits,
            unboxed_plan,
            value_stack,
            frames,
            sample_active: false,
            sample_index: 0,
            current_x: 0.0,
            step_debt: 0,
            total_steps: 0,
            retained_bytes,
            ordinal: 0,
            last_library_error: None,
        }))
    }

    #[inline]
    pub(crate) fn retained_bytes(&self) -> usize {
        self.retained_bytes
    }

    /// 推进一个受 `slice_steps` 与累计 `limits.steps` 双重约束的批处理切片。
    ///
    /// - 从 `xs[start_index..]` 继续求值，每完成一个样本立即回调 `on_sample`；
    /// - 单切片内可连续计算多个样本（零外部重入、零重分配），或在单样本内部任意基本块边界让出。
    pub(crate) fn eval_slice<F: FnMut(NumericScalarSample)>(
        &mut self,
        xs: &[f64],
        start_index: usize,
        host: &mut dyn Host,
        scope: &InvocationScope,
        slice_steps: u32,
        mut on_sample: F,
    ) -> NumericEvalSliceOutcome {
        // 若当前仍有挂起样本未完成，强校验续跑游标与输入 x 位模式一致，防止调用方错位续跑。
        if self.sample_active {
            if start_index >= xs.len()
                || start_index != self.sample_index
                || xs[start_index].to_bits() != self.current_x.to_bits()
            {
                return NumericEvalSliceOutcome::Faulted {
                    message: "numeric resume cursor or input x mismatches suspended sample".into(),
                    source: None,
                    library_error: None,
                    steps_consumed: 0,
                };
            }
        } else if start_index >= xs.len() {
            return NumericEvalSliceOutcome::Completed { steps_consumed: 0 };
        }
        if slice_steps == 0 {
            return NumericEvalSliceOutcome::Yielded { steps_consumed: 0 };
        }
        if self.total_steps >= self.limits.steps {
            return NumericEvalSliceOutcome::Faulted {
                message: "execution step budget exhausted".into(),
                source: None,
                library_error: None,
                steps_consumed: 0,
            };
        }

        let total_remaining =
            (self.limits.steps - self.total_steps).min(u64::from(u32::MAX)) as u32;
        let mut remaining = slice_steps.min(total_remaining);
        let mut consumed: u32 = 0;

        // 先偿还上个小切片遗留的基本块步数欠账，确保绝不超出本切片步数上限。
        if self.step_debt > 0 {
            let pay = self.step_debt.min(remaining);
            self.step_debt -= pay;
            remaining -= pay;
            consumed += pay;
            self.total_steps = self.total_steps.saturating_add(u64::from(pay));
            if self.step_debt > 0 {
                if self.total_steps >= self.limits.steps {
                    return NumericEvalSliceOutcome::Faulted {
                        message: "execution step budget exhausted".into(),
                        source: self.current_fault_source(),
                        library_error: None,
                        steps_consumed: consumed,
                    };
                }
                return NumericEvalSliceOutcome::Yielded {
                    steps_consumed: consumed,
                };
            }
        }

        // 极速无装箱 `Vec<f64>` 直算快路径：当不在样本内部、无欠账且切片剩余步数足够至少 1 个完整样本时直接批量跑完。
        let mut effective_start = start_index;
        if !self.sample_active
            && self.step_debt == 0
            && let Some(plan) = self.unboxed_plan.as_mut()
            && remaining >= plan.fixed_steps
        {
            match plan.eval_batch(
                xs,
                effective_start,
                &mut remaining,
                &mut consumed,
                &mut self.total_steps,
                &mut on_sample,
            ) {
                Ok((_, true)) => {
                    return NumericEvalSliceOutcome::Completed {
                        steps_consumed: consumed,
                    };
                }
                Ok((next_idx, false)) => {
                    effective_start = next_idx;
                    if remaining == 0 {
                        return NumericEvalSliceOutcome::Yielded {
                            steps_consumed: consumed,
                        };
                    }
                    // 若剩余步数不足 1 个样本，落回下方通用字节码循环按单条 ChargeBlock 精确抢占/扣至耗尽。
                }
                Err((fault_pc, message)) => {
                    let source = fault_pc.and_then(|pc| {
                        let chunk = self.module.chunk(self.root_chunk_idx);
                        chunk
                            .node_at_pc(pc)
                            .and_then(|nid| self.prepared.source_location(chunk.graph_id, nid))
                            .cloned()
                    });
                    return NumericEvalSliceOutcome::Faulted {
                        message,
                        source,
                        library_error: None,
                        steps_consumed: consumed,
                    };
                }
            }
        }

        // 若尚未启动当前样本，先校验输入 x 有限性再原位初始化根帧。
        if !self.sample_active {
            if remaining == 0 {
                return NumericEvalSliceOutcome::Yielded {
                    steps_consumed: consumed,
                };
            }
            let x = xs[effective_start];
            if !x.is_finite() {
                return NumericEvalSliceOutcome::Faulted {
                    message: "numeric sample input x must be finite Number".into(),
                    source: None,
                    library_error: None,
                    steps_consumed: consumed,
                };
            }
            self.init_root_sample(effective_start, x);
        }

        match self.run_loop(
            xs,
            effective_start,
            host,
            scope,
            &mut remaining,
            &mut consumed,
            &mut on_sample,
        ) {
            Ok(true) => NumericEvalSliceOutcome::Completed {
                steps_consumed: consumed,
            },
            Ok(false) => NumericEvalSliceOutcome::Yielded {
                steps_consumed: consumed,
            },
            Err(message) => {
                let source = self.current_fault_source();
                let library_error = self.last_library_error.take();
                NumericEvalSliceOutcome::Faulted {
                    message,
                    source,
                    library_error,
                    steps_consumed: consumed,
                }
            }
        }
    }

    #[inline]
    fn init_root_sample(&mut self, index: usize, x: f64) {
        let root_chunk = self.module.chunk(self.root_chunk_idx);
        let reg_count = root_chunk.reg_count as usize;
        self.frames.truncate(1);
        if self.frames.is_empty() {
            self.frames.push(NumericFrame::new(
                self.root_chunk_idx,
                0,
                None,
                root_chunk.effect_slot_count,
            ));
        } else {
            self.frames[0].chunk_idx = self.root_chunk_idx;
            self.frames[0].base = 0;
            self.frames[0].caller_call_desc = None;
            self.frames[0].reset_in_place();
        }
        self.value_stack.truncate(reg_count);
        // 仅当存在局部变量时重置局部变量默认值（无局部变量的纯数学公式零额外拷贝）。
        if !root_chunk.local_defaults.is_empty() {
            let local_base = root_chunk.local_base as usize;
            for (i, default_val) in root_chunk.local_defaults.iter().enumerate() {
                self.value_stack[local_base + i] = default_val.clone();
            }
        }
        self.value_stack[self.x_slot as usize] = VmVal::Float(x);
        self.sample_index = index;
        self.current_x = x;
        self.sample_active = true;
    }

    fn current_fault_source(&self) -> Option<SourceLocation> {
        let frame = self.frames.last()?;
        let chunk = self.module.chunk(frame.chunk_idx);
        let node_id = chunk.node_at_pc(frame.pc)?;
        self.prepared
            .source_location(chunk.graph_id, node_id)
            .cloned()
    }

    /// 核心热循环：返回 `Ok(true)` 表示全部样本完成，`Ok(false)` 表示当前切片让出。
    #[allow(clippy::too_many_arguments)]
    fn run_loop<F: FnMut(NumericScalarSample)>(
        &mut self,
        xs: &[f64],
        mut cur_index: usize,
        host: &mut dyn Host,
        scope: &InvocationScope,
        remaining: &mut u32,
        consumed: &mut u32,
        on_sample: &mut F,
    ) -> Result<bool, String> {
        let mut frame_idx = self.frames.len() - 1;
        let mut chunk_idx = self.frames[frame_idx].chunk_idx;
        let mut base = self.frames[frame_idx].base;
        let mut pc = self.frames[frame_idx].pc as usize;

        loop {
            let chunk: &CompiledChunk = self.module.chunk(chunk_idx);
            let instr = chunk.code[pc];
            let cur_pc = pc as u32;
            pc += 1;

            match instr.op {
                Opcode::ChargeBlock => {
                    let cost = u32::from(instr.a);
                    if cost > 0 {
                        if *remaining >= cost {
                            *remaining -= cost;
                            *consumed = consumed.saturating_add(cost);
                            self.total_steps = self.total_steps.saturating_add(u64::from(cost));
                        } else {
                            // 优先校验累计步数上限，若超出总限额则立即以 Budget 报错。
                            let needed_total = self.total_steps.saturating_add(u64::from(cost));
                            if needed_total > self.limits.steps {
                                let avail = (self.limits.steps - self.total_steps)
                                    .min(u64::from(*remaining))
                                    as u32;
                                *consumed = consumed.saturating_add(avail);
                                self.total_steps =
                                    self.total_steps.saturating_add(u64::from(avail));
                                self.frames[frame_idx].pc = cur_pc;
                                return Err("execution step budget exhausted".into());
                            }
                            // 切片步数不足以一次支付本块：吃光当前切片余额，差额记入 step_debt，
                            // 停在下一条指令处等待下个切片偿清后继续执行。
                            let paid = *remaining;
                            self.step_debt = cost - paid;
                            *consumed = consumed.saturating_add(paid);
                            self.total_steps = self.total_steps.saturating_add(u64::from(paid));
                            *remaining = 0;
                            self.frames[frame_idx].pc = pc as u32;
                            return Ok(false);
                        }
                    }
                }
                Opcode::Jump => {
                    pc = instr.jump_target() as usize;
                }
                Opcode::JumpIfFalse => {
                    let cond = self.value_stack[base + instr.a as usize]
                        .as_bool()
                        .unwrap_or(false);
                    if !cond {
                        pc = instr.jump_target() as usize;
                    }
                }
                Opcode::JumpIfTrue => {
                    let cond = self.value_stack[base + instr.a as usize]
                        .as_bool()
                        .unwrap_or(false);
                    if cond {
                        pc = instr.jump_target() as usize;
                    }
                }
                Opcode::LoadConst => {
                    let v = chunk.consts[instr.b as usize].clone();
                    self.value_stack[base + instr.a as usize] = v;
                }
                Opcode::LoadNone => {
                    self.value_stack[base + instr.a as usize] = VmVal::None;
                }
                Opcode::LoadBool => {
                    self.value_stack[base + instr.a as usize] = VmVal::Bool(instr.flags != 0);
                }
                Opcode::Move => {
                    let v = self.value_stack[base + instr.b as usize].clone();
                    self.value_stack[base + instr.a as usize] = v;
                }
                Opcode::CastI64ToF64 => {
                    let v = match &self.value_stack[base + instr.b as usize] {
                        VmVal::Int(i) => *i as f64,
                        VmVal::Float(f) => *f,
                        _ => {
                            self.frames[frame_idx].pc = cur_pc;
                            return Err("runtime value conversion is incompatible".into());
                        }
                    };
                    if !v.is_finite() {
                        self.frames[frame_idx].pc = cur_pc;
                        return Err("runtime number is not finite".into());
                    }
                    self.value_stack[base + instr.a as usize] = VmVal::Float(v);
                }
                Opcode::CastF64ToI64 => {
                    let v = cast_vm_val_to_i64(&self.value_stack[base + instr.b as usize])
                        .inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?;
                    self.value_stack[base + instr.a as usize] = VmVal::Int(v);
                }
                Opcode::CastToBool => {
                    let b = match self.value_stack[base + instr.b as usize].as_bool() {
                        Some(b) => b,
                        None => {
                            self.frames[frame_idx].pc = cur_pc;
                            return Err("runtime value conversion is incompatible".into());
                        }
                    };
                    self.value_stack[base + instr.a as usize] = VmVal::Bool(b);
                }
                Opcode::Cast => {
                    let target_ty = &chunk.types[instr.c as usize];
                    let explicit = instr.flags != 0;
                    let converted = if explicit {
                        match self.value_stack[base + instr.b as usize].cast_to(target_ty) {
                            Some(v) => v,
                            None => {
                                self.frames[frame_idx].pc = cur_pc;
                                return Err("conversion is incompatible".into());
                            }
                        }
                    } else {
                        let raw = self.value_stack[base + instr.b as usize].to_value_cloned();
                        match cast_value_in(&raw, target_ty, self.limits.value_bytes) {
                            Ok(v) => v,
                            Err(e) => {
                                self.frames[frame_idx].pc = cur_pc;
                                return Err(e);
                            }
                        }
                    };
                    self.value_stack[base + instr.a as usize] = converted;
                }
                Opcode::SetLocal => {
                    let val = self.value_stack[base + instr.b as usize].clone();
                    if let VmVal::Float(f) = val
                        && !f.is_finite()
                    {
                        self.frames[frame_idx].pc = cur_pc;
                        return Err("runtime number is not finite".into());
                    }
                    self.value_stack[base + instr.a as usize] = val;
                }

                // ---- 特化整型算术与比较 ----
                Opcode::AddI64 => {
                    let (VmVal::Int(l), VmVal::Int(r)) = (
                        &self.value_stack[base + instr.b as usize],
                        &self.value_stack[base + instr.c as usize],
                    ) else {
                        self.frames[frame_idx].pc = cur_pc;
                        return Err("expected integer operands".into());
                    };
                    let Some(sum) = l.checked_add(*r) else {
                        self.frames[frame_idx].pc = cur_pc;
                        return Err("integer addition overflow".into());
                    };
                    self.value_stack[base + instr.a as usize] = VmVal::Int(sum);
                }
                Opcode::SubI64 => {
                    let (VmVal::Int(l), VmVal::Int(r)) = (
                        &self.value_stack[base + instr.b as usize],
                        &self.value_stack[base + instr.c as usize],
                    ) else {
                        self.frames[frame_idx].pc = cur_pc;
                        return Err("expected integer operands".into());
                    };
                    let Some(diff) = l.checked_sub(*r) else {
                        self.frames[frame_idx].pc = cur_pc;
                        return Err("integer subtraction overflow".into());
                    };
                    self.value_stack[base + instr.a as usize] = VmVal::Int(diff);
                }
                Opcode::MulI64 => {
                    let (VmVal::Int(l), VmVal::Int(r)) = (
                        &self.value_stack[base + instr.b as usize],
                        &self.value_stack[base + instr.c as usize],
                    ) else {
                        self.frames[frame_idx].pc = cur_pc;
                        return Err("expected integer operands".into());
                    };
                    let Some(prod) = l.checked_mul(*r) else {
                        self.frames[frame_idx].pc = cur_pc;
                        return Err("integer multiplication overflow".into());
                    };
                    self.value_stack[base + instr.a as usize] = VmVal::Int(prod);
                }
                Opcode::AddI64Imm => {
                    let VmVal::Int(l) = self.value_stack[base + instr.b as usize] else {
                        self.frames[frame_idx].pc = cur_pc;
                        return Err("expected integer operand".into());
                    };
                    let imm = instr.c as i16 as i64;
                    let Some(sum) = l.checked_add(imm) else {
                        self.frames[frame_idx].pc = cur_pc;
                        return Err("integer addition overflow".into());
                    };
                    self.value_stack[base + instr.a as usize] = VmVal::Int(sum);
                }
                Opcode::CmpI64 => {
                    let (VmVal::Int(l), VmVal::Int(r)) = (
                        &self.value_stack[base + instr.b as usize],
                        &self.value_stack[base + instr.c as usize],
                    ) else {
                        self.frames[frame_idx].pc = cur_pc;
                        return Err("expected integer operands".into());
                    };
                    let res = match decode_compare_mode(instr.flags).ok_or_else(|| {
                        self.frames[frame_idx].pc = cur_pc;
                        "invalid compare mode".to_owned()
                    })? {
                        CompareMode::Equal => l == r,
                        CompareMode::NotEqual => l != r,
                        CompareMode::Less => l < r,
                        CompareMode::LessEqual => l <= r,
                        CompareMode::Greater => l > r,
                        CompareMode::GreaterEqual => l >= r,
                    };
                    self.value_stack[base + instr.a as usize] = VmVal::Bool(res);
                }

                // ---- 特化浮点算术、比较与 MathExpression 内建函数 ----
                Opcode::AddF64 => {
                    let l = read_f64(&self.value_stack[base + instr.b as usize])
                        .inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?;
                    let r = read_f64(&self.value_stack[base + instr.c as usize])
                        .inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?;
                    let v = l + r;
                    if instr.flags != 0 && !v.is_finite() {
                        self.frames[frame_idx].pc = cur_pc;
                        return Err("数学表达式产生非有限数值（NaN 或无穷大）".into());
                    }
                    self.value_stack[base + instr.a as usize] = VmVal::Float(v);
                }
                Opcode::SubF64 => {
                    let l = read_f64(&self.value_stack[base + instr.b as usize])
                        .inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?;
                    let r = read_f64(&self.value_stack[base + instr.c as usize])
                        .inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?;
                    let v = l - r;
                    if !v.is_finite() {
                        self.frames[frame_idx].pc = cur_pc;
                        return Err("nonfinite subtraction".into());
                    }
                    self.value_stack[base + instr.a as usize] = VmVal::Float(v);
                }
                Opcode::MulF64 => {
                    let l = read_f64(&self.value_stack[base + instr.b as usize])
                        .inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?;
                    let r = read_f64(&self.value_stack[base + instr.c as usize])
                        .inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?;
                    let v = l * r;
                    if instr.flags != 0 && !v.is_finite() {
                        self.frames[frame_idx].pc = cur_pc;
                        return Err("数学表达式产生非有限数值（NaN 或无穷大）".into());
                    }
                    self.value_stack[base + instr.a as usize] = VmVal::Float(v);
                }
                Opcode::DivF64 => {
                    let l = read_f64(&self.value_stack[base + instr.b as usize])
                        .inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?;
                    let r = read_f64(&self.value_stack[base + instr.c as usize])
                        .inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?;
                    if r == 0.0 {
                        self.frames[frame_idx].pc = cur_pc;
                        return Err("division by zero".into());
                    }
                    let v = l / r;
                    if !v.is_finite() {
                        self.frames[frame_idx].pc = cur_pc;
                        return Err("nonfinite division".into());
                    }
                    self.value_stack[base + instr.a as usize] = VmVal::Float(v);
                }
                Opcode::RemF64 => {
                    let l = read_f64(&self.value_stack[base + instr.b as usize])
                        .inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?;
                    let r = read_f64(&self.value_stack[base + instr.c as usize])
                        .inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?;
                    if r == 0.0 {
                        self.frames[frame_idx].pc = cur_pc;
                        return Err("数学表达式取模除数为 0".into());
                    }
                    let v =
                        checked_f64(l % r).inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?;
                    self.value_stack[base + instr.a as usize] = VmVal::Float(v);
                }
                Opcode::PowF64 => {
                    let l = read_f64(&self.value_stack[base + instr.b as usize])
                        .inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?;
                    let r = read_f64(&self.value_stack[base + instr.c as usize])
                        .inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?;
                    let v = checked_f64(l.powf(r))
                        .inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?;
                    self.value_stack[base + instr.a as usize] = VmVal::Float(v);
                }
                Opcode::NegF64 => {
                    let x = read_f64(&self.value_stack[base + instr.b as usize])
                        .inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?;
                    let v = checked_f64(-x).inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?;
                    self.value_stack[base + instr.a as usize] = VmVal::Float(v);
                }
                Opcode::CmpF64 => {
                    let l = read_f64(&self.value_stack[base + instr.b as usize])
                        .inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?;
                    let r = read_f64(&self.value_stack[base + instr.c as usize])
                        .inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?;
                    let mode = decode_compare_mode(instr.flags).ok_or_else(|| {
                        self.frames[frame_idx].pc = cur_pc;
                        "invalid compare mode".to_owned()
                    })?;
                    let res = match mode {
                        CompareMode::Equal => l == r,
                        CompareMode::NotEqual => l != r,
                        _ => {
                            if !l.is_finite() || !r.is_finite() {
                                self.frames[frame_idx].pc = cur_pc;
                                return Err(
                                    "Compare order expects finite compatible numbers".into()
                                );
                            }
                            match mode {
                                CompareMode::Less => l < r,
                                CompareMode::LessEqual => l <= r,
                                CompareMode::Greater => l > r,
                                CompareMode::GreaterEqual => l >= r,
                                _ => unreachable!(),
                            }
                        }
                    };
                    self.value_stack[base + instr.a as usize] = VmVal::Bool(res);
                }
                Opcode::MathUnaryF64 => {
                    let x = read_f64(&self.value_stack[base + instr.b as usize])
                        .inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?;
                    let Some(op) = MathUnaryOp::from_u8(instr.flags) else {
                        self.frames[frame_idx].pc = cur_pc;
                        return Err("invalid math unary opcode".into());
                    };
                    let v = eval_math_unary(op, x)
                        .inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?;
                    self.value_stack[base + instr.a as usize] = VmVal::Float(v);
                }
                Opcode::MathBinaryF64 => {
                    let l = read_f64(&self.value_stack[base + instr.b as usize])
                        .inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?;
                    let r = read_f64(&self.value_stack[base + instr.c as usize])
                        .inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?;
                    let Some(op) = MathBinaryOp::from_u8(instr.flags) else {
                        self.frames[frame_idx].pc = cur_pc;
                        return Err("invalid math binary opcode".into());
                    };
                    let v = eval_math_binary(op, l, r)
                        .inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?;
                    self.value_stack[base + instr.a as usize] = VmVal::Float(v);
                }
                Opcode::ClampF64 => {
                    let [v_reg, min_reg, max_reg] = chunk.ternary_descs[instr.b as usize];
                    let val = self.value_stack[base + v_reg as usize]
                        .as_f64()
                        .filter(|x| x.is_finite())
                        .ok_or_else(|| {
                            self.frames[frame_idx].pc = cur_pc;
                            "Clamp expects finite value".to_owned()
                        })?;
                    let lo = self.value_stack[base + min_reg as usize]
                        .as_f64()
                        .filter(|x| x.is_finite())
                        .unwrap_or(0.0);
                    let hi = self.value_stack[base + max_reg as usize]
                        .as_f64()
                        .filter(|x| x.is_finite())
                        .unwrap_or(1.0);
                    let (a, b) = if lo <= hi { (lo, hi) } else { (hi, lo) };
                    self.value_stack[base + instr.a as usize] = VmVal::Float(val.clamp(a, b));
                }
                Opcode::LerpF64 => {
                    let [x_reg, y_reg, a_reg] = chunk.ternary_descs[instr.b as usize];
                    let x = read_f64(&self.value_stack[base + x_reg as usize])
                        .inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?;
                    let y = read_f64(&self.value_stack[base + y_reg as usize])
                        .inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?;
                    let alpha = read_f64(&self.value_stack[base + a_reg as usize])
                        .inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?;
                    let v = checked_f64(x + (y - x) * alpha)
                        .inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?;
                    self.value_stack[base + instr.a as usize] = VmVal::Float(v);
                }
                Opcode::NearlyEqF64 => {
                    let [l_reg, r_reg, t_reg] = chunk.ternary_descs[instr.b as usize];
                    let l = read_f64(&self.value_stack[base + l_reg as usize])
                        .inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?;
                    let r = read_f64(&self.value_stack[base + r_reg as usize])
                        .inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?;
                    let tol = self.value_stack[base + t_reg as usize]
                        .as_f64()
                        .filter(|v| v.is_finite())
                        .unwrap_or(1e-4)
                        .max(0.0);
                    self.value_stack[base + instr.a as usize] =
                        VmVal::Bool(l.is_finite() && r.is_finite() && (l - r).abs() <= tol);
                }
                Opcode::EnsureFiniteF64 => {
                    let x = read_f64(&self.value_stack[base + instr.b as usize])
                        .inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?;
                    if !x.is_finite() {
                        self.frames[frame_idx].pc = cur_pc;
                        return Err("数学表达式输入包含非有限数值（NaN 或无穷大）".into());
                    }
                    self.value_stack[base + instr.a as usize] = VmVal::Float(x);
                }
                Opcode::NotBool => {
                    let b = self.value_stack[base + instr.b as usize]
                        .as_bool()
                        .unwrap_or(false);
                    self.value_stack[base + instr.a as usize] = VmVal::Bool(!b);
                }
                Opcode::XorBool => {
                    let l = self.value_stack[base + instr.b as usize]
                        .as_bool()
                        .unwrap_or(false);
                    let r = self.value_stack[base + instr.c as usize]
                        .as_bool()
                        .unwrap_or(false);
                    self.value_stack[base + instr.a as usize] = VmVal::Bool(l ^ r);
                }
                Opcode::EvalMathExpr => {
                    let desc = &chunk.math_exprs[instr.b as usize];
                    let mut inputs = Vec::with_capacity(desc.arg_regs.len());
                    for (meta, &reg) in desc.expr.inputs().iter().zip(desc.arg_regs.iter()) {
                        let raw = &self.value_stack[base + reg as usize];
                        let mv = match meta.data_type {
                            blueprint_definition::MathExprType::Number => raw
                                .as_f64()
                                .filter(|v| v.is_finite())
                                .map(blueprint_definition::MathValue::Number)
                                .ok_or_else(|| {
                                    self.frames[frame_idx].pc = cur_pc;
                                    format!("Math Expression 引脚 {} 需要有限数值", meta.name)
                                })?,
                            blueprint_definition::MathExprType::Boolean => raw
                                .as_bool()
                                .map(blueprint_definition::MathValue::Boolean)
                                .ok_or_else(|| {
                                    self.frames[frame_idx].pc = cur_pc;
                                    format!("Math Expression 引脚 {} 需要布尔值", meta.name)
                                })?,
                            blueprint_definition::MathExprType::Vector => {
                                self.frames[frame_idx].pc = cur_pc;
                                return Err(
                                    "numeric function math expression must use scalar operands"
                                        .into(),
                                );
                            }
                        };
                        inputs.push(mv);
                    }
                    let result = desc
                        .expr
                        .eval_with_values(&inputs, || {
                            if *remaining == 0 {
                                return Err("execution step budget exhausted".into());
                            }
                            *remaining -= 1;
                            *consumed = consumed.saturating_add(1);
                            self.total_steps = self.total_steps.saturating_add(1);
                            Ok(())
                        })
                        .inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?;
                    self.value_stack[base + instr.a as usize] = match result {
                        blueprint_definition::MathValue::Number(f) => {
                            if !f.is_finite() {
                                self.frames[frame_idx].pc = cur_pc;
                                return Err("runtime number is not finite".into());
                            }
                            VmVal::Float(f)
                        }
                        blueprint_definition::MathValue::Boolean(b) => VmVal::Bool(b),
                        _ => {
                            self.frames[frame_idx].pc = cur_pc;
                            return Err(
                                "numeric function math expression must return scalar".into()
                            );
                        }
                    };
                }

                // ---- 泛化算术与比较兜底 ----
                Opcode::AddAny => {
                    let lhs = &self.value_stack[base + instr.b as usize];
                    let rhs = &self.value_stack[base + instr.c as usize];
                    let out = if let (Some(a), Some(b)) = (lhs.as_i64(), rhs.as_i64()) {
                        let Some(sum) = a.checked_add(b) else {
                            self.frames[frame_idx].pc = cur_pc;
                            return Err("integer addition overflow".into());
                        };
                        VmVal::Int(sum)
                    } else if let (Some(a), Some(b)) = (lhs.as_f64(), rhs.as_f64()) {
                        // 与 FastVm AddAny 及旧引擎普通 Add 语义对齐。
                        VmVal::Float(a + b)
                    } else {
                        self.frames[frame_idx].pc = cur_pc;
                        return Err("Add expects numeric inputs".into());
                    };
                    self.value_stack[base + instr.a as usize] = out;
                }
                Opcode::SubAny => {
                    let lhs = &self.value_stack[base + instr.b as usize];
                    let rhs = &self.value_stack[base + instr.c as usize];
                    let out = if let (Some(a), Some(b)) = (lhs.as_i64(), rhs.as_i64()) {
                        let Some(diff) = a.checked_sub(b) else {
                            self.frames[frame_idx].pc = cur_pc;
                            return Err("integer subtraction overflow".into());
                        };
                        VmVal::Int(diff)
                    } else {
                        let Some(a) = lhs.as_f64() else {
                            self.frames[frame_idx].pc = cur_pc;
                            return Err("Subtract expects numeric lhs".into());
                        };
                        let Some(b) = rhs.as_f64() else {
                            self.frames[frame_idx].pc = cur_pc;
                            return Err("Subtract expects numeric rhs".into());
                        };
                        let v = a - b;
                        if !v.is_finite() {
                            self.frames[frame_idx].pc = cur_pc;
                            return Err("nonfinite subtraction".into());
                        }
                        VmVal::Float(v)
                    };
                    self.value_stack[base + instr.a as usize] = out;
                }
                Opcode::MulAny => {
                    let lhs = &self.value_stack[base + instr.b as usize];
                    let rhs = &self.value_stack[base + instr.c as usize];
                    let out = if let (Some(a), Some(b)) = (lhs.as_i64(), rhs.as_i64()) {
                        let Some(prod) = a.checked_mul(b) else {
                            self.frames[frame_idx].pc = cur_pc;
                            return Err("integer multiplication overflow".into());
                        };
                        VmVal::Int(prod)
                    } else if let (Some(a), Some(b)) = (lhs.as_f64(), rhs.as_f64()) {
                        // 与 FastVm MulAny 及旧引擎普通 Multiply 语义对齐。
                        VmVal::Float(a * b)
                    } else {
                        self.frames[frame_idx].pc = cur_pc;
                        return Err("Mul expects numeric inputs".into());
                    };
                    self.value_stack[base + instr.a as usize] = out;
                }
                Opcode::DivAny => {
                    let lhs = &self.value_stack[base + instr.b as usize];
                    let rhs = &self.value_stack[base + instr.c as usize];
                    let Some(denom) = rhs.as_f64() else {
                        self.frames[frame_idx].pc = cur_pc;
                        return Err("Divide expects numeric rhs".into());
                    };
                    if denom == 0.0 {
                        self.frames[frame_idx].pc = cur_pc;
                        return Err("division by zero".into());
                    }
                    let Some(num) = lhs.as_f64() else {
                        self.frames[frame_idx].pc = cur_pc;
                        return Err("Divide expects numeric lhs".into());
                    };
                    let v = num / denom;
                    if !v.is_finite() {
                        self.frames[frame_idx].pc = cur_pc;
                        return Err("nonfinite division".into());
                    }
                    self.value_stack[base + instr.a as usize] = VmVal::Float(v);
                }
                Opcode::CmpAny => {
                    let lhs = &self.value_stack[base + instr.b as usize];
                    let rhs = &self.value_stack[base + instr.c as usize];
                    let order = match (lhs, rhs) {
                        (VmVal::Int(a), VmVal::Int(b)) => Some(a.cmp(b)),
                        _ => match (lhs.as_f64(), rhs.as_f64()) {
                            (Some(a), Some(b)) if a.is_finite() && b.is_finite() => {
                                a.partial_cmp(&b)
                            }
                            _ => None,
                        },
                    };
                    let eq = order.map_or_else(|| lhs == rhs, |o| o == std::cmp::Ordering::Equal);
                    let res = match decode_compare_mode(instr.flags).ok_or_else(|| {
                        self.frames[frame_idx].pc = cur_pc;
                        "invalid compare mode".to_owned()
                    })? {
                        CompareMode::Equal => eq,
                        CompareMode::NotEqual => !eq,
                        CompareMode::Less => {
                            order
                                .ok_or("Compare order expects finite compatible numbers")
                                .inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?
                                == std::cmp::Ordering::Less
                        }
                        CompareMode::LessEqual => {
                            order
                                .ok_or("Compare order expects finite compatible numbers")
                                .inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?
                                != std::cmp::Ordering::Greater
                        }
                        CompareMode::Greater => {
                            order
                                .ok_or("Compare order expects finite compatible numbers")
                                .inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?
                                == std::cmp::Ordering::Greater
                        }
                        CompareMode::GreaterEqual => {
                            order
                                .ok_or("Compare order expects finite compatible numbers")
                                .inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?
                                != std::cmp::Ordering::Less
                        }
                    };
                    self.value_stack[base + instr.a as usize] = VmVal::Bool(res);
                }
                Opcode::EqualAny => {
                    let eq = self.value_stack[base + instr.b as usize]
                        == self.value_stack[base + instr.c as usize];
                    self.value_stack[base + instr.a as usize] = VmVal::Bool(eq);
                }
                Opcode::LessAny => {
                    let lhs = &self.value_stack[base + instr.b as usize];
                    let rhs = &self.value_stack[base + instr.c as usize];
                    let res = if let (Some(a), Some(b)) = (lhs.as_i64(), rhs.as_i64()) {
                        a < b
                    } else {
                        let Some(a) = lhs.as_f64() else {
                            self.frames[frame_idx].pc = cur_pc;
                            return Err("Less expects numeric lhs".into());
                        };
                        let Some(b) = rhs.as_f64() else {
                            self.frames[frame_idx].pc = cur_pc;
                            return Err("Less expects numeric rhs".into());
                        };
                        a < b
                    };
                    self.value_stack[base + instr.a as usize] = VmVal::Bool(res);
                }

                // ---- 同步子函数调用与返回 ----
                Opcode::CallFn => {
                    if self.frames.len() >= self.limits.depth {
                        self.frames[frame_idx].pc = cur_pc;
                        return Err("execution call depth exhausted".into());
                    }
                    let desc_idx = instr.a;
                    let desc = &chunk.fn_calls[desc_idx as usize];
                    let callee_idx = desc.callee_chunk;
                    let callee = self.module.chunk(callee_idx);

                    // 阶段 1（Prepare）：先完成全部实参校验转换及容量预算预检，失败时不污染栈或 retained_bytes。
                    let mut staged_args = Vec::with_capacity(desc.arg_regs.len());
                    for (i, &arg_reg) in desc.arg_regs.iter().enumerate() {
                        let arg_val = self.value_stack[base + arg_reg as usize].clone();
                        let expected_ty = &desc.arg_types[i];
                        let converted = match (&arg_val, expected_ty) {
                            (VmVal::Float(f), ValueType::Float) if f.is_finite() => arg_val,
                            (VmVal::Int(_), ValueType::Int) | (VmVal::Bool(_), ValueType::Bool) => {
                                arg_val
                            }
                            (VmVal::Int(i_val), ValueType::Float) => VmVal::Float(*i_val as f64),
                            _ => {
                                let raw = arg_val.to_value();
                                cast_value_in(&raw, expected_ty, self.limits.value_bytes)
                                    .inspect_err(|_| self.frames[frame_idx].pc = cur_pc)?
                            }
                        };
                        staged_args.push(converted);
                    }

                    let new_base = self.value_stack.len();
                    let new_end = new_base + callee.reg_count as usize;
                    let mut extra_bytes = 0usize;
                    if self.value_stack.capacity() < new_end {
                        extra_bytes = extra_bytes.saturating_add(
                            (new_end - self.value_stack.capacity())
                                .saturating_mul(std::mem::size_of::<VmVal>()),
                        );
                    }
                    if self.frames.capacity() <= self.frames.len() {
                        extra_bytes = extra_bytes.saturating_add(std::mem::size_of::<NumericFrame>());
                    }
                    let next_retained = self.retained_bytes.saturating_add(extra_bytes);
                    if next_retained > self.limits.retained_bytes {
                        self.frames[frame_idx].pc = cur_pc;
                        return Err("invocation memory budget exhausted".into());
                    }

                    // 阶段 2（Commit）：提交预算、扩容并压入新调用帧。
                    self.retained_bytes = next_retained;
                    self.frames[frame_idx].pc = pc as u32;
                    self.value_stack.resize(new_end, VmVal::None);
                    for (i, converted) in staged_args.into_iter().enumerate() {
                        self.value_stack[new_base + i] = converted;
                    }
                    let local_base = new_base + callee.local_base as usize;
                    for (i, default_val) in callee.local_defaults.iter().enumerate() {
                        self.value_stack[local_base + i] = default_val.clone();
                    }

                    self.frames.push(NumericFrame::new(
                        callee_idx,
                        new_base,
                        Some(desc_idx),
                        callee.effect_slot_count,
                    ));
                    frame_idx = self.frames.len() - 1;
                    chunk_idx = callee_idx;
                    base = new_base;
                    pc = 0;
                }
                Opcode::Return => {
                    let ret_base = base + instr.a as usize;
                    let ret_count = instr.b as usize;
                    if frame_idx > 0 {
                        let popped = self.frames.pop().ok_or("missing numeric call frame on return")?;
                        let caller = &self.frames[frame_idx - 1];
                        if let Some(desc_idx) = popped.caller_call_desc {
                            let caller_chunk = self.module.chunk(caller.chunk_idx);
                            let call_desc = &caller_chunk.fn_calls[desc_idx as usize];
                            let caller_base = caller.base;
                            for (i, &dst_reg) in call_desc.dst_regs.iter().enumerate() {
                                let val = if i < ret_count {
                                    self.value_stack[ret_base + i].clone()
                                } else {
                                    VmVal::None
                                };
                                self.value_stack[caller_base + dst_reg as usize] = val;
                            }
                        }
                        self.value_stack.truncate(popped.base);
                        frame_idx = self.frames.len() - 1;
                        chunk_idx = caller.chunk_idx;
                        base = caller.base;
                        pc = caller.pc as usize;
                    } else {
                        // 根帧完成一个样本！直接零装箱读取 y 和 valid。
                        let y = if self.y_out_idx < ret_count {
                            match self.value_stack[ret_base + self.y_out_idx] {
                                VmVal::Float(v) if v.is_finite() => v,
                                _ => {
                                    self.frames[frame_idx].pc = cur_pc;
                                    return Err("numeric result y must be finite Number".into());
                                }
                            }
                        } else {
                            self.frames[frame_idx].pc = cur_pc;
                            return Err("numeric result y must be finite Number".into());
                        };
                        let valid = match self.valid_out_idx {
                            None => true,
                            Some(idx) if idx < ret_count => {
                                match self.value_stack[ret_base + idx] {
                                    VmVal::Bool(b) => b,
                                    _ => {
                                        self.frames[frame_idx].pc = cur_pc;
                                        return Err("numeric result valid must be Boolean".into());
                                    }
                                }
                            }
                            Some(_) => {
                                self.frames[frame_idx].pc = cur_pc;
                                return Err("numeric result valid must be Boolean".into());
                            }
                        };
                        on_sample(NumericScalarSample {
                            x: self.current_x,
                            y,
                            valid,
                        });
                        cur_index += 1;
                        if cur_index >= xs.len() {
                            self.sample_active = false;
                            return Ok(true);
                        }
                        if *remaining == 0 {
                            self.sample_active = false;
                            return Ok(false);
                        }
                        // 热路径：原位重置根帧并立刻进入下一个样本（零重分配、零重入），先校验 x 有限性。
                        let next_x = xs[cur_index];
                        if !next_x.is_finite() {
                            self.sample_active = false;
                            return Err("numeric sample input x must be finite Number".into());
                        }
                        self.frames[0].reset_in_place();
                        if !chunk.local_defaults.is_empty() {
                            let local_base = chunk.local_base as usize;
                            for (i, default_val) in chunk.local_defaults.iter().enumerate() {
                                self.value_stack[local_base + i] = default_val.clone();
                            }
                        }
                        self.value_stack[self.x_slot as usize] = VmVal::Float(next_x);
                        self.sample_index = cur_index;
                        self.current_x = next_x;
                        pc = 0;
                    }
                }
                Opcode::MarkEffectReady => {
                    self.frames[frame_idx].mark_effect_ready(instr.a);
                }
                Opcode::CheckEffectReady => {
                    if !self.frames[frame_idx].is_effect_ready(instr.a) {
                        self.frames[frame_idx].pc = cur_pc;
                        return Err("cannot read output of an unexecuted effect node".into());
                    }
                }
                Opcode::LibraryCall => {
                    self.frames[frame_idx].pc = cur_pc;
                    self.exec_builtin_library(host, scope, frame_idx, chunk_idx, base, instr.a)?;
                }
                Opcode::Trap => {
                    self.frames[frame_idx].pc = cur_pc;
                    return Err(chunk.traps[instr.a as usize].clone());
                }
                Opcode::EndBranch => {
                    self.frames[frame_idx].pc = cur_pc;
                    return Err("execution frame ended without declared return output".into());
                }
                other => {
                    self.frames[frame_idx].pc = cur_pc;
                    return Err(format!(
                        "unsupported opcode {other:?} in deterministic numeric kernel"
                    ));
                }
            }
        }
    }

    /// 执行 `CheckedNumericFunction` 允许的无状态内建标量 `LibraryFunction`。
    fn exec_builtin_library(
        &mut self,
        host: &mut dyn Host,
        scope: &InvocationScope,
        frame_idx: usize,
        chunk_idx: u16,
        base: usize,
        desc_idx: u16,
    ) -> Result<(), String> {
        self.last_library_error = None;
        let module = self.module.clone();
        let chunk = module.chunk(chunk_idx);
        let desc = &chunk.lib_calls[desc_idx as usize];
        let binding = &desc.call;
        let program_types = &self.prepared.program().types;

        let mut args = BTreeMap::new();
        for (_, port_id, reg, _) in desc.args.iter() {
            let id = port_id.ok_or("library input requires stable PortId")?;
            let val = self.value_stack[base + *reg as usize].to_value_cloned();
            args.insert(id, val);
        }
        let args = binding
            .validate_inputs_in(program_types, args, self.limits.value_bytes)
            .map_err(|e| {
                self.last_library_error = Some(e.clone());
                e.to_string()
            })?;

        self.ordinal = self.ordinal.saturating_add(1);
        let call = EffectCallId {
            invocation: scope.invocation,
            frame: SystemIdGenerator.generate(),
            node: desc.node_id.clone(),
            ordinal: self.ordinal,
        };
        let outputs = host
            .library_function(scope, &call, binding, args)
            .map_err(|e| {
                self.last_library_error = Some(e.clone());
                e.to_string()
            })?;
        let outputs = binding
            .validate_outputs_in(program_types, outputs, self.limits.value_bytes)
            .map_err(|e| {
                self.last_library_error = Some(e.clone());
                e.to_string()
            })?;

        for (pin_name, reg, _) in desc.outputs.iter() {
            let pid = binding
                .outputs()
                .keys()
                .find(|id| id.to_string() == *pin_name)
                .ok_or("library output port missing")?;
            let val = outputs.get(pid).cloned().unwrap_or(Value::None);
            if let Value::Float(f) = val
                && !f.is_finite()
            {
                let err = LibraryCallError::new(
                    LibraryCallErrorKind::Output,
                    "cell.library.output_non_finite",
                    "library output number is not finite",
                );
                self.last_library_error = Some(err.clone());
                return Err(err.to_string());
            }
            self.value_stack[base + *reg as usize] = VmVal::from_value(val);
        }
        if desc.effect_slot != u16::MAX {
            self.frames[frame_idx].mark_effect_ready(desc.effect_slot);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vm::chunk::{CompiledChunk, DebugTable};
    use crate::vm::opcode::Instr;
    use blueprint_definition::{ExportId, GraphId, PortId};

    fn make_chunk(
        code: Vec<Instr>,
        reg_count: u16,
        local_base: u16,
        local_count: usize,
        consts: Vec<VmVal>,
    ) -> CompiledChunk {
        let x_port = PortId::from_bytes([1; 16]).unwrap();
        let y_port = PortId::from_bytes([2; 16]).unwrap();
        let graph_id = GraphId::from_bytes([3; 16]).unwrap();
        CompiledChunk {
            graph_id,
            entry_key: EntryKey::Function(ExportId::from_bytes([4; 16]).unwrap()),
            code: code.into_boxed_slice(),
            consts: consts.into_boxed_slice(),
            types: Box::new([]),
            ternary_descs: Box::new([]),
            switch_ints: Box::new([]),
            switch_strs: Box::new([]),
            seq_conts: Box::new([]),
            for_conts: Box::new([]),
            fn_calls: Box::new([]),
            vars: Box::new([]),
            format_texts: Box::new([]),
            math_exprs: Box::new([]),
            stateful_flows: Box::new([]),
            delays: Box::new([]),
            timelines: Box::new([]),
            bindings: Box::new([]),
            host_ops: Box::new([]),
            events: Box::new([]),
            messages: Box::new([]),
            collections: Box::new([]),
            for_eaches: Box::new([]),
            public_props: Box::new([]),
            public_subs: Box::new([]),
            public_calls: Box::new([]),
            lib_calls: Box::new([]),
            traps: Box::new([]),
            inputs: vec![(x_port, ValueType::Float)].into_boxed_slice(),
            outputs: vec![(y_port, ValueType::Float)].into_boxed_slice(),
            local_base,
            local_defaults: vec![VmVal::Float(0.0); local_count].into_boxed_slice(),
            reg_count,
            effect_slot_count: 0,
            pure_context: true,
            is_function: true,
            frame_retained_bytes: 0,
            demand_regions: Box::new([]),
            pc_to_node: Box::new([]),
            debug: DebugTable::default(),
        }
    }

    #[test]
    fn unboxed_plan_does_not_alias_mutable_local() {
        // r0 = x, r1 = const 1.0, r2 = temp (single write), r3 = temp (single write),
        // r4 = result (single write), r5 = local L0 (written twice)
        let code = vec![
            Instr::charge_block(5),
            Instr::ab(Opcode::LoadConst, 1, 0),
            Instr::ab(Opcode::SetLocal, 5, 0),      // L0 = x
            Instr::ab(Opcode::Move, 2, 5),          // t2 = L0 (MUST snapshot, not alias r5)
            Instr::abc(Opcode::AddF64, 3, 0, 1),    // t3 = x + 1
            Instr::ab(Opcode::SetLocal, 5, 3),      // L0 = x + 1
            Instr::abc(Opcode::AddF64, 4, 2, 5),    // out = t2 + L0 == 2*x + 1
            Instr::ab(Opcode::Return, 4, 1),
        ];
        let chunk = make_chunk(code, 6, 5, 1, vec![VmVal::Float(1.0)]);
        let init_stack = vec![VmVal::None; 6];
        let mut plan = UnboxedF64Plan::try_build(&chunk, &init_stack, 0, 0, None, usize::MAX)
            .expect("plan should build");
        let mut rem = 100u32;
        let mut cons = 0u32;
        let mut tot = 0u64;
        let mut out = Vec::new();
        plan.eval_batch(&[3.0, 10.0], 0, &mut rem, &mut cons, &mut tot, &mut |s| out.push(s.y))
            .expect("eval_batch should succeed");
        assert_eq!(out, vec![7.0, 21.0]);
    }

    #[test]
    fn unboxed_plan_preserves_ensure_finite_for_computed_value() {
        // r0 = x, r1 = x + x (flags=0 allows Inf), r2 = EnsureFiniteF64(r1)
        let code = vec![
            Instr::charge_block(3),
            Instr::abc(Opcode::AddF64, 1, 0, 0),
            Instr::ab(Opcode::EnsureFiniteF64, 2, 1),
            Instr::ab(Opcode::Return, 2, 1),
        ];
        let chunk = make_chunk(code, 3, 3, 0, vec![]);
        let init_stack = vec![VmVal::None; 3];
        let mut plan = UnboxedF64Plan::try_build(&chunk, &init_stack, 0, 0, None, usize::MAX)
            .expect("plan should build");
        let mut rem = 100u32;
        let mut cons = 0u32;
        let mut tot = 0u64;
        let err = plan
            .eval_batch(&[1e308], 0, &mut rem, &mut cons, &mut tot, &mut |_| {})
            .expect_err("Inf must be rejected by EnsureFiniteF64");
        assert!(err.1.contains("非有限"), "unexpected error: {}", err.1);
    }

    #[test]
    fn cast_vm_val_to_i64_aligns_bool_and_rejects_nonfinite() {
        assert_eq!(cast_vm_val_to_i64(&VmVal::Bool(true)).unwrap(), 1);
        assert_eq!(cast_vm_val_to_i64(&VmVal::Bool(false)).unwrap(), 0);
        assert_eq!(cast_vm_val_to_i64(&VmVal::Float(3.9)).unwrap(), 3);
        assert!(cast_vm_val_to_i64(&VmVal::Float(f64::NAN)).is_err());
        assert!(cast_vm_val_to_i64(&VmVal::Float(f64::INFINITY)).is_err());
    }

    #[test]
    fn unboxed_plan_rejects_nan_input_before_charging_steps_and_respects_budget_cap() {
        let code = vec![
            Instr::charge_block(10),
            Instr::abc(Opcode::AddF64, 1, 0, 0),
            Instr::ab(Opcode::Return, 1, 1),
        ];
        let chunk = make_chunk(code, 2, 2, 0, vec![]);
        let init_stack = vec![VmVal::None; 2];

        // 预算不足时构造前即返回 None，不强行分配
        assert!(UnboxedF64Plan::try_build(&chunk, &init_stack, 0, 0, None, 16).is_none());

        let mut plan = UnboxedF64Plan::try_build(&chunk, &init_stack, 0, 0, None, usize::MAX)
            .expect("plan should build");
        let mut rem = 100u32;
        let mut cons = 0u32;
        let mut tot = 0u64;
        let err = plan
            .eval_batch(&[f64::NAN], 0, &mut rem, &mut cons, &mut tot, &mut |_| {})
            .expect_err("NaN input must fail");
        assert!(err.0.is_none(), "输入非法不应归因到 PC 0 节点");
        assert_eq!(cons, 0, "输入非法在扣步前拦截，不得预扣样本步数");
        assert_eq!(tot, 0);
        assert_eq!(rem, 100);
    }

    #[test]
    fn unboxed_plan_declines_none_local_default() {
        let code = vec![Instr::charge_block(1), Instr::ab(Opcode::Return, 0, 1)];
        let mut chunk = make_chunk(code, 2, 1, 1, vec![]);
        chunk.local_defaults = Box::new([VmVal::None]);
        let init_stack = vec![VmVal::None; 2];
        assert!(
            UnboxedF64Plan::try_build(&chunk, &init_stack, 0, 0, None, usize::MAX).is_none(),
            "含 None 默认局部变量时应回退通用内核，不得静默转为 0.0"
        );
    }
}
