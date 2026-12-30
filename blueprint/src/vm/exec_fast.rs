//! 非调试高速寄存器字节码解释器（`exec_fast`）。
//!
//! 关键性能特征：
//! - 共享连续寄存器值栈 `value_stack: Vec<VmVal>`（每槽 16 字节，无 `HashMap`/`BTreeMap`）
//! - 切片步数租借（`RunBudget::lease_steps` / `refund_steps`），热循环内零原子操作
//! - 仅在发生运行期错误时才查冷表 `pc_to_node` 还原 `SourceLocation`
//! - 紧凑无堆分配续体栈 `cont_stack: Vec<VmCont>`

use super::chunk::{BytecodeModule, CompiledChunk};
use super::opcode::{MathBinaryOp, MathUnaryOp, Opcode, decode_compare_mode};
use super::value::VmVal;
use crate::program::{EntryKey, ExecutionLimits, Host, InvocationScope, InvocationState, NamedValues, StepResult};
use crate::run_support::{MAX_VALUE_BYTES, RunBudget, check_value_size};
use crate::{PreparedProgram, SourceLocation, Value, ValueType};
use blueprint_definition::CompareMode;
use std::collections::BTreeMap;
use std::sync::Arc;

/// 紧凑帧续体条目（纯 `Copy`，存放在可复用 `Vec` 中，无堆分配）。
#[derive(Clone, Copy, Debug)]
enum VmCont {
    /// `Sequence` 后续分支 PC。
    Jump(u32),
    /// `ForLoop` / `ForLoopWithBreak` 通用续体。
    For {
        loop_id: u16,
        idx_reg: u16,
        last_reg: u16,
        eff_reg: u16,
        body_pc: u32,
        completed_pc: u32,
        broken: bool,
    },
    /// `WhileLoop` 条件重评续体。
    While { head_pc: u32 },
}

/// 轻量调用帧（不含任何 `HashMap` / `BTreeMap`）。
struct VmFrame {
    chunk_idx: u16,
    /// 本帧在共享 `value_stack` 中的基址。
    base: usize,
    /// 下一条待执行指令 PC。
    pc: u32,
    /// 本帧在 `cont_stack` 中的起始深度（帧返回时回退至此）。
    cont_base: usize,
    /// 本帧 Effect 执行就绪位图（最多支持 64 个 Effect 槽位使用单 u64，更多自动落入溢出 vec）。
    effect_bits_inline: u64,
    effect_bits_extra: Vec<u64>,
    /// 本帧是否作为纯数据调用压入（用于 `host_epoch` 变更时截断回退）。
    is_pure_call: bool,
    /// 同步调用返回后结果写入调用方寄存器的描述索引（根帧为 `None`）。
    caller_call_desc: Option<u16>,
}

impl VmFrame {
    #[inline]
    fn mark_effect_ready(&mut self, slot: u16) {
        let idx = slot as usize;
        if idx < 64 {
            self.effect_bits_inline |= 1u64 << idx;
        } else {
            let word = (idx - 64) / 64;
            if self.effect_bits_extra.len() <= word {
                self.effect_bits_extra.resize(word + 1, 0);
            }
            self.effect_bits_extra[word] |= 1u64 << ((idx - 64) % 64);
        }
    }

    #[inline]
    fn is_effect_ready(&self, slot: u16) -> bool {
        let idx = slot as usize;
        if idx < 64 {
            (self.effect_bits_inline >> idx) & 1 != 0
        } else {
            let word = (idx - 64) / 64;
            self.effect_bits_extra
                .get(word)
                .is_some_and(|w| (*w >> ((idx - 64) % 64)) & 1 != 0)
        }
    }
}

/// 独立高速寄存器字节码执行状态（可由 `ProgramInvocation` 直接驱动）。
pub(crate) struct FastVm {
    prepared: Arc<PreparedProgram>,
    module: Arc<BytecodeModule>,
    scope: InvocationScope,
    limits: ExecutionLimits,
    budget: RunBudget,
    frames: Vec<VmFrame>,
    value_stack: Vec<VmVal>,
    cont_stack: Vec<VmCont>,
    state: InvocationState,
    host_epoch: Option<u64>,
    last_source: Option<SourceLocation>,
    forbid_yield: bool,
    stepped: bool,
    /// 当单次 `slice_steps` 小于基本块步数权重时暂存未缴清的余量，防止小切片死循环让出。
    step_debt: u32,
    /// 根帧初始化时保留的字节数（仅用于未步进前切换旧帧时退还，防止双重计费）。
    initial_frame_bytes: usize,
}

