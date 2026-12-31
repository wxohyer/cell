//! 非调试高速寄存器字节码解释器（`exec_fast`）。
//!
//! 关键性能特征：
//! - 共享连续寄存器值栈 `value_stack: Vec<VmVal>`（每槽 16 字节，无 `HashMap`/`BTreeMap`）
//! - 切片步数租借（`RunBudget::lease_steps` / `refund_steps`），热循环内零原子操作
//! - 仅在发生运行期错误时才查冷表 `pc_to_node` 还原 `SourceLocation`
//! - 紧凑无堆分配续体栈 `cont_stack: Vec<VmCont>`

use super::chunk::{BytecodeModule, CompiledChunk, EffectBitset};
use super::exec_m2::M2Flow;
use super::opcode::{MathBinaryOp, MathUnaryOp, Opcode, decode_compare_mode};
use super::value::VmVal;
use crate::program::{
    EntryKey, ExecutionLimits, FrameId, Host, HostParameter, HostTaskHandle, InstanceHandle,
    InvocationScope, InvocationState, NamedValues, StepResult,
};
use crate::run_support::{MAX_VALUE_BYTES, RunBudget, check_value_size};
use crate::{
    CompiledLibraryCall, FlowNodeState, LibraryCallError, PreparedProgram, SourceLocation,
    TypedArrayValue, Value, ValueType,
};
use blueprint_definition::{CompareMode, EventId};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};
use std::sync::Arc;
use std::time::Duration;

/// Timeline 60Hz 定时步长状态。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct VmTimelineStep {
    pub duration: Duration,
    pub next_phase: usize,
}

/// 延迟路径唤醒路由。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum VmDelayRoute {
    Completed(u32),
    Timeline {
        desc_idx: u16,
        generation: u64,
        step: VmTimelineStep,
    },
}

/// 帧内延迟队列项（按 `(deadline, ordinal)` 确定性出队）。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct VmDelayedPath {
    pub deadline: Duration,
    pub ordinal: u64,
    pub node_id: String,
    pub route: VmDelayRoute,
}

/// 紧凑帧续体条目（存放在可复用 `Vec` 中）。
#[derive(Clone, Debug)]
pub(super) enum VmCont {
    /// `Sequence` 或 `Timeline` 事件轨道后续分支 PC。
    Jump(u32),
    /// `ForLoop` / `ForLoopWithBreak` 通用续体（直接持有迭代值与上界，避免输入寄存器别名污染）。
    For {
        loop_id: u16,
        cur: i64,
        last: i64,
        eff_reg: u16,
        body_pc: u32,
        completed_pc: u32,
        broken: bool,
    },
    /// `WhileLoop` 条件重评续体。
    While { head_pc: u32 },
    /// `Timeline` 完成本拍 Update 与事件后，决定结束/循环/继续挂入定时队列。
    TimelineWait {
        desc_idx: u16,
        generation: u64,
        sample_at: Duration,
        phase: usize,
    },
    /// `Timeline` 定时恢复后推进时间轴并采样。
    TimelineAdvance {
        desc_idx: u16,
        generation: u64,
        sample_at: Duration,
        step: Option<VmTimelineStep>,
    },
    /// `ForEach` 集合迭代续体。
    ForEach {
        array: Arc<TypedArrayValue>,
        body_entry: EntryKey,
        body_chunk: u16,
        next_index: usize,
        count_reg: Option<u16>,
        effect_slot: u16,
        completed_pc: u32,
    },
}

/// 挂起上下文（用于 `resume()` 精确校验载荷、保留失败时的挂起态并精准定位源码节点）。
#[derive(Debug)]
pub(super) enum PendingSuspend {
    Delay {
        node_id: String,
        next_pc: u32,
        is_timeline: bool,
    },
    WaitEvent {
        node_id: String,
        event: EventId,
        target: InstanceHandle,
        desc_idx: u16,
    },
    HostTask {
        node_id: String,
        operation: crate::HostOperation,
        ticket: HostTaskHandle,
        desc_idx: u16,
        expected_outputs: Vec<HostParameter>,
    },
    PublicCall {
        node_id: String,
        ticket: HostTaskHandle,
        desc_idx: u16,
        expected_outputs: Vec<HostParameter>,
    },
    LibraryTask {
        node_id: String,
        ticket: HostTaskHandle,
        desc_idx: u16,
        call: Arc<CompiledLibraryCall>,
        expected_outputs: Vec<HostParameter>,
    },
}

impl PendingSuspend {
    pub(super) fn node_id(&self) -> &str {
        match self {
            Self::Delay { node_id, .. }
            | Self::WaitEvent { node_id, .. }
            | Self::HostTask { node_id, .. }
            | Self::PublicCall { node_id, .. }
            | Self::LibraryTask { node_id, .. } => node_id,
        }
    }
}

/// 轻量调用帧（不含任何 `HashMap` / `BTreeMap`）。
pub(super) struct VmFrame {
    pub id: std::sync::OnceLock<FrameId>,
    pub chunk_idx: u16,
    /// 本帧在共享 `value_stack` 中的基址。
    pub base: usize,
    /// 下一条待执行指令 PC。
    pub pc: u32,
    /// 本帧在 `cont_stack` 中的起始深度（帧返回时回退至此）。
    pub cont_base: usize,
    /// 本帧单调递增的操作序号（用于 `EffectCallId`、`MultiGate`、`DelayedPath`）。
    pub ordinal: u64,
    /// 调试检查点专用访问序号（与 `ordinal` 彻底隔离，避免调试器产生观察者效应）。
    pub debug_ordinal: u64,
    /// 本帧局部变量写入纪元（每次 `SetLocal` 自增，供调试快照与监视面板观测）。
    pub local_epoch: u64,
    /// 调试轨迹去重掩码（仅在开启轨迹捕获时更新）。
    pub trace_visit: Option<(u64, u8)>,
    /// 调试步进时当前 PC 上已处理的 `DebugPoint` 偏移（防止暂停恢复后重复命中同一点）。
    pub debug_point_cursor: Option<(u32, usize)>,
    /// 本帧 Effect 执行就绪位图（前 64 个槽位内联于单个 u64，超出自动按需扩展）。
    pub effect_bits: EffectBitset,
    /// 调试模式专用寄存器已写位图（仅在 `reg_written_tracked == true` 且 `SINGLE_STEP == true` 时维护，`exec_fast` 零成本）。
    pub reg_written: EffectBitset,
    /// 本帧是否从入帧起即追踪寄存器写入有效性（用于区分启动即调试 vs 中途热附加）。
    pub reg_written_tracked: bool,
    /// 独立宿主下的帧私有有状态流控 / Timeline 状态槽（按需懒分配）。
    pub flow_states: Vec<Option<FlowNodeState>>,
    /// 同帧并发延迟分支优先队列。
    pub delayed_paths: BinaryHeap<Reverse<VmDelayedPath>>,
    /// 无时钟宿主下的单调延迟基准时钟。
    pub delay_clock: Duration,
    /// 本帧是否处于 Function 上下文（禁止挂起与异步任务）。
    pub is_function: bool,
    /// 本帧是否处于 Pure 上下文（禁止副作用与调用不纯函数）。
    pub is_pure_context: bool,
    /// 本帧是否作为纯数据调用压入（用于 `host_epoch` 变更时截断回退）。
    pub is_pure_call: bool,
    /// 本帧是否为 `ForEach` 循环体帧。
    pub is_foreach_body: bool,
    /// 同步调用返回后结果写入调用方寄存器的描述索引（根帧或 `ForEach` 体为 `None`）。
    pub caller_call_desc: Option<u16>,
}