impl FastVm {
    /// 基于冻结 `PreparedProgram` 与编译后的 `BytecodeModule` 创建高速执行实例。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        prepared: Arc<PreparedProgram>,
        module: Arc<BytecodeModule>,
        entry: EntryKey,
        scope: InvocationScope,
        args: NamedValues,
        limits: ExecutionLimits,
        budget: RunBudget,
        min_frame_bytes: usize,
    ) -> Result<Self, String> {
        let chunk_idx = module
            .chunk_index(entry)
            .ok_or_else(|| "bytecode entry is missing".to_owned())?;
        let chunk = module.chunk(chunk_idx);

        // 入口参数完整性与类型校验，与旧路径保持严格一致。
        if args.len() != chunk.inputs.len() {
            for (port_id, _) in chunk.inputs.iter() {
                if !args.contains_key(port_id) {
                    return Err(format!("missing invocation port {port_id}"));
                }
            }
            return Err("invocation received an undeclared input port".into());
        }

        let initial_frame_bytes = chunk.frame_retained_bytes.max(min_frame_bytes);
        budget.retain(initial_frame_bytes)?;
        let reg_count = chunk.reg_count as usize;
        let mut value_stack = Vec::with_capacity(reg_count.max(32));
        value_stack.resize(reg_count, VmVal::None);

        for (slot, (port_id, ty)) in chunk.inputs.iter().enumerate() {
            let raw = args
                .get(port_id)
                .ok_or_else(|| format!("missing invocation port {port_id}"))?;
            let vm_val = cast_value_in(raw, ty, limits.value_bytes)?;
            value_stack[slot] = vm_val;
        }

        // 初始化图局部变量默认值。
        let local_base = chunk.local_base as usize;
        for (i, default_val) in chunk.local_defaults.iter().enumerate() {
            value_stack[local_base + i] = default_val.clone();
        }

        let root_frame = VmFrame {
            chunk_idx,
            base: 0,
            pc: 0,
            cont_base: 0,
            effect_bits_inline: 0,
            effect_bits_extra: Vec::new(),
            is_pure_call: false,
            caller_call_desc: None,
        };

        Ok(Self {
            prepared,
            module,
            scope,
            limits,
            budget,
            frames: vec![root_frame],
            value_stack,
            cont_stack: Vec::new(),
            state: InvocationState::Ready,
            host_epoch: None,
            last_source: None,
            forbid_yield: false,
            stepped: false,
            step_debt: 0,
            initial_frame_bytes,
        })
    }

    pub(crate) fn initial_frame_bytes(&self) -> usize {
        self.initial_frame_bytes
    }

    pub(crate) fn set_forbid_yield(&mut self, forbid: bool) {
        self.forbid_yield = forbid;
    }

    pub(crate) fn has_stepped(&self) -> bool {
        self.stepped
    }

    /// 在尚未开始步进前提取入口参数，供动态开启调试时平滑切回旧图求值器。
    pub(crate) fn extract_root_args(&self) -> NamedValues {
        let mut out = BTreeMap::new();
        if let Some(root) = self.frames.first() {
            let chunk = self.module.chunk(root.chunk_idx);
            for (slot, (port_id, _)) in chunk.inputs.iter().enumerate() {
                if let Some(v) = self.value_stack.get(root.base + slot) {
                    out.insert(*port_id, v.to_value_cloned());
                }
            }
        }
        out
    }

    pub(crate) fn state(&self) -> &InvocationState {
        &self.state
    }

    pub(crate) fn source_location(&self) -> Option<&SourceLocation> {
        self.last_source.as_ref()
    }

    pub(crate) fn is_terminal(&self) -> bool {
        matches!(
            self.state,
            InvocationState::Completed(_)
                | InvocationState::Cancelled
                | InvocationState::Faulted(_)
        )
    }

    pub(crate) fn cancel(&mut self) {
        self.budget.cancel();
        if !self.is_terminal() {
            self.state = InvocationState::Cancelled;
        }
    }

    /// 推进最多 `slice_steps` 步执行（使用切片租借，热循环零原子 CAS）。
    pub(crate) fn step(&mut self, host: &mut dyn Host, slice_steps: u32) -> StepResult {
        if self.is_terminal()
            || matches!(
                self.state,
                InvocationState::Suspended(_) | InvocationState::DebugPaused(_)
            )
        {
            return StepResult {
                state: self.state.clone(),
                steps_consumed: 0,
            };
        }
        if host.safe_point_required() || slice_steps == 0 {
            self.state = InvocationState::Yielded;
            return StepResult {
                state: self.state.clone(),
                steps_consumed: 0,
            };
        }

        // 检查外部状态纪元：若期间外部状态变动，回退未提交的状态依赖纯序言。
        let epoch = host.state_epoch(&self.scope);
        if self.host_epoch != Some(epoch) {
            self.rollback_provisional_pure();
            self.host_epoch = Some(epoch);
        }

        let leased = match self.budget.lease_steps(slice_steps) {
            Ok(n) => n,
            Err(err) => {
                self.state = if err.contains("cancelled") {
                    InvocationState::Cancelled
                } else {
                    InvocationState::Faulted(err)
                };
                return StepResult {
                    state: self.state.clone(),
                    steps_consumed: 0,
                };
            }
        };

        self.stepped = true;
        self.state = InvocationState::Ready;
        let mut remaining = leased;

        // 优先清偿上一次小切片遗留的基本块步数欠款，保证 `slice_steps = 1` 也能稳定推进。
        if self.step_debt > 0 {
            let pay = remaining.min(self.step_debt);
            remaining -= pay;
            self.step_debt -= pay;
            if self.step_debt > 0 {
                let consumed = leased.saturating_sub(remaining);
                self.budget.refund_steps(remaining);
                if self.budget.remaining_steps() == 0 {
                    self.populate_fault_source();
                    self.state = InvocationState::Faulted("execution step budget exhausted".into());
                } else {
                    self.state = InvocationState::Yielded;
                }
                return StepResult {
                    state: self.state.clone(),
                    steps_consumed: consumed,
                };
            }
        }

        let result = self.run_loop(host, &mut remaining);
        let consumed = leased.saturating_sub(remaining);
        self.budget.refund_steps(remaining);

        if let Err(err) = result {
            self.populate_fault_source();
            self.state = if err.contains("cancelled") {
                InvocationState::Cancelled
            } else {
                InvocationState::Faulted(err)
            };
        } else if matches!(self.state, InvocationState::Ready) {
            self.state = InvocationState::Yielded;
        }

        StepResult {
            state: self.state.clone(),
            steps_consumed: consumed,
        }
    }

    /// 当 `host_epoch` 变更时，将当前尚未提交的纯求值（含纯子函数帧）回退至序言起点。
    fn rollback_provisional_pure(&mut self) {
        if let Some(first_pure) = self.frames.iter().position(|f| f.is_pure_call) {
            let cont_base = self.frames[first_pure].cont_base;
            let base = self.frames[first_pure].base;
            self.frames.truncate(first_pure);
            self.cont_stack.truncate(cont_base);
            self.value_stack.truncate(base);
        }
        if let Some(frame) = self.frames.last_mut() {
            let chunk = self.module.chunk(frame.chunk_idx);
            if let Some(start_pc) = chunk.demand_region_start(frame.pc) {
                frame.pc = start_pc;
            }
        }
    }

    /// 仅在报错时查冷表还原 `SourceLocation`。
    fn populate_fault_source(&mut self) {
        if let Some(frame) = self.frames.last() {
            let chunk = self.module.chunk(frame.chunk_idx);
            let fault_pc = frame.pc.saturating_sub(1);
            if let Some(node_id) = chunk.node_at_pc(fault_pc) {
                self.last_source = self
                    .prepared
                    .source_location(chunk.graph_id, node_id)
                    .cloned();
            }
        }
    }

    /// 核心寄存器字节码分发紧循环。
    fn run_loop(&mut self, host: &mut dyn Host, remaining: &mut u32) -> Result<(), String> {
        // 缓存当前帧高频变量到 CPU 寄存器，仅在跨帧切换（CallFn / Return）时刷新。
        let mut frame_idx = self.frames.len() - 1;
        let mut chunk_idx = self.frames[frame_idx].chunk_idx;
        let mut base = self.frames[frame_idx].base;
        let mut pc = self.frames[frame_idx].pc as usize;

        loop {
            let chunk: &CompiledChunk = self.module.chunk(chunk_idx);
            let Some(&instr) = chunk.code.get(pc) else {
                // 到达字节码末尾按隐式结束处理。
                self.frames[frame_idx].pc = pc as u32;
                if self.handle_end_branch(frame_idx, &mut chunk_idx, &mut base, &mut pc, true)? {
                    return Ok(());
                }
                frame_idx = self.frames.len() - 1;
                continue;
            };
            pc += 1;

            match instr.op {
                Opcode::ChargeBlock => {
                    let cost = instr.a as u32;
                    if *remaining < cost {
                        // 本切片不足以支付整个基本块：消费完当前切片余量并记入 step_debt，
                        // 下次 step() 清偿完欠款后再执行该基本块体，避免小切片死循环。
                        self.step_debt = cost - *remaining;
                        *remaining = 0;
                        self.frames[frame_idx].pc = pc as u32;
                        if self.budget.remaining_steps() == 0 {
                            return Err("execution step budget exhausted".into());
                        }
                        self.state = InvocationState::Yielded;
                        return Ok(());
                    }
                    *remaining -= cost;
                }

                Opcode::Jump => {
                    pc = instr.jump_target() as usize;
                }

                Opcode::JumpIfFalse => {
                    let flag = self.value_stack[base + instr.a as usize]
                        .as_bool()
                        .ok_or("condition expects boolean")?;
                    if !flag {
                        pc = instr.jump_target() as usize;
                    }
                }

                Opcode::JumpIfTrue => {
                    let flag = self.value_stack[base + instr.a as usize]
                        .as_bool()
                        .ok_or("condition expects boolean")?;
                    if flag {
                        pc = instr.jump_target() as usize;
                    }
                }

                Opcode::LoadConst => {
                    let val = &chunk.consts[instr.b as usize];
                    if !val.is_inline() && val.byte_size() > self.limits.value_bytes {
                        self.frames[frame_idx].pc = pc as u32;
                        return Err("execution value size budget exhausted".into());
                    }
                    self.value_stack[base + instr.a as usize] = val.clone();
                }

                Opcode::LoadNone => {
                    self.value_stack[base + instr.a as usize] = VmVal::None;
                }

                Opcode::LoadBool => {
                    self.value_stack[base + instr.a as usize] = VmVal::Bool(instr.flags != 0);
                }

                Opcode::Move => {
                    let val = self.value_stack[base + instr.b as usize].clone();
                    self.value_stack[base + instr.a as usize] = val;
                }

                Opcode::SetLocal => {
                    let val = self.value_stack[base + instr.b as usize].clone();
                    if instr.flags != 0 && !val.is_inline() {
                        let public_val = val.to_value_cloned();
                        host.validate_local_value(&self.scope, &public_val)?;
                        self.budget.retain(val.byte_size())?;
                    }
                    self.value_stack[base + instr.a as usize] = val;
                }

                Opcode::CastI64ToF64 => {
                    let v = self.value_stack[base + instr.b as usize]
                        .as_f64()
                        .ok_or("runtime value conversion is incompatible")?;
                    self.value_stack[base + instr.a as usize] = VmVal::Float(v);
                }

                Opcode::CastF64ToI64 => {
                    let v = match self.value_stack[base + instr.b as usize] {
                        VmVal::Int(i) => i,
                        VmVal::Float(f) => f as i64,
                        VmVal::Bool(b) => i64::from(b),
                        _ => return Err("runtime value conversion is incompatible".into()),
                    };
                    self.value_stack[base + instr.a as usize] = VmVal::Int(v);
                }

                Opcode::CastToBool => {
                    let b = self.value_stack[base + instr.b as usize]
                        .as_bool()
                        .ok_or("runtime value conversion is incompatible")?;
                    self.value_stack[base + instr.a as usize] = VmVal::Bool(b);
                }

                Opcode::Cast => {
                    let target = &chunk.types[instr.c as usize];
                    let src = &self.value_stack[base + instr.b as usize];
                    let actual = src.value_type();
                    if !target.can_cast_from(&actual) {
                        return Err(format!("runtime value type {actual:?} is not {target:?}"));
                    }
                    let converted = src
                        .cast_to(target)
                        .ok_or("runtime value conversion is incompatible")?;
                    self.value_stack[base + instr.a as usize] = converted;
                }

                // ---- 特化整型算术 ----
                Opcode::AddI64 => {
                    let a = match self.value_stack[base + instr.b as usize] {
                        VmVal::Int(v) => v,
                        _ => return Err("Add expects integer inputs".into()),
                    };
                    let b = match self.value_stack[base + instr.c as usize] {
                        VmVal::Int(v) => v,
                        _ => return Err("Add expects integer inputs".into()),
                    };
                    let sum = a.checked_add(b).ok_or("integer addition overflow")?;
                    self.value_stack[base + instr.a as usize] = VmVal::Int(sum);
                }

                Opcode::SubI64 => {
                    let a = match self.value_stack[base + instr.b as usize] {
                        VmVal::Int(v) => v,
                        _ => return Err("Subtract expects integer inputs".into()),
                    };
                    let b = match self.value_stack[base + instr.c as usize] {
                        VmVal::Int(v) => v,
                        _ => return Err("Subtract expects integer inputs".into()),
                    };
                    let diff = a.checked_sub(b).ok_or("integer subtraction overflow")?;
                    self.value_stack[base + instr.a as usize] = VmVal::Int(diff);
                }

                Opcode::MulI64 => {
                    let a = match self.value_stack[base + instr.b as usize] {
                        VmVal::Int(v) => v,
                        _ => return Err("Mul expects integer inputs".into()),
                    };
                    let b = match self.value_stack[base + instr.c as usize] {
                        VmVal::Int(v) => v,
                        _ => return Err("Mul expects integer inputs".into()),
                    };
                    let prod = a.checked_mul(b).ok_or("integer multiplication overflow")?;
                    self.value_stack[base + instr.a as usize] = VmVal::Int(prod);
                }

                Opcode::AddI64Imm => {
                    let a = match self.value_stack[base + instr.b as usize] {
                        VmVal::Int(v) => v,
                        _ => return Err("AddI64Imm expects integer".into()),
                    };
                    let imm = (instr.c as i16) as i64;
                    let sum = a.checked_add(imm).ok_or("integer addition overflow")?;
                    self.value_stack[base + instr.a as usize] = VmVal::Int(sum);
                }

                Opcode::CmpI64 => {
                    let a = match self.value_stack[base + instr.b as usize] {
                        VmVal::Int(v) => v,
                        _ => return Err("CmpI64 expects integer".into()),
                    };
                    let b = match self.value_stack[base + instr.c as usize] {
                        VmVal::Int(v) => v,
                        _ => return Err("CmpI64 expects integer".into()),
                    };
                    let res = match decode_compare_mode(instr.flags) {
                        CompareMode::Equal => a == b,
                        CompareMode::NotEqual => a != b,
                        CompareMode::Less => a < b,
                        CompareMode::LessEqual => a <= b,
                        CompareMode::Greater => a > b,
                        CompareMode::GreaterEqual => a >= b,
                    };
                    self.value_stack[base + instr.a as usize] = VmVal::Bool(res);
                }

                // ---- 特化浮点算术 ----
                Opcode::AddF64 => {
                    let a = read_f64(&self.value_stack[base + instr.b as usize])?;
                    let b = read_f64(&self.value_stack[base + instr.c as usize])?;
                    let v = a + b;
                    if !v.is_finite() {
                        return Err("runtime number is not finite".into());
                    }
                    self.value_stack[base + instr.a as usize] = VmVal::Float(v);
                }

                Opcode::SubF64 => {
                    let a = read_f64(&self.value_stack[base + instr.b as usize])?;
                    let b = read_f64(&self.value_stack[base + instr.c as usize])?;
                    let v = a - b;
                    if !v.is_finite() {
                        return Err("nonfinite subtraction".into());
                    }
                    self.value_stack[base + instr.a as usize] = VmVal::Float(v);
                }

                Opcode::MulF64 => {
                    let a = read_f64(&self.value_stack[base + instr.b as usize])?;
                    let b = read_f64(&self.value_stack[base + instr.c as usize])?;
                    let v = a * b;
                    if !v.is_finite() {
                        return Err("runtime number is not finite".into());
                    }
                    self.value_stack[base + instr.a as usize] = VmVal::Float(v);
                }

                Opcode::DivF64 => {
                    let a = read_f64(&self.value_stack[base + instr.b as usize])?;
                    let b = read_f64(&self.value_stack[base + instr.c as usize])?;
                    if b == 0.0 {
                        return Err("division by zero".into());
                    }
                    let v = a / b;
                    if !v.is_finite() {
                        return Err("nonfinite division".into());
                    }
                    self.value_stack[base + instr.a as usize] = VmVal::Float(v);
                }

                Opcode::RemF64 => {
                    let a = read_f64(&self.value_stack[base + instr.b as usize])?;
                    let b = read_f64(&self.value_stack[base + instr.c as usize])?;
                    if b == 0.0 {
                        return Err("数学表达式取模除数为 0".into());
                    }
                    let v = a % b;
                    if !v.is_finite() {
                        return Err("数学表达式产生非有限数值（NaN 或无穷大）".into());
                    }
                    self.value_stack[base + instr.a as usize] = VmVal::Float(v);
                }

                Opcode::PowF64 => {
                    let a = read_f64(&self.value_stack[base + instr.b as usize])?;
                    let b = read_f64(&self.value_stack[base + instr.c as usize])?;
                    let v = a.powf(b);
                    if !v.is_finite() {
                        return Err("数学表达式产生非有限数值（NaN 或无穷大）".into());
                    }
                    self.value_stack[base + instr.a as usize] = VmVal::Float(v);
                }

                Opcode::NegF64 => {
                    let a = read_f64(&self.value_stack[base + instr.b as usize])?;
                    let v = -a;
                    if !v.is_finite() {
                        return Err("数学表达式产生非有限数值（NaN 或无穷大）".into());
                    }
                    self.value_stack[base + instr.a as usize] = VmVal::Float(v);
                }

                Opcode::EnsureFiniteF64 => {
                    let v = self.value_stack[base + instr.b as usize]
                        .as_f64()
                        .filter(|x| x.is_finite())
                        .ok_or("Math Expression 引脚需要有限数值")?;
                    self.value_stack[base + instr.a as usize] = VmVal::Float(v);
                }

                Opcode::CmpF64 => {
                    let a = read_f64(&self.value_stack[base + instr.b as usize])?;
                    let b = read_f64(&self.value_stack[base + instr.c as usize])?;
                    if !a.is_finite() || !b.is_finite() {
                        return Err("Compare order expects finite compatible numbers".into());
                    }
                    let res = match decode_compare_mode(instr.flags) {
                        CompareMode::Equal => a == b,
                        CompareMode::NotEqual => a != b,
                        CompareMode::Less => a < b,
                        CompareMode::LessEqual => a <= b,
                        CompareMode::Greater => a > b,
                        CompareMode::GreaterEqual => a >= b,
                    };
                    self.value_stack[base + instr.a as usize] = VmVal::Bool(res);
                }

                Opcode::MathUnaryF64 => {
                    let x = read_f64(&self.value_stack[base + instr.b as usize])?;
                    let op = MathUnaryOp::from_u8(instr.flags).ok_or("invalid math unary op")?;
                    let v = eval_math_unary(op, x)?;
                    self.value_stack[base + instr.a as usize] = VmVal::Float(v);
                }

                Opcode::MathBinaryF64 => {
                    let x = read_f64(&self.value_stack[base + instr.b as usize])?;
                    let y = read_f64(&self.value_stack[base + instr.c as usize])?;
                    let op = MathBinaryOp::from_u8(instr.flags).ok_or("invalid math binary op")?;
                    let v = eval_math_binary(op, x, y)?;
                    self.value_stack[base + instr.a as usize] = VmVal::Float(v);
                }

                Opcode::ClampF64 => {
                    let [vr, lor, hir] = chunk.ternary_descs[instr.b as usize];
                    let v = self.value_stack[base + vr as usize]
                        .as_f64()
                        .filter(|x| x.is_finite())
                        .ok_or("Clamp expects finite value")?;
                    let lo = self.value_stack[base + lor as usize]
                        .as_f64()
                        .filter(|x| x.is_finite())
                        .unwrap_or(0.0);
                    let hi = self.value_stack[base + hir as usize]
                        .as_f64()
                        .filter(|x| x.is_finite())
                        .unwrap_or(1.0);
                    let (min_v, max_v) = if lo <= hi { (lo, hi) } else { (hi, lo) };
                    self.value_stack[base + instr.a as usize] = VmVal::Float(v.clamp(min_v, max_v));
                }

                Opcode::LerpF64 => {
                    let [xr, yr, tr] = chunk.ternary_descs[instr.b as usize];
                    let x = read_f64(&self.value_stack[base + xr as usize])?;
                    let y = read_f64(&self.value_stack[base + yr as usize])?;
                    let t = read_f64(&self.value_stack[base + tr as usize])?;
                    let v = x + (y - x) * t;
                    if !v.is_finite() {
                        return Err("数学表达式产生非有限数值（NaN 或无穷大）".into());
                    }
                    self.value_stack[base + instr.a as usize] = VmVal::Float(v);
                }

                Opcode::NearlyEqF64 => {
                    let [ar, br, tr] = chunk.ternary_descs[instr.b as usize];
                    let a = self.value_stack[base + ar as usize]
                        .as_f64()
                        .ok_or("NearlyEqual expects numeric a")?;
                    let b = self.value_stack[base + br as usize]
                        .as_f64()
                        .ok_or("NearlyEqual expects numeric b")?;
                    let tol = self.value_stack[base + tr as usize]
                        .as_f64()
                        .filter(|v| v.is_finite())
                        .unwrap_or(1e-4)
                        .max(0.0);
                    self.value_stack[base + instr.a as usize] =
                        VmVal::Bool(a.is_finite() && b.is_finite() && (a - b).abs() <= tol);
                }

                Opcode::NotBool => {
                    let b = self.value_stack[base + instr.b as usize]
                        .as_bool()
                        .ok_or("Not expects boolean")?;
                    self.value_stack[base + instr.a as usize] = VmVal::Bool(!b);
                }

                Opcode::XorBool => {
                    let a = self.value_stack[base + instr.b as usize]
                        .as_bool()
                        .ok_or("Xor expects boolean")?;
                    let b = self.value_stack[base + instr.c as usize]
                        .as_bool()
                        .ok_or("Xor expects boolean")?;
                    self.value_stack[base + instr.a as usize] = VmVal::Bool(a ^ b);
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
                                    format!("Math Expression 引脚 {} 需要有限数值", meta.name)
                                })?,
                            blueprint_definition::MathExprType::Boolean => raw
                                .as_bool()
                                .map(blueprint_definition::MathValue::Boolean)
                                .ok_or_else(|| {
                                    format!("Math Expression 引脚 {} 需要布尔值", meta.name)
                                })?,
                            blueprint_definition::MathExprType::Vector => raw
                                .as_vector()
                                .filter(|v| v.iter().all(|c| c.is_finite()))
                                .map(blueprint_definition::MathValue::Vector)
                                .ok_or_else(|| {
                                    format!("Math Expression 引脚 {} 需要有限向量", meta.name)
                                })?,
                        };
                        inputs.push(mv);
                    }
                    let result = desc.expr.eval_with_values(&inputs, || {
                        if *remaining == 0 {
                            return Err("execution step budget exhausted".into());
                        }
                        *remaining -= 1;
                        Ok(())
                    })?;
                    self.value_stack[base + instr.a as usize] = match result {
                        blueprint_definition::MathValue::Number(v) => VmVal::Float(v),
                        blueprint_definition::MathValue::Boolean(b) => VmVal::Bool(b),
                        blueprint_definition::MathValue::Vector(v) => VmVal::vector(v),
                    };
                }

                // ---- 泛化算术兜底 ----
                Opcode::AddAny => {
                    let lhs = &self.value_stack[base + instr.b as usize];
                    let rhs = &self.value_stack[base + instr.c as usize];
                    let out = if let (Some(a), Some(b)) = (lhs.as_i64(), rhs.as_i64()) {
                        VmVal::Int(a.checked_add(b).ok_or("integer addition overflow")?)
                    } else if let (Some(a), Some(b)) = (lhs.as_f64(), rhs.as_f64()) {
                        let v = a + b;
                        if !v.is_finite() {
                            return Err("runtime number is not finite".into());
                        }
                        VmVal::Float(v)
                    } else {
                        return Err("Add expects numeric inputs".into());
                    };
                    self.value_stack[base + instr.a as usize] = out;
                }

                Opcode::SubAny => {
                    let lhs = &self.value_stack[base + instr.b as usize];
                    let rhs = &self.value_stack[base + instr.c as usize];
                    let out = if let (Some(a), Some(b)) = (lhs.as_i64(), rhs.as_i64()) {
                        VmVal::Int(a.checked_sub(b).ok_or("integer subtraction overflow")?)
                    } else {
                        let a = lhs.as_f64().ok_or("Subtract expects numeric lhs")?;
                        let b = rhs.as_f64().ok_or("Subtract expects numeric rhs")?;
                        let v = a - b;
                        if !v.is_finite() {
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
                        VmVal::Int(a.checked_mul(b).ok_or("integer multiplication overflow")?)
                    } else if let (Some(a), Some(b)) = (lhs.as_f64(), rhs.as_f64()) {
                        let v = a * b;
                        if !v.is_finite() {
                            return Err("runtime number is not finite".into());
                        }
                        VmVal::Float(v)
                    } else {
                        return Err("Mul expects numeric inputs".into());
                    };
                    self.value_stack[base + instr.a as usize] = out;
                }

                Opcode::DivAny => {
                    let lhs = &self.value_stack[base + instr.b as usize];
                    let rhs = &self.value_stack[base + instr.c as usize];
                    let denom = rhs.as_f64().ok_or("Divide expects numeric rhs")?;
                    if denom == 0.0 {
                        return Err("division by zero".into());
                    }
                    let num = lhs.as_f64().ok_or("Divide expects numeric lhs")?;
                    let v = num / denom;
                    if !v.is_finite() {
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
                            (Some(a), Some(b)) if a.is_finite() && b.is_finite() => a.partial_cmp(&b),
                            _ => None,
                        },
                    };
                    let eq = order.map_or_else(|| lhs == rhs, |o| o == std::cmp::Ordering::Equal);
                    let res = match decode_compare_mode(instr.flags) {
                        CompareMode::Equal => eq,
                        CompareMode::NotEqual => !eq,
                        CompareMode::Less => {
                            order.ok_or("Compare order expects finite compatible numbers")?
                                == std::cmp::Ordering::Less
                        }
                        CompareMode::LessEqual => {
                            order.ok_or("Compare order expects finite compatible numbers")?
                                != std::cmp::Ordering::Greater
                        }
                        CompareMode::Greater => {
                            order.ok_or("Compare order expects finite compatible numbers")?
                                == std::cmp::Ordering::Greater
                        }
                        CompareMode::GreaterEqual => {
                            order.ok_or("Compare order expects finite compatible numbers")?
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
                    let a = self.value_stack[base + instr.b as usize]
                        .as_f64()
                        .ok_or("Less expects numeric lhs")?;
                    let b = self.value_stack[base + instr.c as usize]
                        .as_f64()
                        .ok_or("Less expects numeric rhs")?;
                    self.value_stack[base + instr.a as usize] = VmVal::Bool(a < b);
                }

                Opcode::AppendStr => {
                    let a = self.value_stack[base + instr.b as usize].to_string_lossy();
                    let b = self.value_stack[base + instr.c as usize].to_string_lossy();
                    let len = a.len().saturating_add(b.len());
                    check_value_size(len)?;
                    if len > self.limits.value_bytes {
                        return Err("execution value size budget exhausted".into());
                    }
                    self.budget.retain(len)?;
                    let mut out = String::with_capacity(len);
                    out.push_str(&a);
                    out.push_str(&b);
                    self.value_stack[base + instr.a as usize] = VmVal::str(out);
                }

                Opcode::FormatText => {
                    let desc = &chunk.format_texts[instr.b as usize];
                    let tpl = self.value_stack[base + desc.template_reg as usize].to_string_lossy();
                    check_value_size(tpl.len())?;
                    let mut replacements = Vec::with_capacity(desc.arg_regs.len());
                    for &reg in desc.arg_regs.iter() {
                        replacements.push(self.value_stack[base + reg as usize].to_string_lossy());
                    }
                    let formatted = format_text_fast(&tpl, &replacements)?;
                    if formatted.len() > self.limits.value_bytes {
                        return Err("execution value size budget exhausted".into());
                    }
                    self.budget.retain(formatted.len())?;
                    self.value_stack[base + instr.a as usize] = VmVal::str(formatted);
                }

                // ---- 流程控制与续体 ----
                Opcode::SwitchInt => {
                    let sel = self.value_stack[base + instr.a as usize]
                        .as_i64()
                        .ok_or("missing integer flow input selection")?;
                    let desc = &chunk.switch_ints[instr.b as usize];
                    let target = sel
                        .checked_sub(desc.start_index)
                        .and_then(|i| usize::try_from(i).ok())
                        .and_then(|i| desc.case_pcs.get(i).copied())
                        .unwrap_or(desc.default_pc);
                    pc = target as usize;
                }

                Opcode::SwitchStr => {
                    let sel = self.value_stack[base + instr.a as usize]
                        .as_str()
                        .ok_or("missing string switch selection")?;
                    let desc = &chunk.switch_strs[instr.b as usize];
                    let folded = (!desc.case_sensitive).then(|| sel.to_lowercase());
                    let target = desc
                        .cases
                        .iter()
                        .find(|(label, _)| match &folded {
                            Some(target) => label == target,
                            None => label == sel,
                        })
                        .map_or(desc.default_pc, |(_, tpc)| *tpc);
                    pc = target as usize;
                }

                Opcode::PushSeqCont => {
                    let desc = &chunk.seq_conts[instr.a as usize];
                    for &next_pc in desc.remaining_pcs.iter().rev() {
                        self.cont_stack.push(VmCont::Jump(next_pc));
                    }
                }

                Opcode::EnterForCont => {
                    let desc = &chunk.for_conts[instr.a as usize];
                    let first = self.value_stack[base + desc.first_reg as usize]
                        .as_i64()
                        .ok_or("missing integer flow input first_index")?;
                    let last = self.value_stack[base + desc.last_reg as usize]
                        .as_i64()
                        .ok_or("missing integer flow input last_index")?;
                    self.value_stack[base + desc.index_reg as usize] = VmVal::Int(first);
                    self.frames[frame_idx].mark_effect_ready(desc.effect_slot);
                    if first > last {
                        pc = desc.completed_pc as usize;
                    } else {
                        self.cont_stack.push(VmCont::For {
                            loop_id: desc.loop_id,
                            idx_reg: desc.first_reg,
                            last_reg: desc.last_reg,
                            eff_reg: desc.index_reg,
                            body_pc: desc.body_pc,
                            completed_pc: desc.completed_pc,
                            broken: false,
                        });
                        pc = desc.body_pc as usize;
                    }
                }

                Opcode::BreakFor => {
                    let target_id = instr.a;
                    let cont_base = self.frames[frame_idx].cont_base;
                    for cont in self.cont_stack[cont_base..].iter_mut().rev() {
                        if let VmCont::For {
                            loop_id, broken, ..
                        } = cont
                            && *loop_id == target_id
                        {
                            *broken = true;
                            break;
                        }
                    }
                }

                Opcode::EnterWhileCont => {
                    let cond = self.value_stack[base + instr.a as usize]
                        .as_bool()
                        .unwrap_or(false);
                    if cond {
                        let head_pc = instr.jump_target();
                        self.cont_stack.push(VmCont::While { head_pc });
                    }
                }

                Opcode::EndBranch => {
                    self.frames[frame_idx].pc = pc as u32;
                    let allow_void = instr.flags != 0;
                    if self.handle_end_branch(frame_idx, &mut chunk_idx, &mut base, &mut pc, allow_void)? {
                        return Ok(());
                    }
                    frame_idx = self.frames.len() - 1;
                }

                Opcode::Yield => {
                    self.frames[frame_idx].pc = pc as u32;
                    if self.forbid_yield {
                        return Err("synchronous lifecycle/function cannot yield or wait".into());
                    }
                    self.state = InvocationState::Yielded;
                    return Ok(());
                }

                // ---- 函数调用与返回 ----
                Opcode::CallFn => {
                    if self.frames.len() >= self.limits.depth {
                        self.frames[frame_idx].pc = pc as u32;
                        return Err("execution call depth exhausted".into());
                    }
                    let desc_idx = instr.a;
                    let desc = &chunk.fn_calls[desc_idx as usize];
                    let callee_idx = desc.callee_chunk;
                    let callee = self.module.chunk(callee_idx);

                    self.budget.retain(callee.frame_retained_bytes)?;
                    self.frames[frame_idx].pc = pc as u32;

                    let new_base = self.value_stack.len();
                    let new_reg_count = callee.reg_count as usize;
                    self.value_stack
                        .resize(new_base + new_reg_count, VmVal::None);

                    // 直接拷贝实参至被调帧连续寄存器 `[new_base .. new_base + argc]`，零 HashMap！
                    for (slot, &arg_reg) in desc.arg_regs.iter().enumerate() {
                        let val = self.value_stack[base + arg_reg as usize].clone();
                        self.value_stack[new_base + slot] = val;
                    }
                    // 初始化被调帧局部变量默认值。
                    let local_base = new_base + callee.local_base as usize;
                    for (i, default_val) in callee.local_defaults.iter().enumerate() {
                        self.value_stack[local_base + i] = default_val.clone();
                    }

                    let cont_base = self.cont_stack.len();
                    self.frames.push(VmFrame {
                        chunk_idx: callee_idx,
                        base: new_base,
                        pc: 0,
                        cont_base,
                        effect_bits_inline: 0,
                        effect_bits_extra: Vec::new(),
                        is_pure_call: desc.pure_call,
                        caller_call_desc: Some(desc_idx),
                    });

                    frame_idx = self.frames.len() - 1;
                    chunk_idx = callee_idx;
                    base = new_base;
                    pc = 0;
                }

                Opcode::Return => {
                    let ret_base = base + instr.a as usize;
                    let ret_count = instr.b as usize;
                    let popped = self.frames.pop().unwrap();
                    self.cont_stack.truncate(popped.cont_base);

                    if let Some(caller) = self.frames.last() {
                        let caller_chunk = self.module.chunk(caller.chunk_idx);
                        let call_desc =
                            &caller_chunk.fn_calls[popped.caller_call_desc.unwrap() as usize];
                        let caller_base = caller.base;
                        for (i, &dst_reg) in call_desc.dst_regs.iter().enumerate() {
                            let val = if i < ret_count {
                                std::mem::replace(&mut self.value_stack[ret_base + i], VmVal::None)
                            } else {
                                VmVal::None
                            };
                            self.value_stack[caller_base + dst_reg as usize] = val;
                        }
                        self.value_stack.truncate(popped.base);
                        frame_idx = self.frames.len() - 1;
                        chunk_idx = caller.chunk_idx;
                        base = caller.base;
                        pc = caller.pc as usize;
                    } else {
                        // 根帧完成：组装最终 `NamedValues` 返回。
                        let mut out = BTreeMap::new();
                        for (i, (port_id, _)) in chunk.outputs.iter().enumerate() {
                            let val = if i < ret_count {
                                std::mem::replace(&mut self.value_stack[ret_base + i], VmVal::None)
                                    .to_value()
                            } else {
                                Value::None
                            };
                            out.insert(*port_id, val);
                        }
                        self.value_stack.clear();
                        self.state = InvocationState::Completed(out);
                        return Ok(());
                    }
                }

                // ---- 宿主变量与 Effect 就绪 ----
                Opcode::GetVar => {
                    let desc = &chunk.vars[instr.b as usize];
                    let raw = host.variable_get(&self.scope, desc.variable)?;
                    if !matches!(raw, Value::Int(_) | Value::Float(_) | Value::Bool(_) | Value::None)
                    {
                        self.budget.process_value(&raw)?;
                    }
                    let vm_val = cast_value_in(&raw, &desc.ty, self.limits.value_bytes)?;
                    self.value_stack[base + instr.a as usize] = vm_val;
                }

                Opcode::SetVar => {
                    let desc = &chunk.vars[instr.b as usize];
                    let val = self.value_stack[base + instr.a as usize].clone();
                    let public_val = val.to_value_cloned();
                    self.budget.retain(val.byte_size())?;
                    host.variable_set(&self.scope, desc.variable, public_val)?;
                    self.host_epoch = Some(host.state_epoch(&self.scope));
                    if let Some(eff_reg) = desc.eff_reg {
                        self.value_stack[base + eff_reg as usize] = val;
                    }
                    if let Some(slot) = desc.effect_slot {
                        self.frames[frame_idx].mark_effect_ready(slot);
                    }
                }

                Opcode::MarkEffectReady => {
                    self.frames[frame_idx].mark_effect_ready(instr.a);
                }

                Opcode::CheckEffectReady => {
                    if !self.frames[frame_idx].is_effect_ready(instr.a) {
                        self.frames[frame_idx].pc = pc as u32;
                        return Err("effect must execute through flow before its data output is read".into());
                    }
                }

                Opcode::Trap => {
                    self.frames[frame_idx].pc = pc as u32;
                    let msg = chunk.traps[instr.a as usize].clone();
                    return Err(msg);
                }
            }
        }
    }

    /// 处理支路结束：优先弹出本帧续体，若无续体则完成当前帧。返回 `true` 表示整个调用已完成。
    fn handle_end_branch(
        &mut self,
        frame_idx: usize,
        chunk_idx: &mut u16,
        base: &mut usize,
        pc: &mut usize,
        allow_implicit_void: bool,
    ) -> Result<bool, String> {
        let cont_base = self.frames[frame_idx].cont_base;
        while self.cont_stack.len() > cont_base {
            match self.cont_stack.pop().unwrap() {
                VmCont::Jump(next_pc) => {
                    *pc = next_pc as usize;
                    return Ok(false);
                }
                VmCont::While { head_pc } => {
                    *pc = head_pc as usize;
                    return Ok(false);
                }
                VmCont::For {
                    loop_id,
                    idx_reg,
                    last_reg,
                    eff_reg,
                    body_pc,
                    completed_pc,
                    broken,
                } => {
                    let cur = self.value_stack[*base + idx_reg as usize]
                        .as_i64()
                        .unwrap_or(0);
                    let last = self.value_stack[*base + last_reg as usize]
                        .as_i64()
                        .unwrap_or(-1);
                    if broken || cur >= last {
                        *pc = completed_pc as usize;
                        return Ok(false);
                    }
                    let next_i = cur.checked_add(1).ok_or("integer addition overflow")?;
                    self.value_stack[*base + idx_reg as usize] = VmVal::Int(next_i);
                    self.value_stack[*base + eff_reg as usize] = VmVal::Int(next_i);
                    self.cont_stack.push(VmCont::For {
                        loop_id,
                        idx_reg,
                        last_reg,
                        eff_reg,
                        body_pc,
                        completed_pc,
                        broken: false,
                    });
                    *pc = body_pc as usize;
                    return Ok(false);
                }
            }
        }

        if !allow_implicit_void {
            return Err("execution frame ended without declared return output".into());
        }

        // 无输出帧隐式正常完成。
        let popped = self.frames.pop().unwrap();
        self.cont_stack.truncate(popped.cont_base);
        if let Some(caller) = self.frames.last() {
            self.value_stack.truncate(popped.base);
            *chunk_idx = caller.chunk_idx;
            *base = caller.base;
            *pc = caller.pc as usize;
            Ok(false)
        } else {
            self.value_stack.clear();
            self.state = InvocationState::Completed(BTreeMap::new());
            Ok(true)
        }
    }
}