impl VmFrame {
    #[inline]
    pub(super) fn ensure_frame_id(&self) -> FrameId {
        *self.id.get_or_init(|| SystemIdGenerator.generate())
    }

    #[inline]
    pub(super) fn mark_effect_ready(&mut self, slot: u16) {
        self.effect_bits.mark_ready(slot);
    }

    #[inline]
    pub(super) fn unmark_effect_ready(&mut self, slot: u16) {
        self.effect_bits.unmark_ready(slot);
    }

    #[inline]
    pub(super) fn is_effect_ready(&self, slot: u16) -> bool {
        self.effect_bits.is_ready(slot)
    }
}

/// 独立高速寄存器字节码执行状态（可由 `ProgramInvocation` 直接驱动）。
pub(crate) struct FastVm {
    pub(super) prepared: Arc<PreparedProgram>,
    pub(super) module: Arc<BytecodeModule>,
    pub(super) scope: InvocationScope,
    pub(super) limits: ExecutionLimits,
    pub(super) budget: RunBudget,
    pub(super) frames: Vec<VmFrame>,
    pub(super) value_stack: Vec<VmVal>,
    pub(super) cont_stack: Vec<VmCont>,
    /// 续体栈已向统一 `budget.retain` 缴纳的高水位字节数（防止续体栈独享独立内存池）。
    pub(super) cont_charged_bytes: usize,
    pub(super) state: InvocationState,
    pub(super) host_epoch: Option<u64>,
    pub(super) last_source: Option<SourceLocation>,
    pub(super) synchronous: bool,
    pub(super) public_synchronous: bool,
    pub(super) stepped: bool,
    /// 当单次 `slice_steps` 小于基本块步数权重时暂存未缴清的预扣余量（未执行，epoch 回滚时可清零）。
    pub(super) step_debt: u32,
    /// 已执行完成的动态操作欠款（兼容遗留结算出口），epoch 回滚时不得清零。
    pub(super) executed_step_debt: u32,
    /// 本次 `step()` 内动态指令（如 `EvalMathExpr`）通过真实分批租借直接消耗的额外步数。
    pub(super) extra_steps_this_step: u32,
    /// 根帧初始化时保留的字节数（仅用于未步进前切换旧帧时退还，防止双重计费）。
    pub(super) initial_frame_bytes: usize,
    pub(super) pending_suspend: Option<PendingSuspend>,
    pub(super) library_error: Option<LibraryCallError>,
    pub(super) suspended_library: Option<Arc<CompiledLibraryCall>>,
    pub(super) emitted_messages: usize,
    /// 是否处于调试/轨迹追踪模式（仅在运行中附加调试器后置位，`exec_fast` 永不分支）。
    pub(super) debug_tracking: bool,
    /// 调试模式下最近一次外部副作用调用的标识（供 `AwaitInstall` 宿主页签校验）。
    pub(super) last_effect_call: Option<crate::EffectCallId>,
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

        // 先完整校验与转换所有入口参数，通过后再向共享预算预留根帧内存，避免构造失败泄漏共享保留额度。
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

        let initial_frame_bytes = chunk.frame_retained_bytes.max(min_frame_bytes);
        budget.retain(initial_frame_bytes)?;