#[inline]
fn read_f64(val: &VmVal) -> Result<f64, String> {
    match val {
        VmVal::Float(f) => Ok(*f),
        VmVal::Int(i) => Ok(*i as f64),
        _ => Err("expected numeric operand".into()),
    }
}

fn cast_value_in(value: &Value, expected: &ValueType, limit: usize) -> Result<VmVal, String> {
    let actual = value.value_type();
    if actual != *expected && !expected.can_cast_from(&actual) {
        return Err(format!("runtime value type {actual:?} is not {expected:?}"));
    }
    let converted = if actual == *expected {
        VmVal::from_value(value.clone())
    } else {
        VmVal::from_value(
            value
                .cast_to(expected)
                .ok_or("runtime value conversion is incompatible")?,
        )
    };
    if let VmVal::Float(f) = converted
        && !f.is_finite()
    {
        return Err("runtime number is not finite".into());
    }
    if converted.byte_size() > limit {
        return Err("execution value size budget exhausted".into());
    }
    Ok(converted)
}

#[inline]
fn checked_f64(v: f64) -> Result<f64, String> {
    if v.is_finite() {
        Ok(v)
    } else {
        Err("数学表达式产生非有限数值（NaN 或无穷大）".into())
    }
}

fn eval_math_unary(op: MathUnaryOp, x: f64) -> Result<f64, String> {
    match op {
        MathUnaryOp::Sin => checked_f64(x.sin()),
        MathUnaryOp::Cos => checked_f64(x.cos()),
        MathUnaryOp::Tan => checked_f64(x.tan()),
        MathUnaryOp::Asin => {
            if !(-1.0..=1.0).contains(&x) {
                return Err("asin 参数必须在 [-1, 1] 范围内".into());
            }
            checked_f64(x.asin())
        }
        MathUnaryOp::Acos => {
            if !(-1.0..=1.0).contains(&x) {
                return Err("acos 参数必须在 [-1, 1] 范围内".into());
            }
            checked_f64(x.acos())
        }
        MathUnaryOp::Atan => checked_f64(x.atan()),
        MathUnaryOp::Sind => checked_f64(x.to_radians().sin()),
        MathUnaryOp::Cosd => checked_f64(x.to_radians().cos()),
        MathUnaryOp::Tand => checked_f64(x.to_radians().tan()),
        MathUnaryOp::DegToRad => checked_f64(x.to_radians()),
        MathUnaryOp::RadToDeg => checked_f64(x.to_degrees()),
        MathUnaryOp::Abs => checked_f64(x.abs()),
        MathUnaryOp::Floor => checked_f64(x.floor()),
        MathUnaryOp::Ceil => checked_f64(x.ceil()),
        MathUnaryOp::Round => checked_f64(x.round()),
        MathUnaryOp::Trunc => checked_f64(x.trunc()),
        MathUnaryOp::Frac => checked_f64(x - x.floor()),
        MathUnaryOp::Sign => checked_f64(if x > 0.0 {
            1.0
        } else if x < 0.0 {
            -1.0
        } else {
            0.0
        }),
        MathUnaryOp::Square => checked_f64(x * x),
        MathUnaryOp::Sqrt => {
            if x < 0.0 {
                return Err("sqrt 参数不能为负数".into());
            }
            checked_f64(x.sqrt())
        }
        MathUnaryOp::Exp => checked_f64(x.exp()),
        MathUnaryOp::Ln => {
            if x <= 0.0 {
                return Err("ln 参数必须大于 0".into());
            }
            checked_f64(x.ln())
        }
        MathUnaryOp::Log10 => {
            if x <= 0.0 {
                return Err("log10 参数必须大于 0".into());
            }
            checked_f64(x.log10())
        }
        MathUnaryOp::Log2 => {
            if x <= 0.0 {
                return Err("log2 参数必须大于 0".into());
            }
            checked_f64(x.log2())
        }
        MathUnaryOp::Saturate => checked_f64(x.clamp(0.0, 1.0)),
    }
}