        let root_frame = VmFrame {
            id: std::sync::OnceLock::new(),
            chunk_idx,
            base: 0,
            pc: 0,
            cont_base: 0,
            ordinal: 0,
            debug_ordinal: 0,
            local_epoch: 0,
            trace_visit: None,
            debug_point_cursor: None,
            effect_bits: EffectBitset::default(),
            reg_written: EffectBitset::default(),
            reg_written_tracked: false,
            flow_states: Vec::new(),
            delayed_paths: BinaryHeap::new(),
            delay_clock: Duration::ZERO,
            is_function: chunk.is_function,
            is_pure_context: chunk.pure_context,
            is_pure_call: false,
            is_foreach_body: false,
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
            cont_charged_bytes: 0,
            state: InvocationState::Ready,
            host_epoch: None,
            last_source: None,
            synchronous: false,
            public_synchronous: false,
            stepped: false,
            step_debt: 0,
            executed_step_debt: 0,
            extra_steps_this_step: 0,
            initial_frame_bytes,
            pending_suspend: None,
            library_error: None,
            suspended_library: None,
            emitted_messages: 0,
            debug_tracking: false,
            last_effect_call: None,
        })
    }

    pub(crate) fn initial_frame_bytes(&self) -> usize {
        self.initial_frame_bytes
    }

    pub(crate) fn set_synchronous(&mut self, synchronous: bool) {
        self.synchronous = synchronous;
    }

    pub(crate) fn set_public_synchronous(&mut self, public_synchronous: bool) {
        self.public_synchronous = public_synchronous;
    }

    pub(crate) fn retained_bytes(&self) -> usize {
        self.limits
            .retained_bytes
            .saturating_sub(self.budget.remaining_bytes())
    }

    pub(crate) fn library_error(&self) -> Option<&LibraryCallError> {
        self.library_error.as_ref()
    }

    pub(crate) fn suspended_library_call(&self) -> Option<&Arc<CompiledLibraryCall>> {
        self.suspended_library.as_ref()
    }

    /// 供白盒单测校验指定节点输出槽位是否已就绪。
    #[cfg(test)]
    pub(crate) fn has_effect_output(&self, node_id: &str) -> bool {
        let Some(frame) = self.frames.last() else {
            return false;
        };
        let chunk = self.module.chunk(frame.chunk_idx);
        let slot = chunk
            .lib_calls
            .iter()
            .find(|d| d.node_id == node_id)
            .map(|d| d.effect_slot)
            .or_else(|| {
                chunk
                    .host_ops
                    .iter()
                    .find(|d| d.node_id == node_id)
                    .map(|d| d.effect_slot)
            })
            .or_else(|| {
                chunk
                    .messages
                    .iter()
                    .find(|d| d.node_id == node_id)
                    .map(|d| d.effect_slot)
            });
        slot.is_some_and(|s| s != u16::MAX && frame.is_effect_ready(s))
    }

    /// 供挂起态附加调试暂停时读取当前挂起帧的调试元数据。
    pub(crate) fn suspended_debug_meta(
        &mut self,
    ) -> Option<(FrameId, blueprint_definition::GraphId, String, u64)> {
        let node_id = self.pending_suspend.as_ref()?.node_id().to_owned();
        let frame = self.frames.last_mut()?;
        let fid = frame.ensure_frame_id();
        let graph_id = self.module.chunk(frame.chunk_idx).graph_id;
        let ordinal = frame.ordinal;
        Some((fid, graph_id, node_id, ordinal))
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
        // 显式取消进入终态时同步结算全部残留已执行欠款，杜绝终态漏记。
        let _ = self.settle_executed_debt_on_terminal();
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
                self.state = if self.budget.is_cancelled() {
                    InvocationState::Cancelled
                } else {
                    InvocationState::Faulted(err)
                };
                let settled = self.settle_executed_debt_on_terminal();
                return StepResult {
                    state: self.state.clone(),
                    steps_consumed: settled,
                };
            }
        };

        self.stepped = true;
        self.extra_steps_this_step = 0;
        self.state = InvocationState::Ready;
        let mut remaining = leased;

        // 优先清偿已执行动态操作欠款与上一次小切片遗留的基本块步数欠款，保证 `slice_steps = 1` 也能稳定推进。
        if self.executed_step_debt > 0 || self.step_debt > 0 {
            let pay_exec = remaining.min(self.executed_step_debt);
            remaining -= pay_exec;
            self.executed_step_debt -= pay_exec;
            let pay_block = remaining.min(self.step_debt);
            remaining -= pay_block;
            self.step_debt -= pay_block;
            if self.executed_step_debt > 0 || self.step_debt > 0 {
                let mut consumed = leased.saturating_sub(remaining);
                self.budget.refund_steps(remaining);
                if self.budget.remaining_steps() == 0 {
                    self.populate_fault_source();
                    self.state = InvocationState::Faulted("execution step budget exhausted".into());
                    consumed = consumed.saturating_add(self.settle_executed_debt_on_terminal());
                } else {
                    self.state = InvocationState::Yielded;
                }
                return StepResult {
                    state: self.state.clone(),
                    steps_consumed: consumed,
                };
            }
        }

        let result = self.run_loop::<false>(host, &mut remaining);
        let mut consumed = leased
            .saturating_sub(remaining)
            .saturating_add(std::mem::take(&mut self.extra_steps_this_step));
        self.budget.refund_steps(remaining);

        if let Err(err) = result {
            self.populate_fault_source();
            self.state = if self.budget.is_cancelled() {
                InvocationState::Cancelled
            } else {
                InvocationState::Faulted(err)
            };
        } else if matches!(self.state, InvocationState::Ready) {
            self.state = InvocationState::Yielded;
        }
        // 进入终态（Faulted / Cancelled / Completed）时强制结算已执行的动态超额步数，防止故障终态永久漏计。
        if self.is_terminal() && self.executed_step_debt > 0 {
            let settled = self.settle_executed_debt_on_terminal();
            consumed = consumed.saturating_add(settled);
        }

        StepResult {
            state: self.state.clone(),
            steps_consumed: consumed,
        }
    }

    /// 在终态强制将 `executed_step_debt` 结算入全局 `budget`，返回实际结算的步数。
    pub(super) fn settle_executed_debt_on_terminal(&mut self) -> u32 {
        let debt = std::mem::take(&mut self.executed_step_debt);
        if debt == 0 {
            return 0;
        }
        self.budget.consume_steps_best_effort(debt)
    }

    /// 当 `host_epoch` 变更时，将当前尚未提交的纯求值（含纯子函数帧）回退至序言起点。
    pub(super) fn rollback_provisional_pure(&mut self) {
        let mut rolled_back = false;
        if let Some(first_pure) = self.frames.iter().position(|f| f.is_pure_call) {
            let cont_base = self.frames[first_pure].cont_base;
            let base = self.frames[first_pure].base;
            self.frames.truncate(first_pure);
            self.cont_stack.truncate(cont_base);
            self.value_stack.truncate(base);
            rolled_back = true;
        }
        if let Some(frame) = self.frames.last_mut() {
            let chunk = self.module.chunk(frame.chunk_idx);
            if let Some(start_pc) = chunk.demand_region_start(frame.pc) {
                frame.pc = start_pc;
                // 回退纯求值序言时同步清除临时寄存器的调试已写标记，防止监视面板读到回退前旧值报 Cached。
                if frame.reg_written_tracked {
                    let persistent_end = chunk.local_base as usize + chunk.local_defaults.len();
                    for r in persistent_end..(chunk.reg_count as usize) {
                        frame.reg_written.unmark_ready(r as u16);
                    }
                }
                rolled_back = true;
            }
        }
        if rolled_back {
            self.step_debt = 0;
        }
    }

    /// 统一向 `self.budget.retain` 缴纳续体栈高水位增量，确保续体与帧共享同一 `retained_bytes` 总账。
    #[inline]
    pub(super) fn push_cont_checked(&mut self, cont: VmCont) -> Result<(), String> {
        push_cont_with_budget(
            &mut self.cont_stack,
            &mut self.cont_charged_bytes,
            &self.budget,
            cont,
        )
    }

    /// 仅在报错时查冷表还原 `SourceLocation`。
    pub(super) fn populate_fault_source(&mut self) {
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
    pub(super) fn run_loop<const SINGLE_STEP: bool>(
        &mut self,
        host: &mut dyn Host,
        remaining: &mut u32,
    ) -> Result<(), String> {
        // 缓存当前帧高频变量到 CPU 寄存器，仅在跨帧切换（CallFn / Return）时刷新。
        let mut frame_idx = self.frames.len() - 1;
        let mut chunk_idx = self.frames[frame_idx].chunk_idx;
        let mut base = self.frames[frame_idx].base;
        let mut pc = self.frames[frame_idx].pc as usize;

        let res: Result<(), String> = (|| {
        loop {
            let chunk: &CompiledChunk = self.module.chunk(chunk_idx);
            let Some(&instr) = chunk.code.get(pc) else {
                // 到达字节码末尾按隐式结束处理。
                self.frames[frame_idx].pc = pc as u32;
                if self.handle_end_branch(
                    host,
                    frame_idx,
                    &mut chunk_idx,
                    &mut base,
                    &mut pc,
                    true,
                    remaining,
                )? {
                    return Ok(());
                }
                frame_idx = self.frames.len() - 1;
                if SINGLE_STEP {
                    self.frames[frame_idx].pc = pc as u32;
                    return Ok(());
                }
                continue;
            };
            let exec_frame_idx = frame_idx;
            let exec_chunk_idx = chunk_idx;
            pc += 1;

            match instr.op {
                Opcode::ChargeBlock => {
                    // 在基本块与循环回边周期性响应取消与宿主安全点，避免大 slice_steps 下迟迟无法中断。
                    if self.budget.is_cancelled() {
                        // populate_fault_source() 会执行 `frame.pc.saturating_sub(1)`，
                        // 此处保留已自增后的 `pc` 才能准确命中当前 ChargeBlock 所属节点。
                        return Err("execution cancelled".into());
                    }
                    if host.safe_point_required() {
                        self.frames[frame_idx].pc = (pc - 1) as u32;
                        self.state = InvocationState::Yielded;
                        return Ok(());
                    }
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
                    self.frames[frame_idx].local_epoch =
                        self.frames[frame_idx].local_epoch.saturating_add(1);
                }

                Opcode::CastI64ToF64 => {
                    let v = self.value_stack[base + instr.b as usize]
                        .as_f64()
                        .ok_or("runtime value conversion is incompatible")?;
                    self.value_stack[base + instr.a as usize] = VmVal::Float(v);
                }

                Opcode::CastF64ToI64 => {
                    let v = cast_vm_val_to_i64(&self.value_stack[base + instr.b as usize])?;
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
                    let explicit = instr.flags != 0;
                    if !explicit {
                        let actual = src.value_type();
                        if !target.can_cast_from(&actual) {
                            return Err(format!("runtime value type {actual:?} is not {target:?}"));
                        }
                    }
                    let converted = src.cast_to(target).ok_or(if explicit {
                        "conversion is incompatible"
                    } else {
                        "runtime value conversion is incompatible"
                    })?;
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
                    let res = match decode_compare_mode(instr.flags)
                        .ok_or("invalid compare mode")?
                    {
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
                    // `flags != 0` 来自 MathExpression 需即时拦截非有限值；普通 Add 节点与旧引擎对齐允许先产出 IEEE 浮点。
                    if instr.flags != 0 && !v.is_finite() {
                        return Err("数学表达式产生非有限数值（NaN 或无穷大）".into());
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
                    if instr.flags != 0 && !v.is_finite() {
                        return Err("数学表达式产生非有限数值（NaN 或无穷大）".into());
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
                    let mode = decode_compare_mode(instr.flags)
                        .ok_or("invalid compare mode")?;
                    let res = match mode {
                        CompareMode::Equal => a == b,
                        CompareMode::NotEqual => a != b,
                        _ => {
                            if !a.is_finite() || !b.is_finite() {
                                return Err(
                                    "Compare order expects finite compatible numbers".into()
                                );
                            }
                            match mode {
                                CompareMode::Less => a < b,
                                CompareMode::LessEqual => a <= b,
                                CompareMode::Greater => a > b,
                                CompareMode::GreaterEqual => a >= b,
                                _ => unreachable!(),
                            }
                        }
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
                    // 通过小批量真实 `lease_steps(32)` 先租借后执行，严禁仅凭 `remaining_steps()` 快照赊账，
                    // 彻底杜绝共享 `RunBudget` 超卖与取消/故障终态漏结算；求值完成后立即退还末批未用步数。
                    const EVAL_LEASE_BATCH: u32 = 32;
                    let mut extra_leased = 0u32;
                    let mut extra_used = 0u32;
                    let mut total_eval_steps = 0u32;
                    let eval_res = desc.expr.eval_with_values(&inputs, || {
                        // 每 64 步轮询一次取消状态，确保大表达式也能及时响应外部取消。
                        if total_eval_steps & 63 == 0 && self.budget.is_cancelled() {
                            return Err("execution cancelled".into());
                        }
                        total_eval_steps = total_eval_steps.saturating_add(1);
                        if *remaining > 0 {
                            *remaining -= 1;
                            Ok(())
                        } else {
                            if extra_leased == 0 {
                                extra_leased = self.budget.lease_steps(EVAL_LEASE_BATCH)?;
                            }
                            extra_leased -= 1;
                            extra_used = extra_used.saturating_add(1);
                            Ok(())
                        }
                    });
                    if extra_leased > 0 {
                        self.budget.refund_steps(extra_leased);
                    }
                    if extra_used > 0 {
                        self.extra_steps_this_step =
                            self.extra_steps_this_step.saturating_add(extra_used);
                    }
                    let result = eval_res?;
                    self.value_stack[base + instr.a as usize] = match result {
                        blueprint_definition::MathValue::Number(v) => VmVal::Float(v),
                        blueprint_definition::MathValue::Boolean(b) => VmVal::Bool(b),
                        blueprint_definition::MathValue::Vector(v) => VmVal::vector(v),
                    };
                    if extra_used > 0 {
                        self.frames[frame_idx].pc = pc as u32;
                        self.state = InvocationState::Yielded;
                        return Ok(());
                    }
                }

                // ---- 泛化算术兜底 ----
                Opcode::AddAny => {
                    let lhs = &self.value_stack[base + instr.b as usize];
                    let rhs = &self.value_stack[base + instr.c as usize];
                    let out = if let (Some(a), Some(b)) = (lhs.as_i64(), rhs.as_i64()) {
                        VmVal::Int(a.checked_add(b).ok_or("integer addition overflow")?)
                    } else if let (Some(a), Some(b)) = (lhs.as_f64(), rhs.as_f64()) {
                        // 与 `AddF64(flags=0)` 及旧引擎普通 Add 节点对齐，允许产出 IEEE 浮点。
                        VmVal::Float(a + b)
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
                        // 与 `MulF64(flags=0)` 及旧引擎普通 Multiply 节点对齐，允许产出 IEEE 浮点。
                        VmVal::Float(a * b)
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
                            (Some(a), Some(b)) if a.is_finite() && b.is_finite() => {
                                a.partial_cmp(&b)
                            }
                            _ => None,
                        },
                    };
                    let eq = order.map_or_else(|| lhs == rhs, |o| o == std::cmp::Ordering::Equal);
                    let res = match decode_compare_mode(instr.flags)
                        .ok_or("invalid compare mode")?
                    {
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
                    let lhs = &self.value_stack[base + instr.b as usize];
                    let rhs = &self.value_stack[base + instr.c as usize];
                    let res = if let (Some(a), Some(b)) = (lhs.as_i64(), rhs.as_i64()) {
                        a < b
                    } else {
                        let a = lhs.as_f64().ok_or("Less expects numeric lhs")?;
                        let b = rhs.as_f64().ok_or("Less expects numeric rhs")?;
                        a < b
                    };
                    self.value_stack[base + instr.a as usize] = VmVal::Bool(res);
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
                    let max_bytes = self.limits.value_bytes.min(MAX_VALUE_BYTES);
                    let tpl = self.value_stack[base + desc.template_reg as usize].to_string_lossy();
                    check_value_size(tpl.len())?;
                    // 按模板占位符惰性物化并缓存参数字符串，避免模板未引用的大字符串被提前全量克隆。
                    let formatted = format_text_fast(
                        &tpl,
                        &desc.arg_regs,
                        &self.value_stack[base..],
                        max_bytes,
                    )?;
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
                        push_cont_with_budget(
                            &mut self.cont_stack,
                            &mut self.cont_charged_bytes,
                            &self.budget,
                            VmCont::Jump(next_pc),
                        )?;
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
                        push_cont_with_budget(
                            &mut self.cont_stack,
                            &mut self.cont_charged_bytes,
                            &self.budget,
                            VmCont::For {
                                loop_id: desc.loop_id,
                                cur: first,
                                last,
                                eff_reg: desc.index_reg,
                                body_pc: desc.body_pc,
                                completed_pc: desc.completed_pc,
                                broken: false,
                            },
                        )?;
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
                        push_cont_with_budget(
                            &mut self.cont_stack,
                            &mut self.cont_charged_bytes,
                            &self.budget,
                            VmCont::While { head_pc },
                        )?;
                    }
                }

                Opcode::EndBranch => {
                    self.frames[frame_idx].pc = pc as u32;
                    let allow_void = instr.flags != 0;
                    if self.handle_end_branch(
                        host,
                        frame_idx,
                        &mut chunk_idx,
                        &mut base,
                        &mut pc,
                        allow_void,
                        remaining,
                    )? {
                        return Ok(());
                    }
                    frame_idx = self.frames.len() - 1;
                }

                Opcode::Yield => {
                    self.frames[frame_idx].pc = pc as u32;
                    self.check_sync_async_allowed(false)?;
                    self.state = InvocationState::Yielded;
                    return Ok(());
                }

                // ---- 函数调用与任务调用 ----
                Opcode::CallFn | Opcode::CallTask => {
                    let is_task = instr.op == Opcode::CallTask;
                    if is_task {
                        self.frames[frame_idx].pc = pc as u32;
                        self.check_sync_async_allowed(false)?;
                        if self.frames[frame_idx].is_function {
                            return Err("function cannot call a suspending task".into());
                        }
                    }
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

                    for (slot, &arg_reg) in desc.arg_regs.iter().enumerate() {
                        let val = self.value_stack[base + arg_reg as usize].clone();
                        self.value_stack[new_base + slot] = val;
                    }
                    let local_base = new_base + callee.local_base as usize;
                    for (i, default_val) in callee.local_defaults.iter().enumerate() {
                        self.value_stack[local_base + i] = default_val.clone();
                    }

                    let mut callee_written = EffectBitset::default();
                    let track_written = self.debug_tracking;
                    if track_written {
                        for slot in 0..callee.inputs.len() {
                            callee_written.mark_ready(slot as u16);
                        }
                        for i in 0..callee.local_defaults.len() {
                            callee_written.mark_ready(callee.local_base + i as u16);
                        }
                    }

                    let parent_is_fn = self.frames[frame_idx].is_function;
                    let parent_pure = self.frames[frame_idx].is_pure_context;
                    let cont_base = self.cont_stack.len();
                    self.frames.push(VmFrame {
                        id: std::sync::OnceLock::new(),
                        chunk_idx: callee_idx,
                        base: new_base,
                        pc: 0,
                        cont_base,
                        ordinal: 0,
                        debug_ordinal: 0,
                        local_epoch: 0,
                        trace_visit: None,
                        debug_point_cursor: None,
                        effect_bits: EffectBitset::default(),
                        reg_written: callee_written,
                        reg_written_tracked: track_written,
                        flow_states: Vec::new(),
                        delayed_paths: BinaryHeap::new(),
                        delay_clock: Duration::ZERO,
                        is_function: (!is_task && callee.is_function) || parent_is_fn,
                        is_pure_context: callee.pure_context || parent_pure,
                        is_pure_call: desc.pure_call,
                        is_foreach_body: false,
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
                    let popped = self.frames.pop().ok_or("missing active frame on return")?;
                    self.cont_stack.truncate(popped.cont_base);

                    if let Some(caller) = self.frames.last_mut() {
                        let caller_chunk_idx = caller.chunk_idx;
                        let caller_base = caller.base;
                        let caller_pc = caller.pc as usize;
                        if !popped.is_foreach_body
                            && let Some(desc_idx) = popped.caller_call_desc
                        {
                            let caller_chunk = self.module.chunk(caller_chunk_idx);
                            let call_desc = &caller_chunk.fn_calls[desc_idx as usize];
                            for (i, &dst_reg) in call_desc.dst_regs.iter().enumerate() {
                                let val = if i < ret_count {
                                    std::mem::replace(
                                        &mut self.value_stack[ret_base + i],
                                        VmVal::None,
                                    )
                                } else {
                                    VmVal::None
                                };
                                self.value_stack[caller_base + dst_reg as usize] = val;
                                if SINGLE_STEP && caller.reg_written_tracked {
                                    caller.reg_written.mark_ready(dst_reg);
                                }
                            }
                        }
                        self.value_stack.truncate(popped.base);
                        frame_idx = self.frames.len() - 1;
                        chunk_idx = caller_chunk_idx;
                        base = caller_base;
                        pc = caller_pc;
                        // 纯函数子调用返回时若本切片步数已用尽，立即让出以便外部 epoch 变化能在提交前生效。
                        if popped.is_pure_call && *remaining == 0 {
                            self.state = InvocationState::Yielded;
                            return Ok(());
                        }
                    } else {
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
                    if !matches!(
                        raw,
                        Value::Int(_) | Value::Float(_) | Value::Bool(_) | Value::None
                    ) {
                        self.budget.process_value(&raw)?;
                    }
                    let raw = if matches!(raw, Value::Array(_) | Value::Struct(_) | Value::Enum(_))
                    {
                        self.canonical_owned_values(std::slice::from_ref(&desc.ty), vec![raw])?
                            .pop()
                            .ok_or("canonicalized variable value missing")?
                    } else {
                        raw
                    };
                    let vm_val = cast_value_in(&raw, &desc.ty, self.limits.value_bytes)?;
                    self.value_stack[base + instr.a as usize] = vm_val;
                }

                Opcode::SetVar => {
                    let desc = &chunk.vars[instr.b as usize];
                    let val = self.value_stack[base + instr.a as usize].clone();
                    let public_val = val.to_value_cloned();
                    if !val.is_inline() {
                        self.budget.retain(val.byte_size())?;
                    }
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
                        return Err(
                            "effect must execute through flow before its data output is read"
                                .into(),
                        );
                    }
                }

                Opcode::Trap => {
                    self.frames[frame_idx].pc = pc as u32;
                    let msg = chunk.traps[instr.a as usize].clone();
                    return Err(msg);
                }

                // ---- M2 扩展指令分发 ----
                Opcode::CheckSyncAsync => {
                    self.frames[frame_idx].pc = pc as u32;
                    self.check_sync_async_allowed(instr.flags != 0)?;
                }

                Opcode::LoadTypedConst => {
                    self.frames[frame_idx].pc = pc as u32;
                    let module = self.module.clone();
                    self.exec_load_typed_const(
                        module.chunk(chunk_idx),
                        base,
                        instr.a,
                        instr.b,
                        instr.c,
                    )?;
                }

                Opcode::StatefulFlow => {
                    self.frames[frame_idx].pc = pc as u32;
                    match self.exec_stateful_flow(
                        host,
                        frame_idx,
                        chunk_idx,
                        base,
                        instr.a,
                        instr.flags,
                    )? {
                        M2Flow::Jump(target) => pc = target,
                        M2Flow::Continue => {}
                        M2Flow::EndBranch => {
                            if self.handle_end_branch(
                                host,
                                frame_idx,
                                &mut chunk_idx,
                                &mut base,
                                &mut pc,
                                true,
                                remaining,
                            )? {
                                return Ok(());
                            }
                            frame_idx = self.frames.len() - 1;
                        }
                        M2Flow::SuspendOrYield => return Ok(()),
                        M2Flow::FramePushed => {
                            frame_idx = self.frames.len() - 1;
                            chunk_idx = self.frames[frame_idx].chunk_idx;
                            base = self.frames[frame_idx].base;
                            pc = self.frames[frame_idx].pc as usize;
                        }
                    }
                }

                Opcode::Delay => {
                    self.frames[frame_idx].pc = pc as u32;
                    match self.exec_delay(host, frame_idx, chunk_idx, base, instr.a, instr.b)? {
                        M2Flow::Jump(target) => pc = target,
                        M2Flow::EndBranch => {
                            if self.handle_end_branch(
                                host,
                                frame_idx,
                                &mut chunk_idx,
                                &mut base,
                                &mut pc,
                                true,
                                remaining,
                            )? {
                                return Ok(());
                            }
                            frame_idx = self.frames.len() - 1;
                        }
                        M2Flow::SuspendOrYield => return Ok(()),
                        M2Flow::Continue | M2Flow::FramePushed => {}
                    }
                }

                Opcode::TimelineOp => {
                    self.frames[frame_idx].pc = pc as u32;
                    match self.exec_timeline_op(
                        host,
                        frame_idx,
                        chunk_idx,
                        base,
                        instr.a,
                        instr.flags,
                        instr.b,
                    )? {
                        M2Flow::Jump(target) => pc = target,
                        M2Flow::EndBranch => {
                            if self.handle_end_branch(
                                host,
                                frame_idx,
                                &mut chunk_idx,
                                &mut base,
                                &mut pc,
                                true,
                                remaining,
                            )? {
                                return Ok(());
                            }
                            frame_idx = self.frames.len() - 1;
                        }
                        M2Flow::SuspendOrYield => return Ok(()),
                        M2Flow::Continue | M2Flow::FramePushed => {}
                    }
                }

                Opcode::SelfVal => {
                    let v = host.self_value(&self.scope)?;
                    self.value_stack[base + instr.a as usize] = VmVal::from_value(v);
                }

                Opcode::OwnerVal => {
                    let v = host.owner_value(&self.scope)?;
                    self.value_stack[base + instr.a as usize] = VmVal::from_value(v);
                }

                Opcode::GetBinding => {
                    let desc = &chunk.bindings[instr.b as usize];
                    let raw = host.binding_get(&self.scope, desc.binding)?;
                    let vm_val = cast_value_in(&raw, &desc.ty, self.limits.value_bytes)?;
                    self.value_stack[base + instr.a as usize] = vm_val;
                }

                Opcode::HostOp => {
                    self.frames[frame_idx].pc = pc as u32;
                    let as_exec = instr.flags != 0;
                    match self.exec_host_op(host, frame_idx, chunk_idx, base, instr.a, as_exec)? {
                        M2Flow::Jump(target) => pc = target,
                        M2Flow::Continue => {
                            // 纯求值查询已完成并写入输出寄存器，若在切片边界让出须先补标调试写入位再返回。
                            if !as_exec && *remaining == 0 {
                                if SINGLE_STEP
                                    && let Some(frame) = self.frames.get_mut(exec_frame_idx)
                                    && frame.reg_written_tracked
                                    && frame.chunk_idx == exec_chunk_idx
                                {
                                    mark_instr_written_regs(
                                        &mut frame.reg_written,
                                        self.module.chunk(exec_chunk_idx),
                                        instr,
                                    );
                                }
                                self.state = InvocationState::Yielded;
                                return Ok(());
                            }
                        }
                        M2Flow::SuspendOrYield => return Ok(()),
                        M2Flow::EndBranch | M2Flow::FramePushed => {}
                    }
                }

                Opcode::EmitEvent => {
                    self.frames[frame_idx].pc = pc as u32;
                    self.exec_event_op(host, frame_idx, chunk_idx, base, instr.a, false)?;
                }

                Opcode::WaitEvent => {
                    self.frames[frame_idx].pc = pc as u32;
                    if matches!(
                        self.exec_event_op(host, frame_idx, chunk_idx, base, instr.a, true)?,
                        M2Flow::SuspendOrYield
                    ) {
                        return Ok(());
                    }
                }

                Opcode::EmitMessage => {
                    self.frames[frame_idx].pc = pc as u32;
                    self.exec_emit_message(host, frame_idx, chunk_idx, base, instr.a)?;
                }

                Opcode::CollectionOp => {
                    self.frames[frame_idx].pc = pc as u32;
                    self.exec_collection_op(chunk_idx, base, instr.a, instr.b, remaining)?;
                    if self.step_debt > 0 {
                        if SINGLE_STEP
                            && let Some(frame) = self.frames.get_mut(exec_frame_idx)
                            && frame.reg_written_tracked
                            && frame.chunk_idx == exec_chunk_idx
                        {
                            mark_instr_written_regs(
                                &mut frame.reg_written,
                                self.module.chunk(exec_chunk_idx),
                                instr,
                            );
                        }
                        self.state = InvocationState::Yielded;
                        return Ok(());
                    }
                }

                Opcode::ForEachEnter => {
                    self.frames[frame_idx].pc = pc as u32;
                    match self.exec_foreach_enter(frame_idx, chunk_idx, base, instr.a, remaining)? {
                        M2Flow::Jump(target) => pc = target,
                        M2Flow::FramePushed => {
                            frame_idx = self.frames.len() - 1;
                            chunk_idx = self.frames[frame_idx].chunk_idx;
                            base = self.frames[frame_idx].base;
                            pc = self.frames[frame_idx].pc as usize;
                        }
                        M2Flow::SuspendOrYield => return Ok(()),
                        _ => {}
                    }
                }

                Opcode::PublicGetProp => {
                    self.frames[frame_idx].pc = pc as u32;
                    self.exec_public_get_prop(host, frame_idx, chunk_idx, base, instr.a, instr.b)?;
                }

                Opcode::PublicSubscribe => {
                    self.frames[frame_idx].pc = pc as u32;
                    self.exec_public_subscribe(host, frame_idx, chunk_idx, base, instr.a)?;
                }

                Opcode::PublicCall => {
                    self.frames[frame_idx].pc = pc as u32;
                    if matches!(
                        self.exec_public_call(host, frame_idx, chunk_idx, base, instr.a)?,
                        M2Flow::SuspendOrYield
                    ) {
                        return Ok(());
                    }
                }

                Opcode::LibraryCall => {
                    self.frames[frame_idx].pc = pc as u32;
                    let as_exec = instr.flags != 0;
                    match self.exec_library_call(
                        host, frame_idx, chunk_idx, base, instr.a, as_exec, remaining,
                    )? {
                        M2Flow::Jump(target) => pc = target,
                        M2Flow::Continue => {
                            // 纯求值外部库查询已完成写入，切片边界让出前补标调试写入位再返回。
                            if !as_exec && *remaining == 0 {
                                if SINGLE_STEP
                                    && let Some(frame) = self.frames.get_mut(exec_frame_idx)
                                    && frame.reg_written_tracked
                                    && frame.chunk_idx == exec_chunk_idx
                                {
                                    mark_instr_written_regs(
                                        &mut frame.reg_written,
                                        self.module.chunk(exec_chunk_idx),
                                        instr,
                                    );
                                }
                                self.state = InvocationState::Yielded;
                                return Ok(());
                            }
                        }
                        M2Flow::SuspendOrYield => return Ok(()),
                        M2Flow::EndBranch | M2Flow::FramePushed => {}
                    }
                }
            }
            if SINGLE_STEP {
                // 使用指令执行前的原始 `(exec_frame_idx, exec_chunk_idx)` 标记写入位，
                // 防止切帧后误拿新帧的 chunk 描述符解释旧指令。
                if let Some(orig_frame) = self.frames.get_mut(exec_frame_idx)
                    && orig_frame.reg_written_tracked
                    && orig_frame.chunk_idx == exec_chunk_idx
                {
                    mark_instr_written_regs(
                        &mut orig_frame.reg_written,
                        self.module.chunk(exec_chunk_idx),
                        instr,
                    );
                }
                if let Some(frame) = self.frames.get_mut(frame_idx) {
                    frame.pc = pc as u32;
                }
                return Ok(());
            }
        }
        })();
        if res.is_err()
            && let Some(frame) = self.frames.get_mut(frame_idx)
        {
            frame.pc = pc as u32;
        }
        res
    }

    /// 处理支路结束：优先弹出本帧续体，再检查延迟队列，最后完成当前帧。返回 `true` 表示整个调用已完成或挂起。
    #[allow(clippy::too_many_arguments)]
    fn handle_end_branch(
        &mut self,
        host: &mut dyn Host,
        frame_idx: usize,
        chunk_idx: &mut u16,
        base: &mut usize,
        pc: &mut usize,
        allow_implicit_void: bool,
        remaining: &mut u32,
    ) -> Result<bool, String> {
        loop {
            let cont_base = self.frames[frame_idx].cont_base;
            while self.cont_stack.len() > cont_base {
                let Some(cont) = self.cont_stack.pop() else {
                    break;
                };
                match cont {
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
                        cur,
                        last,
                        eff_reg,
                        body_pc,
                        completed_pc,
                        broken,
                    } => {
                        if broken || cur >= last {
                            *pc = completed_pc as usize;
                            return Ok(false);
                        }
                        // 每次 For 续体迭代推进均受取消、安全点与切片步数约束，防止空循环体大区间卡死。
                        if self.budget.is_cancelled() {
                            return Err("execution cancelled".into());
                        }
                        if host.safe_point_required() || *remaining == 0 {
                            self.cont_stack.push(VmCont::For {
                                loop_id,
                                cur,
                                last,
                                eff_reg,
                                body_pc,
                                completed_pc,
                                broken,
                            });
                            if !host.safe_point_required() && self.budget.remaining_steps() == 0 {
                                return Err("execution step budget exhausted".into());
                            }
                            self.frames[frame_idx].pc =
                                self.module.chunk(*chunk_idx).code.len() as u32;
                            self.state = InvocationState::Yielded;
                            return Ok(true);
                        }
                        *remaining -= 1;
                        let next_i = cur.checked_add(1).ok_or("integer addition overflow")?;
                        self.value_stack[*base + eff_reg as usize] = VmVal::Int(next_i);
                        self.cont_stack.push(VmCont::For {
                            loop_id,
                            cur: next_i,
                            last,
                            eff_reg,
                            body_pc,
                            completed_pc,
                            broken: false,
                        });
                        *pc = body_pc as usize;
                        return Ok(false);
                    }
                    VmCont::TimelineWait {
                        desc_idx,
                        generation,
                        sample_at,
                        phase,
                    } => {
                        if self.budget.is_cancelled() {
                            return Err("execution cancelled".into());
                        }
                        if host.safe_point_required() {
                            self.cont_stack.push(VmCont::TimelineWait {
                                desc_idx,
                                generation,
                                sample_at,
                                phase,
                            });
                            self.frames[frame_idx].pc =
                                self.module.chunk(*chunk_idx).code.len() as u32;
                            self.state = InvocationState::Yielded;
                            return Ok(true);
                        }
                        if let Some(next) = self.advance_timeline_wait(
                            host, frame_idx, *chunk_idx, desc_idx, generation, sample_at, phase,
                        )? {
                            *pc = next;
                            return Ok(false);
                        }
                    }
                    VmCont::TimelineAdvance {
                        desc_idx,
                        generation,
                        sample_at,
                        step,
                    } => {
                        if self.budget.is_cancelled() {
                            return Err("execution cancelled".into());
                        }
                        // 推进一次 Timeline 采样受安全点与 1 步预算约束，防止 backlog 在小切片内越界推进。
                        if host.safe_point_required() || *remaining == 0 {
                            self.cont_stack.push(VmCont::TimelineAdvance {
                                desc_idx,
                                generation,
                                sample_at,
                                step,
                            });
                            if !host.safe_point_required() && self.budget.remaining_steps() == 0 {
                                return Err("execution step budget exhausted".into());
                            }
                            self.frames[frame_idx].pc =
                                self.module.chunk(*chunk_idx).code.len() as u32;
                            self.state = InvocationState::Yielded;
                            return Ok(true);
                        }
                        *remaining -= 1;
                        if let Some(next) = self.advance_timeline_step(
                            host, frame_idx, *chunk_idx, *base, desc_idx, generation, sample_at,
                            step,
                        )? {
                            *pc = next;
                            return Ok(false);
                        }
                    }
                    VmCont::ForEach {
                        array,
                        body_entry,
                        body_chunk,
                        next_index,
                        count_reg,
                        effect_slot,
                        completed_pc,
                    } => {
                        if self.budget.is_cancelled() {
                            return Err("execution cancelled".into());
                        }
                        // 每次迭代推进受安全点与 1 步预算约束，确保跨挂起不重置且严格受 ExecutionLimits.steps 约束。
                        if host.safe_point_required() || *remaining == 0 {
                            self.cont_stack.push(VmCont::ForEach {
                                array,
                                body_entry,
                                body_chunk,
                                next_index,
                                count_reg,
                                effect_slot,
                                completed_pc,
                            });
                            if !host.safe_point_required() && self.budget.remaining_steps() == 0 {
                                return Err("execution step budget exhausted".into());
                            }
                            self.frames[frame_idx].pc =
                                self.module.chunk(*chunk_idx).code.len() as u32;
                            self.state = InvocationState::Yielded;
                            return Ok(true);
                        }
                        *remaining -= 1;
                        if next_index < array.items().len() {
                            let item = array.items()[next_index].clone();
                            self.cont_stack.push(VmCont::ForEach {
                                array,
                                body_entry,
                                body_chunk,
                                next_index: next_index + 1,
                                count_reg,
                                effect_slot,
                                completed_pc,
                            });
                            let parent_resume_pc =
                                self.module.chunk(*chunk_idx).code.len() as u32;
                            self.frames[frame_idx].pc = parent_resume_pc;
                            self.push_foreach_body_frame(
                                frame_idx, body_entry, body_chunk, item, next_index,
                            )?;
                            let top = self.frames.last().ok_or("missing foreach body frame")?;
                            *chunk_idx = top.chunk_idx;
                            *base = top.base;
                            *pc = top.pc as usize;
                            return Ok(false);
                        }
                        // 遍历结束：写入 `count` 输出并同步调试写入位，随后跳转至 `completed_pc`。
                        if let Some(reg) = count_reg {
                            self.value_stack[*base + reg as usize] =
                                VmVal::Int(array.items().len() as i64);
                            if self.frames[frame_idx].reg_written_tracked {
                                self.frames[frame_idx].reg_written.mark_ready(reg);
                            }
                        }
                        self.frames[frame_idx].mark_effect_ready(effect_slot);
                        *pc = completed_pc as usize;
                        return Ok(false);
                    }
                }
            }

            // 本帧续体清空后，弹出最早到期的延迟路径（Delay / Timeline）。
            if self.budget.is_cancelled() {
                return Err("execution cancelled".into());
            }
            if host.safe_point_required() && !self.frames[frame_idx].delayed_paths.is_empty() {
                self.frames[frame_idx].pc = self.module.chunk(*chunk_idx).code.len() as u32;
                self.state = InvocationState::Yielded;
                return Ok(true);
            }
            if let Some(flow) = self.pop_delayed_path(host, frame_idx, *chunk_idx)? {
                match flow {
                    M2Flow::Jump(target) => {
                        *pc = target;
                        return Ok(false);
                    }
                    M2Flow::SuspendOrYield => return Ok(true),
                    M2Flow::EndBranch => continue,
                    _ => {}
                }
            }
            break;
        }

        if !allow_implicit_void || !self.module.chunk(*chunk_idx).outputs.is_empty() {
            return Err("execution frame ended without declared return output".into());
        }

        // 无输出帧隐式正常完成（ForEach 迭代体退出计费 1 步以保持严格帧退出预算对齐）。
        let popped = self.frames.pop().ok_or("missing active frame on return")?;
        self.cont_stack.truncate(popped.cont_base);
        if let Some(caller) = self.frames.last() {
            if popped.is_foreach_body {
                if *remaining > 0 {
                    *remaining -= 1;
                } else {
                    self.step_debt = self.step_debt.saturating_add(1);
                }
            }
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
pub(super) fn read_f64(val: &VmVal) -> Result<f64, String> {
    match val {
        VmVal::Float(f) => Ok(*f),
        VmVal::Int(i) => Ok(*i as f64),
        _ => Err("expected numeric operand".into()),
    }
}

#[inline]
pub(super) fn push_cont_with_budget(
    cont_stack: &mut Vec<VmCont>,
    charged_bytes: &mut usize,
    budget: &RunBudget,
    cont: VmCont,
) -> Result<(), String> {
    let needed = cont_stack
        .len()
        .saturating_add(1)
        .saturating_mul(std::mem::size_of::<VmCont>());
    if needed > *charged_bytes {
        let delta = needed - *charged_bytes;
        budget.retain(delta)?;
        *charged_bytes = needed;
    }
    cont_stack.push(cont);
    Ok(())
}

/// 仅在调试单步模式下记录当前指令写入的目标寄存器，用于区分“未求值”与“已缓存”，对 `exec_fast` 零开销。
fn mark_instr_written_regs(
    written: &mut EffectBitset,
    chunk: &CompiledChunk,
    instr: super::opcode::Instr,
) {
    match instr.op {
        Opcode::LoadConst
        | Opcode::LoadNone
        | Opcode::LoadBool
        | Opcode::LoadTypedConst
        | Opcode::Move
        | Opcode::Cast
        | Opcode::CastI64ToF64
        | Opcode::CastF64ToI64
        | Opcode::CastToBool
        | Opcode::SetLocal
        | Opcode::AddI64
        | Opcode::SubI64
        | Opcode::MulI64
        | Opcode::AddI64Imm
        | Opcode::CmpI64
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
        | Opcode::EvalMathExpr
        | Opcode::AddAny
        | Opcode::SubAny
        | Opcode::MulAny
        | Opcode::DivAny
        | Opcode::CmpAny
        | Opcode::EqualAny
        | Opcode::LessAny
        | Opcode::AppendStr
        | Opcode::FormatText
        | Opcode::GetVar
        | Opcode::SelfVal
        | Opcode::OwnerVal
        | Opcode::GetBinding
        | Opcode::CollectionOp
        | Opcode::PublicGetProp => {
            written.mark_ready(instr.a);
        }
        Opcode::SetVar => {
            if let Some(r) = chunk.vars[instr.b as usize].eff_reg {
                written.mark_ready(r);
            }
        }
        Opcode::EnterForCont => {
            written.mark_ready(chunk.for_conts[instr.a as usize].index_reg);
        }
        Opcode::StatefulFlow => {
            if let Some(r) = chunk.stateful_flows[instr.a as usize].out_reg {
                written.mark_ready(r);
            }
        }
        Opcode::TimelineOp => {
            let desc = &chunk.timelines[instr.a as usize];
            if let Some(r) = desc.direction_reg {
                written.mark_ready(r);
            }
            for &(_, r) in &desc.track_regs {
                written.mark_ready(r);
            }
        }
        Opcode::HostOp => {
            for &(_, r, _) in &chunk.host_ops[instr.a as usize].outputs {
                written.mark_ready(r);
            }
        }
        Opcode::EmitMessage => {
            if let Some(r) = chunk.messages[instr.a as usize].eff_reg {
                written.mark_ready(r);
            }
        }
        Opcode::LibraryCall => {
            let desc = &chunk.lib_calls[instr.a as usize];
            for &(_, r, _) in &desc.outputs {
                written.mark_ready(r);
            }
            for &(_, r) in &desc.error_outputs {
                written.mark_ready(r);
            }
        }
        _ => {}
    }
}

pub(super) fn cast_vm_val_to_i64(val: &VmVal) -> Result<i64, String> {
    match val {
        VmVal::Int(i) => Ok(*i),
        VmVal::Float(f) if f.is_finite() => Ok(*f as i64),
        VmVal::Bool(b) => Ok(i64::from(*b)),
        _ => Err("runtime value conversion is incompatible".into()),
    }
}

pub(super) fn cast_value_in(
    value: &Value,
    expected: &ValueType,
    limit: usize,
) -> Result<VmVal, String> {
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
pub(super) fn checked_f64(v: f64) -> Result<f64, String> {
    if v.is_finite() {
        Ok(v)
    } else {
        Err("数学表达式产生非有限数值（NaN 或无穷大）".into())
    }
}

pub(super) fn eval_math_unary(op: MathUnaryOp, x: f64) -> Result<f64, String> {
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

pub(super) fn eval_math_binary(op: MathBinaryOp, x: f64, y: f64) -> Result<f64, String> {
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

/// 精简文本格式化，与 `value_compute::format_text` 语义保持一致；
/// 按源寄存器去重并优先零复制借用字符串寄存器，严格限制非字符串物化临时缓存总额与输出 `max_bytes` 上限。
fn format_text_fast(
    template: &str,
    arg_regs: &[u16],
    frame_regs: &[VmVal],
    max_bytes: usize,
) -> Result<String, String> {
    let mut result = String::with_capacity(template.len().min(max_bytes));
    // 按源寄存器编号去重，避免多个占位符引用同一大字符串寄存器时重复物化放大临时内存。
    let mut cached_by_reg: std::collections::HashMap<u16, String> =
        std::collections::HashMap::new();
    let mut parsed_by_reg: std::collections::HashMap<u16, Option<f64>> =
        std::collections::HashMap::new();
    let mut temp_cache_bytes: usize = 0;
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
        if let Some(index) = tail[..digits]
            .parse::<usize>()
            .ok()
            .filter(|&i| i < arg_regs.len())
        {
            let src_reg = arg_regs[index];
            let val = &frame_regs[src_reg as usize];
            let replacement: &str = if let Some(borrowed) = val.as_str_ref() {
                check_value_size(borrowed.len())?;
                borrowed
            } else {
                if !cached_by_reg.contains_key(&src_reg) {
                    let s = val.to_string_lossy();
                    check_value_size(s.len())?;
                    temp_cache_bytes = temp_cache_bytes.saturating_add(s.len());
                    check_value_size(temp_cache_bytes)?;
                    if temp_cache_bytes > max_bytes {
                        return Err("execution value size budget exhausted".into());
                    }
                    cached_by_reg.insert(src_reg, s);
                }
                cached_by_reg.get(&src_reg).map(String::as_str).unwrap_or("")
            };
            push_checked(&mut result, &template[literal_start..start], max_bytes)?;
            if let Some(prec) = precision {
                let parsed = *parsed_by_reg.entry(src_reg).or_insert_with(|| {
                    replacement
                        .trim()
                        .parse::<f64>()
                        .ok()
                        .filter(|v| v.is_finite())
                });
                if let Some(num) = parsed {
                    let factor = 10f64.powi(prec as i32);
                    let scaled = num * factor;
                    let clean = if scaled.is_finite() {
                        let rounded = scaled.round() / factor;
                        if rounded == 0.0 { 0.0 } else { rounded }
                    } else if num == 0.0 {
                        0.0
                    } else {
                        num
                    };
                    let formatted = format!("{clean:.prec$}");
                    push_checked(&mut result, &formatted, max_bytes)?;
                } else {
                    push_checked(&mut result, replacement, max_bytes)?;
                }
            } else {
                push_checked(&mut result, replacement, max_bytes)?;
            }
            literal_start = start + 1 + closing_offset;
        }
    }
    push_checked(&mut result, &template[literal_start..], max_bytes)?;
    Ok(result)
}

fn push_checked(buf: &mut String, part: &str, max_bytes: usize) -> Result<(), String> {
    let len = buf.len().saturating_add(part.len());
    check_value_size(len)?;
    if len > max_bytes {
        return Err("execution value size budget exhausted".into());
    }
    buf.push_str(part);
    Ok(())
}