fn eval_math_binary(op: MathBinaryOp, x: f64, y: f64) -> Result<f64, String> {
    match op {
        MathBinaryOp::Min => checked_f64(x.min(y)),
        MathBinaryOp::Max => checked_f64(x.max(y)),
        MathBinaryOp::Pow => checked_f64(x.powf(y)),
        MathBinaryOp::Atan2 => checked_f64(x.atan2(y)),
        MathBinaryOp::Fmod => {
            if y == 0.0 {
                return Err("fmod 除数不能为 0".into());
            }
            checked_f64(x % y)
        }
    }
}

/// 精简文本格式化，与 `value_compute::format_text` 语义保持一致。
fn format_text_fast(template: &str, replacements: &[String]) -> Result<String, String> {
    let mut result = String::with_capacity(template.len());
    let mut literal_start = 0;
    for (start, _) in template.match_indices('{') {
        if start < literal_start {
            continue;
        }
        let tail = &template[start + 1..];
        let digits = tail.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 || (digits > 1 && tail.starts_with('0')) {
            continue;
        }
        let after_idx = &tail[digits..];
        let (precision, closing_offset) = if after_idx.starts_with('}') {
            (None, digits + 1)
        } else if let Some(spec_tail) = after_idx.strip_prefix(":.") {
            let p_digits = spec_tail.bytes().take_while(u8::is_ascii_digit).count();
            let after_p = &spec_tail[p_digits..];
            let (has_f, close_ch) = if let Some(rest) = after_p.strip_prefix('f') {
                (1, rest.as_bytes().first().copied())
            } else {
                (0, after_p.as_bytes().first().copied())
            };
            if p_digits == 0 || close_ch != Some(b'}') {
                continue;
            }
            let Ok(prec) = spec_tail[..p_digits].parse::<usize>() else {
                continue;
            };
            (Some(prec.min(12)), digits + 2 + p_digits + has_f + 1)
        } else {
            continue;
        };
        if let Some(replacement) = tail[..digits]
            .parse::<usize>()
            .ok()
            .and_then(|index| replacements.get(index))
        {
            push_checked(&mut result, &template[literal_start..start])?;
            if let Some(prec) = precision {
                if let Ok(num) = replacement.trim().parse::<f64>()
                    && num.is_finite()
                {
                    let factor = 10f64.powi(prec as i32);
                    let rounded = (num * factor).round() / factor;
                    let clean = if rounded == 0.0 { 0.0 } else { rounded };
                    let formatted = format!("{clean:.prec$}");
                    push_checked(&mut result, &formatted)?;
                } else {
                    push_checked(&mut result, replacement)?;
                }
            } else {
                push_checked(&mut result, replacement)?;
            }
            literal_start = start + 1 + closing_offset;
        }
    }
    push_checked(&mut result, &template[literal_start..])?;
    Ok(result)
}

fn push_checked(buf: &mut String, part: &str) -> Result<(), String> {
    let len = buf.len().saturating_add(part.len());
    check_value_size(len)?;
    if len > MAX_VALUE_BYTES {
        return Err("execution value size budget exhausted".into());
    }
    buf.push_str(part);
    Ok(())
}
