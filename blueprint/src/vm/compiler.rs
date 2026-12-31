//! 蓝图图到静态类型寄存器字节码的编译器（覆盖 M1/M2 节点、受控集合、事件/时间轴与外部库调用）。
//!
//! 编译阶段完全在 `PreparedProgram::prepare()` 中执行一次：
//! - 静态资格判定与结构化回退原因记录（`BytecodeFallbackReason`，不支持或越界时自动回退旧图求值器）
//! - 前向类型推导与算子特化（`AddI64`/`AddF64`/`CmpI64`/`CmpF64` 等）
//! - Pure 节点 DAG 线性化 + 短路求值（`And`/`Or`/`Select`/`SelectInt`/`Conditional`）
//! - `MathExpression` AST 直接展平为定长寄存器指令
//! - 结构化 `ForLoop` 平坦循环快路径 + 通用续体栈（支持任意嵌套循环、`Sequence`、`ForLoopWithBreak`）

use super::chunk::*;
use super::opcode::*;
use super::value::VmVal;
use crate::{
    CompiledEntry, CompiledProgram, EntryKey, FlowControl, Graph, Node, NodeKind, Value, ValueType,
};
use blueprint_definition::{
    FunctionPurity, GraphId, LocalVariableId, MathExprType, MathExpression, MathIrBinaryOp,
    MathIrBuiltin, MathIrNode, MathIrUnaryOp, PortId,
};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::Arc;

/// 编译期可归属到单次字节码块的执行入口类型（覆盖全部多入口控制引脚与 Timeline 控制口）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum ExecEntryKind {
    Main = 0,
    Reset = 1,
    Open = 2,
    Close = 3,
    Toggle = 4,
    Break = 5,
    Play = 6,
    PlayFromStart = 7,
    Stop = 8,
    Reverse = 9,
    ReverseFromEnd = 10,
    SetNewTime = 11,
}

impl ExecEntryKind {
    pub(super) fn from_pin(pin: Option<&String>) -> Self {
        match pin.map(String::as_str) {
            Some("reset") => Self::Reset,
            Some("open") => Self::Open,
            Some("close") => Self::Close,
            Some("toggle") => Self::Toggle,
            Some("break") => Self::Break,
            Some("play") => Self::Play,
            Some("play_from_start") => Self::PlayFromStart,
            Some("stop") => Self::Stop,
            Some("reverse") => Self::Reverse,
            Some("reverse_from_end") => Self::ReverseFromEnd,
            Some("set_new_time") => Self::SetNewTime,
            _ => Self::Main,
        }
    }

    pub(super) const fn as_u8(self) -> u8 {
        self as u8
    }

    pub(super) fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Reset,
            2 => Self::Open,
            3 => Self::Close,
            4 => Self::Toggle,
            5 => Self::Break,
            6 => Self::Play,
            7 => Self::PlayFromStart,
            8 => Self::Stop,
            9 => Self::Reverse,
            10 => Self::ReverseFromEnd,
            11 => Self::SetNewTime,
            _ => Self::Main,
        }
    }

    pub(super) const fn needs_data(self) -> bool {
        matches!(self, Self::Main | Self::Toggle | Self::SetNewTime)
    }
}

/// 字节码编译回退到旧图求值器的结构化原因（便于诊断与可观测性追踪）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BytecodeFallbackReason {
    /// 程序没有任何入口。
    EmptyEntries,
    /// 入口数量超过 `u16::MAX`。
    EntryCountOverflow(usize),
    /// 入口引用的图或起始节点缺失。
    MissingEntryTarget,
    /// 入口为旧式纯数据图（无执行流输入且非 `BeginPlay`）。
    PureDataEntry { entry: EntryKey, node: String },
    /// 包含仅由旧图求值器处理的遗留节点类型。
    UnsupportedNodeKind { node_id: String, kind: &'static str },
    /// 寄存器、常量、描述符表或字节码 PC 超出紧凑索引上限。
    SlotOrTableOverflow(&'static str),
    /// 编译阶段累计指令数或工作量超过模块级安全预算。
    CompileBudgetExceeded(&'static str),
    /// 编译产物未通过静态字节码验证器（应视为编译器内部缺陷而非普通不支持节点）。
    VerificationFailed(&'static str),
    /// 其它无法结构化降低的内部回退（附具体原因标签）。
    UnsupportedStructure(&'static str),
}

/// 模块级编译工作量与产物规模硬预算（防止多入口重复展开或共享 Select DAG 指数放大导致编译期卡顿）。
pub(super) struct CompileBudget {
    /// 整个模块允许发射的最大指令总数。
    pub(super) instrs_remaining: usize,
    /// 整个模块允许消耗的最大编译工作量（执行块、纯节点展开、循环分析边遍历）。
    pub(super) work_remaining: usize,
}

impl CompileBudget {
    fn default_module() -> Self {
        Self {
            instrs_remaining: 262_144,
            work_remaining: 1_048_576,
        }
    }

    #[inline]
    pub(super) fn charge_work(&mut self, units: usize) -> Result<(), Bail> {
        if units > self.work_remaining {
            self.work_remaining = 0;
            return Err(Bail::Fallback(BytecodeFallbackReason::CompileBudgetExceeded(
                "compile_work",
            )));
        }
        self.work_remaining -= units;
        Ok(())
    }

    #[inline]
    pub(super) fn check_chunk_instrs(&self, chunk_instrs: usize) -> Result<(), Bail> {
        if chunk_instrs > self.instrs_remaining {
            return Err(Bail::Fallback(BytecodeFallbackReason::CompileBudgetExceeded(
                "module_instrs",
            )));
        }
        Ok(())
    }
}

/// 字节码编译结果：成功产出 `BytecodeModule` 或携带结构化回退原因。
#[derive(Debug)]
pub(crate) enum CompileOutcome {
    Compiled(Arc<BytecodeModule>),
    Fallback(BytecodeFallbackReason),
}

/// 尝试将整个冻结 `CompiledProgram` 编译为不可变 `BytecodeModule`。
///
/// 若程序包含遗留节点、旧式纯数据入口或超出紧凑索引上限，返回 `CompileOutcome::Fallback(reason)`，
/// 由调用方记录原因并透明回退旧图求值器。
pub(crate) fn compile_program(program: &CompiledProgram) -> Result<CompileOutcome, String> {
    if program.entries.is_empty() {
        return Ok(CompileOutcome::Fallback(BytecodeFallbackReason::EmptyEntries));
    }
    if program.entries.len() > u16::MAX as usize {
        return Ok(CompileOutcome::Fallback(
            BytecodeFallbackReason::EntryCountOverflow(program.entries.len()),
        ));
    }
    if let Err(reason) = check_program_eligibility(program) {
        return Ok(CompileOutcome::Fallback(reason));
    }

    // 为所有入口分配稳定 chunk 索引。
    let mut entry_index = BTreeMap::new();
    let mut ordered_entries = Vec::with_capacity(program.entries.len());
    for (idx, (&key, entry)) in program.entries.iter().enumerate() {
        entry_index.insert(key, idx as u16);
        ordered_entries.push((key, entry));
    }

    let mut budget = CompileBudget::default_module();
    let mut chunks = Vec::with_capacity(ordered_entries.len());
    for (key, entry) in ordered_entries {
        match compile_entry(program, &entry_index, key, entry, &mut budget)? {
            Ok(chunk) => {
                budget.instrs_remaining = budget.instrs_remaining.saturating_sub(chunk.code.len());
                chunks.push(chunk);
            }
            Err(reason) => return Ok(CompileOutcome::Fallback(reason)),
        }
    }

    let module = BytecodeModule {
        chunks: chunks.into_boxed_slice(),
        entry_index,
    };
    if let Err(err) = module.verify() {
        return Ok(CompileOutcome::Fallback(
            BytecodeFallbackReason::VerificationFailed(err),
        ));
    }

    Ok(CompileOutcome::Compiled(Arc::new(module)))
}

/// 校验程序是否满足字节码 VM 编译资格，不满足时返回结构化回退原因。
fn check_program_eligibility(program: &CompiledProgram) -> Result<(), BytecodeFallbackReason> {
    for (&key, entry) in &program.entries {
        let Some(graph) = program.graphs.get(&entry.graph) else {
            return Err(BytecodeFallbackReason::MissingEntryTarget);
        };
        let Some(entry_node) = graph.nodes.get(&entry.node) else {
            return Err(BytecodeFallbackReason::MissingEntryTarget);
        };
        if !entry_node.kind.has_execution_input() && !matches!(entry_node.kind, NodeKind::BeginPlay)
        {
            return Err(BytecodeFallbackReason::PureDataEntry {
                entry: key,
                node: entry.node.clone(),
            });
        }
        check_graph_eligibility(graph)?;
    }
    Ok(())
}

fn check_graph_eligibility(graph: &Graph) -> Result<(), BytecodeFallbackReason> {
    for node in graph.nodes.values() {
        let legacy_kind = match &node.kind {
            NodeKind::SubGraph { .. } => Some("SubGraph"),
            NodeKind::Loop => Some("Loop"),
            NodeKind::Event { .. } => Some("Event"),
            NodeKind::AsyncWait { .. } => Some("AsyncWait"),
            _ => None,
        };
        if let Some(kind) = legacy_kind {
            return Err(BytecodeFallbackReason::UnsupportedNodeKind {
                node_id: node.id.clone(),
                kind,
            });
        }
    }
    Ok(())
}

/// 标量常量池哈希去重键（浮点按位模式编码以严格保留 `-0.0` 与 NaN 差异）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum ScalarConstKey {
    Bool(bool),
    Int(i64),
    FloatBits(u64),
}

/// `LibraryCall` 跳转回填目标（避免用字符串哨兵与合法节点 ID 碰撞）。
#[derive(Clone, Debug)]
pub(super) enum LibPatchTarget {
    Unconnected,
    Label((String, ExecEntryKind)),
    Resolved,
}

/// 单个入口编译上下文。
pub(super) struct ChunkCompiler<'a> {
    pub(super) program: &'a CompiledProgram,
    pub(super) entry_index: &'a BTreeMap<EntryKey, u16>,
    pub(super) graph: &'a Graph,
    pub(super) graph_id: GraphId,
    pub(super) entry_key: EntryKey,
    pub(super) entry: &'a CompiledEntry,
    pub(super) budget: &'a mut CompileBudget,
    pub(super) pure_context: bool,
    /// 整张图是否包含显式 `Return` 或循环/序列/Timeline 续体（编译期预计算一次，避免隐式返回反复全图扫描）。
    pub(super) has_explicit_return_or_cont: bool,

    // 寄存器分配状态
    pub(super) input_regs_by_port: HashMap<String, (u16, ValueType)>,
    pub(super) input_regs_by_name: HashMap<String, (u16, ValueType)>,
    pub(super) local_regs: HashMap<LocalVariableId, (u16, ValueType)>,
    pub(super) local_base: u16,
    pub(super) local_defaults: Vec<VmVal>,
    /// Effect 节点输出引脚 -> 持久化寄存器与静态类型。
    pub(super) effect_out_regs: HashMap<(String, String), (u16, ValueType)>,
    /// Effect 节点 ID -> 槽位号（用于运行期执行就绪位图）。
    pub(super) effect_slots: HashMap<String, u16>,
    /// 有状态流控 / Timeline 节点 ID -> 帧内状态槽位号。
    pub(super) flow_state_slots: HashMap<String, u16>,
    /// `ForLoop` / `ForLoopWithBreak` 节点 ID -> `(loop_id, index_reg, last_reg)`。
    pub(super) for_loop_regs: HashMap<String, (u16, u16, u16)>,
    /// 可走平坦循环快路径的 `ForLoop` 节点集合及其专属循环体节点归属表。
    pub(super) flat_for_owner: HashMap<String, String>,
    pub(super) flat_for_loops: HashSet<String>,
    /// 持久寄存器上界（每条执行节点重置临时寄存器从此位置起分配）。
    pub(super) temp_base: u16,
    pub(super) next_temp: u16,
    pub(super) max_regs: u16,

    // 字节码与侧表缓冲
    pub(super) code: Vec<Instr>,
    pub(super) consts: Vec<VmVal>,
    /// 标量常量反向索引（O(1) 去重，消除常量池线性扫描二次复杂度）。
    pub(super) scalar_const_index: HashMap<ScalarConstKey, u16>,
    /// 字符串常量反向索引（O(1) 去重，消除非标量字符串常量二次扫描）。
    pub(super) str_const_index: HashMap<String, u16>,
    pub(super) types: Vec<ValueType>,
    pub(super) ternary_descs: Vec<[u16; 3]>,
    pub(super) switch_ints: Vec<SwitchIntDesc>,
    pub(super) switch_strs: Vec<SwitchStrDesc>,
    pub(super) seq_conts: Vec<SeqContDesc>,
    pub(super) for_conts: Vec<ForContDesc>,
    pub(super) fn_calls: Vec<FnCallDesc>,
    pub(super) vars: Vec<VarDesc>,
    pub(super) format_texts: Vec<FormatTextDesc>,
    pub(super) math_exprs: Vec<MathExprDesc>,
    pub(super) stateful_flows: Vec<StatefulFlowDesc>,
    pub(super) delays: Vec<DelayDesc>,
    pub(super) timelines: Vec<TimelineDesc>,
    pub(super) bindings: Vec<BindingDesc>,
    pub(super) host_ops: Vec<HostOpDesc>,
    pub(super) events: Vec<EventDesc>,
    pub(super) messages: Vec<MessageDesc>,
    pub(super) collections: Vec<CollectionDesc>,
    pub(super) for_eaches: Vec<ForEachDesc>,
    pub(super) public_props: Vec<PublicPropDesc>,
    pub(super) public_subs: Vec<PublicSubDesc>,
    pub(super) public_calls: Vec<PublicCallDesc>,
    pub(super) lib_calls: Vec<LibraryCallDesc>,
    pub(super) traps: Vec<String>,
    pub(super) demand_regions: Vec<DemandRegion>,
    pub(super) pc_to_node: Vec<(u32, String)>,
    pub(super) debug_points: Vec<DebugPoint>,
    pub(super) debug_pins: Vec<DebugPinBinding>,
    pub(super) debug_locals: Vec<DebugLocalMeta>,

    // 跳转回填表
    pub(super) labels: HashMap<(String, ExecEntryKind), u32>,
    pub(super) pending_jumps: Vec<(usize, (String, ExecEntryKind))>,
    pub(super) pending_for_patches: Vec<(
        usize,
        Option<(String, ExecEntryKind)>,
        Option<(String, ExecEntryKind)>,
    )>,
    pub(super) pending_seq_patches: Vec<(usize, Vec<Option<(String, ExecEntryKind)>>)>,
    pub(super) pending_switch_int_patches: Vec<(
        usize,
        Vec<Option<(String, ExecEntryKind)>>,
        Option<(String, ExecEntryKind)>,
    )>,
    pub(super) pending_switch_str_patches: Vec<(
        usize,
        Vec<Option<(String, ExecEntryKind)>>,
        Option<(String, ExecEntryKind)>,
    )>,
    pub(super) pending_stateful_patches: Vec<(usize, Vec<Option<(String, ExecEntryKind)>>)>,
    pub(super) pending_delay_patches: Vec<(usize, Option<(String, ExecEntryKind)>)>,
    pub(super) pending_timeline_patches: Vec<(
        usize,
        Option<(String, ExecEntryKind)>,
        Option<(String, ExecEntryKind)>,
        Vec<Option<(String, ExecEntryKind)>>,
    )>,
    pub(super) pending_host_op_patches: Vec<(usize, Option<(String, ExecEntryKind)>)>,
    pub(super) pending_event_patches: Vec<(usize, Option<(String, ExecEntryKind)>)>,
    pub(super) pending_foreach_patches: Vec<(usize, Option<(String, ExecEntryKind)>)>,
    pub(super) pending_public_call_patches: Vec<(usize, Option<(String, ExecEntryKind)>)>,
    pub(super) pending_lib_call_patches: Vec<(usize, LibPatchTarget, LibPatchTarget)>,
    /// 平坦循环体结束后跳回步进块的待回填跳转列表。
    pub(super) flat_loop_step_labels: HashMap<String, u32>,
    pub(super) pending_flat_step_jumps: Vec<(usize, String)>,
}

/// 标记当前编译因寄存器超 65535 等限制需要优雅回退旧解释器。
pub(super) enum Bail {
    Fallback(BytecodeFallbackReason),
}

impl Bail {
    #[inline]
    pub(super) fn overflow(what: &'static str) -> Self {
        Self::Fallback(BytecodeFallbackReason::SlotOrTableOverflow(what))
    }

    #[inline]
    pub(super) fn unsupported(what: &'static str) -> Self {
        Self::Fallback(BytecodeFallbackReason::UnsupportedStructure(what))
    }
}

fn compile_entry(
    program: &CompiledProgram,
    entry_index: &BTreeMap<EntryKey, u16>,
    entry_key: EntryKey,
    entry: &CompiledEntry,
    budget: &mut CompileBudget,
) -> Result<Result<CompiledChunk, BytecodeFallbackReason>, String> {
    let graph = program
        .graphs
        .get(&entry.graph)
        .ok_or_else(|| "compiled graph is missing".to_owned())?;
    let entry_node = graph
        .nodes
        .get(&entry.node)
        .ok_or_else(|| "compiled entry node is missing".to_owned())?;

    let pure_context = matches!(
        entry_key,
        EntryKey::Function(id) if program.function_purity(id) == FunctionPurity::Pure
    );
    let has_explicit_return_or_cont = graph.nodes.values().any(|n| {
        matches!(
            n.kind,
            NodeKind::Return { .. }
                | NodeKind::Timeline(_)
                | NodeKind::FlowControl(
                    FlowControl::ForLoop
                        | FlowControl::ForLoopWithBreak
                        | FlowControl::WhileLoop
                        | FlowControl::Sequence { .. }
                )
        )
    });

    let mut c = ChunkCompiler {
        program,
        entry_index,
        graph,
        graph_id: entry.graph,
        entry_key,
        entry,
        budget,
        pure_context,
        has_explicit_return_or_cont,
        input_regs_by_port: HashMap::new(),
        input_regs_by_name: HashMap::new(),
        local_regs: HashMap::new(),
        local_base: 0,
        local_defaults: Vec::new(),
        effect_out_regs: HashMap::new(),
        effect_slots: HashMap::new(),
        flow_state_slots: HashMap::new(),
        for_loop_regs: HashMap::new(),
        flat_for_owner: HashMap::new(),
        flat_for_loops: HashSet::new(),
        temp_base: 0,
        next_temp: 0,
        max_regs: 0,
        code: Vec::new(),
        consts: Vec::new(),
        scalar_const_index: HashMap::new(),
        str_const_index: HashMap::new(),
        types: Vec::new(),
        ternary_descs: Vec::new(),
        switch_ints: Vec::new(),
        switch_strs: Vec::new(),
        seq_conts: Vec::new(),
        for_conts: Vec::new(),
        fn_calls: Vec::new(),
        vars: Vec::new(),
        format_texts: Vec::new(),
        math_exprs: Vec::new(),
        stateful_flows: Vec::new(),
        delays: Vec::new(),
        timelines: Vec::new(),
        bindings: Vec::new(),
        host_ops: Vec::new(),
        events: Vec::new(),
        messages: Vec::new(),
        collections: Vec::new(),
        for_eaches: Vec::new(),
        public_props: Vec::new(),
        public_subs: Vec::new(),
        public_calls: Vec::new(),
        lib_calls: Vec::new(),
        traps: Vec::new(),
        demand_regions: Vec::new(),
        pc_to_node: Vec::new(),
        debug_points: Vec::new(),
        debug_pins: Vec::new(),
        debug_locals: Vec::new(),
        labels: HashMap::new(),
        pending_jumps: Vec::new(),
        pending_for_patches: Vec::new(),
        pending_seq_patches: Vec::new(),
        pending_switch_int_patches: Vec::new(),
        pending_switch_str_patches: Vec::new(),
        pending_stateful_patches: Vec::new(),
        pending_delay_patches: Vec::new(),
        pending_timeline_patches: Vec::new(),
        pending_host_op_patches: Vec::new(),
        pending_event_patches: Vec::new(),
        pending_foreach_patches: Vec::new(),
        pending_public_call_patches: Vec::new(),
        pending_lib_call_patches: Vec::new(),
        flat_loop_step_labels: HashMap::new(),
        pending_flat_step_jumps: Vec::new(),
    };

    match c.compile(entry_node) {
        Ok(chunk) => Ok(Ok(chunk)),
        Err(Bail::Fallback(reason)) => Ok(Err(reason)),
    }
}

impl<'a> ChunkCompiler<'a> {
    fn alloc_persistent(&mut self) -> Result<u16, Bail> {
        let reg = self.temp_base;
        self.temp_base = self.temp_base.checked_add(1).ok_or_else(|| Bail::overflow("register"))?;
        self.next_temp = self.temp_base;
        self.max_regs = self.max_regs.max(self.temp_base);
        Ok(reg)
    }

    pub(super) fn alloc_temp(&mut self) -> Result<u16, Bail> {
        let reg = self.next_temp;
        self.next_temp = self.next_temp.checked_add(1).ok_or_else(|| Bail::overflow("register"))?;
        self.max_regs = self.max_regs.max(self.next_temp);
        Ok(reg)
    }

    pub(super) fn alloc_temp_block(&mut self, count: u16) -> Result<u16, Bail> {
        let base = self.next_temp;
        self.next_temp = self.next_temp.checked_add(count).ok_or_else(|| Bail::overflow("register"))?;
        self.max_regs = self.max_regs.max(self.next_temp);
        Ok(base)
    }

    fn reset_temps(&mut self) {
        self.next_temp = self.temp_base;
    }

    fn intern_const(&mut self, val: VmVal) -> Result<u16, Bail> {
        let scalar_key = match &val {
            VmVal::Bool(b) => Some(ScalarConstKey::Bool(*b)),
            VmVal::Int(i) => Some(ScalarConstKey::Int(*i)),
            // 浮点常量按 `f64::to_bits()` 去重，防止 `-0.0` 与 `+0.0` 折叠丢失符号位。
            VmVal::Float(f) => Some(ScalarConstKey::FloatBits(f.to_bits())),
            _ => None,
        };
        if let Some(key) = scalar_key {
            if let Some(&idx) = self.scalar_const_index.get(&key) {
                return Ok(idx);
            }
            let idx = u16::try_from(self.consts.len()).map_err(|_| Bail::overflow("consts"))?;
            self.consts.push(val);
            self.scalar_const_index.insert(key, idx);
            return Ok(idx);
        }
        if let Some(s) = val.as_str() {
            if let Some(&idx) = self.str_const_index.get(s) {
                return Ok(idx);
            }
            let idx = u16::try_from(self.consts.len()).map_err(|_| Bail::overflow("consts"))?;
            let owned = s.to_owned();
            self.consts.push(val);
            self.str_const_index.insert(owned, idx);
            return Ok(idx);
        }
        // 其余复杂复合常量仅在小常量池时做线性去重，大常量池直接追加以避免 O(N²) 编译放大。
        if self.consts.len() <= 256
            && let Some(pos) = self.consts.iter().position(|c| *c == val)
        {
            return Ok(pos as u16);
        }
        let idx = u16::try_from(self.consts.len()).map_err(|_| Bail::overflow("consts"))?;
        self.consts.push(val);
        Ok(idx)
    }

    /// 安全获取必需的 Effect 槽位号（缺失时返回 Bail 而非 HashMap 索引 panic）。
    pub(super) fn required_effect_slot(&self, node_id: &str) -> Result<u16, Bail> {
        self.effect_slots
            .get(node_id)
            .copied()
            .ok_or_else(|| Bail::unsupported("missing_effect_slot"))
    }

    /// 安全获取必需的有状态流控 / Timeline 槽位号（缺失时返回 Bail 而非 HashMap 索引 panic）。
    pub(super) fn required_flow_slot(&self, node_id: &str) -> Result<u16, Bail> {
        self.flow_state_slots
            .get(node_id)
            .copied()
            .ok_or_else(|| Bail::unsupported("missing_flow_state_slot"))
    }

    fn intern_type(&mut self, ty: ValueType) -> Result<u16, Bail> {
        if let Some(pos) = self.types.iter().position(|t| *t == ty) {
            return Ok(pos as u16);
        }
        let idx = u16::try_from(self.types.len()).map_err(|_| Bail::overflow("types"))?;
        self.types.push(ty);
        Ok(idx)
    }

    pub(super) fn intern_trap(&mut self, msg: String) -> Result<u16, Bail> {
        let idx = u16::try_from(self.traps.len()).map_err(|_| Bail::overflow("traps"))?;
        self.traps.push(msg);
        Ok(idx)
    }

    fn push_ternary(&mut self, regs: [u16; 3]) -> Result<u16, Bail> {
        let idx = u16::try_from(self.ternary_descs.len()).map_err(|_| Bail::overflow("ternary_descs"))?;
        self.ternary_descs.push(regs);
        Ok(idx)
    }

    pub(super) fn cur_pc(&self) -> Result<u32, Bail> {
        self.budget.check_chunk_instrs(self.code.len())?;
        u32::try_from(self.code.len()).map_err(|_| Bail::overflow("code_pc"))
    }

    pub(super) fn emit(&mut self, instr: Instr) -> usize {
        let idx = self.code.len();
        self.code.push(instr);
        idx
    }

    pub(super) fn record_pc_node(&mut self, node_id: &str) -> Result<(), Bail> {
        let pc = self.cur_pc()?;
        if self
            .pc_to_node
            .last()
            .is_none_or(|(last_pc, last_id)| *last_pc != pc && last_id != node_id)
        {
            self.pc_to_node.push((pc, node_id.to_owned()));
        } else if let Some((last_pc, last_id)) = self.pc_to_node.last_mut()
            && *last_pc == pc
        {
            *last_id = node_id.to_owned();
        }
        Ok(())
    }

    /// 记录冷调试检查点（不向主指令流添加任何字节，对 `exec_fast` 零开销）。
    pub(super) fn record_debug_point(
        &mut self,
        node_id: &str,
        phase: crate::DebugPhase,
        _effect_slot: u16,
    ) -> Result<(), Bail> {
        let pc = self.cur_pc()?;
        let duplicate = self
            .debug_points
            .last()
            .is_some_and(|last| last.pc == pc && last.node_id == node_id && last.phase == phase);
        if !duplicate {
            self.debug_points.push(DebugPoint {
                pc,
                node_id: node_id.to_owned(),
                phase,
            });
        }
        Ok(())
    }

    /// 记录节点数据引脚到寄存器槽位的冷映射。
    pub(super) fn record_debug_pin(
        &mut self,
        node_id: &str,
        pin: &str,
        input: bool,
        reg: u16,
        effect_slot: u16,
    ) {
        self.debug_pins.push(DebugPinBinding {
            node_id: node_id.to_owned(),
            pin: pin.to_owned(),
            input,
            reg,
            effect_slot,
        });
    }

    fn compile(&mut self, entry_node: &Node) -> Result<CompiledChunk, Bail> {
        // 1. 分配入口输入参数寄存器 `0 .. inputs.len()`。
        for port in &self.entry.inputs {
            let reg = self.alloc_persistent()?;
            self.input_regs_by_port
                .insert(port.id.to_string(), (reg, port.ty.clone()));
            self.input_regs_by_name
                .entry(port.name.clone())
                .or_insert((reg, port.ty.clone()));
        }

        // 2. 分配图局部变量寄存器（连续槽位，消灭 BTreeMap）。
        self.local_base = self.temp_base;
        if let Some(declarations) = self.program.locals.get(&self.graph_id) {
            for (&local_id, local) in declarations {
                let reg = self.alloc_persistent()?;
                self.local_regs
                    .insert(local_id, (reg, local.data_type.clone()));
                self.local_defaults
                    .push(VmVal::from_value(local.default.clone()));
                self.debug_locals.push(DebugLocalMeta {
                    id: local_id,
                    name: local.name.clone(),
                    ty: local.data_type.clone(),
                });
            }
        }

        // 3. 为图中所有 Effect 节点预分配持久输出寄存器与槽位号。
        let mut sorted_node_ids: Vec<&String> = self.graph.nodes.keys().collect();
        sorted_node_ids.sort();
        let mut next_for_id = 0u16;
        for id in &sorted_node_ids {
            let node = &self.graph.nodes[*id];
            if node.kind.is_effect()
                || node.kind.has_execution_input()
                || matches!(node.kind, NodeKind::BeginPlay)
            {
                // 保留 `u16::MAX` 作为“无 Effect 槽位”哨兵，禁止与真实槽位号碰撞。
                if self.effect_slots.len() >= u16::MAX as usize {
                    return Err(Bail::overflow("effect_slots_u16"));
                }
                let slot = self.effect_slots.len() as u16;
                self.effect_slots.insert((*id).clone(), slot);

                let mut out_pins: Vec<&String> = node.output_types.keys().collect();
                out_pins.sort();
                for pin in out_pins {
                    let reg = self.alloc_persistent()?;
                    let ty = node.output_types[pin].clone();
                    self.effect_out_regs
                        .insert(((*id).clone(), pin.clone()), (reg, ty));
                }

                if matches!(
                    node.kind,
                    NodeKind::FlowControl(FlowControl::ForLoop | FlowControl::ForLoopWithBreak)
                ) {
                    let idx_reg = self.alloc_persistent()?;
                    let last_reg = self.alloc_persistent()?;
                    self.for_loop_regs
                        .insert((*id).clone(), (next_for_id, idx_reg, last_reg));
                    next_for_id = next_for_id.checked_add(1).ok_or_else(|| Bail::overflow("for_loop_id"))?;
                }

                let needs_flow_state = matches!(node.kind, NodeKind::Timeline(_))
                    || matches!(&node.kind, NodeKind::FlowControl(flow) if flow.stateful());
                if needs_flow_state {
                    let fslot =
                        u16::try_from(self.flow_state_slots.len()).map_err(|_| Bail::overflow("flow_state_slot"))?;
                    self.flow_state_slots.insert((*id).clone(), fslot);
                }
            }
        }

        // 4. 判断数据入口图还是执行流入口图。
        let data_entry = !entry_node.kind.has_execution_input()
            && !matches!(entry_node.kind, NodeKind::BeginPlay);

        if data_entry {
            self.compile_data_entry(entry_node)?;
        } else {
            self.analyze_flat_for_loops();
            self.compile_exec_graph(&self.entry.node.clone())?;
        }

        // 5. 构建只读 CompiledChunk。
        let inputs: Vec<(PortId, ValueType)> = self
            .entry
            .inputs
            .iter()
            .map(|p| (p.id, p.ty.clone()))
            .collect();
        let outputs: Vec<(PortId, ValueType)> = self
            .entry
            .outputs
            .iter()
            .map(|p| (p.id, p.ty.clone()))
            .collect();

        let locals_bytes: usize = self
            .local_defaults
            .iter()
            .map(VmVal::byte_size)
            .fold(0usize, usize::saturating_add);
        let frame_retained_bytes = (self.max_regs as usize)
            .saturating_mul(std::mem::size_of::<VmVal>())
            .saturating_add(locals_bytes)
            .saturating_add(128);

        // 汇总冷调试表：补充所有 Effect 持久输出引脚，排序去重以支持 O(log N) 二分查找。
        for ((nid, pin), &(reg, _)) in &self.effect_out_regs {
            let slot = self.effect_slots.get(nid).copied().unwrap_or(u16::MAX);
            self.debug_pins.push(DebugPinBinding {
                node_id: nid.clone(),
                pin: pin.clone(),
                input: false,
                reg,
                effect_slot: slot,
            });
        }
        let mut debug_points = std::mem::take(&mut self.debug_points);
        debug_points.sort_by_key(|p| p.pc);
        let mut debug_pins = std::mem::take(&mut self.debug_pins);
        debug_pins.sort_by(|a, b| {
            (a.node_id.as_str(), a.pin.as_str(), a.input).cmp(&(
                b.node_id.as_str(),
                b.pin.as_str(),
                b.input,
            ))
        });
        debug_pins.dedup_by(|a, b| a.node_id == b.node_id && a.pin == b.pin && a.input == b.input);
        let debug_table = DebugTable {
            points: debug_points.into_boxed_slice(),
            pins: debug_pins.into_boxed_slice(),
            locals: std::mem::take(&mut self.debug_locals).into_boxed_slice(),
            input_ports: self
                .entry
                .inputs
                .iter()
                .map(|p| DebugPortMeta {
                    id: p.id,
                    name: p.name.clone(),
                    ty: p.ty.clone(),
                })
                .collect::<Vec<_>>()
                .into_boxed_slice(),
            output_ports: self
                .entry
                .outputs
                .iter()
                .map(|p| DebugPortMeta {
                    id: p.id,
                    name: p.name.clone(),
                    ty: p.ty.clone(),
                })
                .collect::<Vec<_>>()
                .into_boxed_slice(),
        };

        let chunk = CompiledChunk {
            graph_id: self.graph_id,
            entry_key: self.entry_key,
            code: std::mem::take(&mut self.code).into_boxed_slice(),
            consts: std::mem::take(&mut self.consts).into_boxed_slice(),
            types: std::mem::take(&mut self.types).into_boxed_slice(),
            ternary_descs: std::mem::take(&mut self.ternary_descs).into_boxed_slice(),
            switch_ints: std::mem::take(&mut self.switch_ints).into_boxed_slice(),
            switch_strs: std::mem::take(&mut self.switch_strs).into_boxed_slice(),
            seq_conts: std::mem::take(&mut self.seq_conts).into_boxed_slice(),
            for_conts: std::mem::take(&mut self.for_conts).into_boxed_slice(),
            fn_calls: std::mem::take(&mut self.fn_calls).into_boxed_slice(),
            vars: std::mem::take(&mut self.vars).into_boxed_slice(),
            format_texts: std::mem::take(&mut self.format_texts).into_boxed_slice(),
            math_exprs: std::mem::take(&mut self.math_exprs).into_boxed_slice(),
            stateful_flows: std::mem::take(&mut self.stateful_flows).into_boxed_slice(),
            delays: std::mem::take(&mut self.delays).into_boxed_slice(),
            timelines: std::mem::take(&mut self.timelines).into_boxed_slice(),
            bindings: std::mem::take(&mut self.bindings).into_boxed_slice(),
            host_ops: std::mem::take(&mut self.host_ops).into_boxed_slice(),
            events: std::mem::take(&mut self.events).into_boxed_slice(),
            messages: std::mem::take(&mut self.messages).into_boxed_slice(),
            collections: std::mem::take(&mut self.collections).into_boxed_slice(),
            for_eaches: std::mem::take(&mut self.for_eaches).into_boxed_slice(),
            public_props: std::mem::take(&mut self.public_props).into_boxed_slice(),
            public_subs: std::mem::take(&mut self.public_subs).into_boxed_slice(),
            public_calls: std::mem::take(&mut self.public_calls).into_boxed_slice(),
            lib_calls: std::mem::take(&mut self.lib_calls).into_boxed_slice(),
            traps: std::mem::take(&mut self.traps).into_boxed_slice(),
            inputs: inputs.into_boxed_slice(),
            outputs: outputs.into_boxed_slice(),
            local_base: self.local_base,
            local_defaults: std::mem::take(&mut self.local_defaults).into_boxed_slice(),
            reg_count: self.max_regs,
            effect_slot_count: self.effect_slots.len() as u16,
            pure_context: self.pure_context,
            is_function: matches!(self.entry_key, EntryKey::Function(_)),
            frame_retained_bytes,
            demand_regions: std::mem::take(&mut self.demand_regions).into_boxed_slice(),
            pc_to_node: std::mem::take(&mut self.pc_to_node).into_boxed_slice(),
            debug: debug_table,
        };
        chunk
            .verify()
            .map_err(|err| Bail::Fallback(BytecodeFallbackReason::VerificationFailed(err)))?;
        Ok(chunk)
    }

    /// 识别满足“平坦循环快路径”条件的 `ForLoop`：
    /// 循环体不含嵌套循环、`Sequence` 或跨出共享节点，所有体尾均直接回跳步进块，零续体压弹栈。
    fn analyze_flat_for_loops(&mut self) {
        // 先统计每个执行节点的入边来源 `(src_id, from_pin)`，便于判断循环体是否与 completed 或外部节点汇合。
        const MAX_FLAT_LOOP_VISITS: usize = 65_536;
        let mut total_visits = 0usize;
        let mut incoming: HashMap<&str, Vec<(&str, &str)>> = HashMap::new();
        for (src_id, node) in &self.graph.nodes {
            total_visits = total_visits.saturating_add(1 + node.execution_outputs.len());
            if total_visits >= MAX_FLAT_LOOP_VISITS {
                return;
            }
            for (from_pin, dst_id) in &node.execution_outputs {
                incoming
                    .entry(dst_id.as_str())
                    .or_default()
                    .push((src_id.as_str(), from_pin.as_str()));
            }
        }

        let mut candidates: Vec<&str> = self
            .graph
            .nodes
            .iter()
            .filter(|(_, n)| matches!(n.kind, NodeKind::FlowControl(FlowControl::ForLoop)))
            .map(|(id, _)| id.as_str())
            .collect();
        candidates.sort_unstable();

        for loop_id in candidates {
            if total_visits >= MAX_FLAT_LOOP_VISITS {
                break;
            }
            let loop_node = &self.graph.nodes[loop_id];
            let Some(body_start) = loop_node.execution_outputs.get("loop_body") else {
                continue;
            };
            // 收集从 `completed` 出口可达的全部下游节点（入队即去重并对每条边计入工作量）。
            let mut completed_reachable: HashSet<&str> = HashSet::new();
            let mut budget_exceeded = false;
            if let Some(comp_start) = loop_node.execution_outputs.get("completed") {
                let mut cq = VecDeque::new();
                completed_reachable.insert(comp_start.as_str());
                cq.push_back(comp_start.as_str());
                while let Some(cid) = cq.pop_front() {
                    total_visits = total_visits.saturating_add(1);
                    if total_visits >= MAX_FLAT_LOOP_VISITS {
                        budget_exceeded = true;
                        break;
                    }
                    if let Some(cn) = self.graph.nodes.get(cid) {
                        for next in cn.execution_outputs.values() {
                            total_visits = total_visits.saturating_add(1);
                            if total_visits >= MAX_FLAT_LOOP_VISITS {
                                budget_exceeded = true;
                                break;
                            }
                            if completed_reachable.insert(next.as_str()) {
                                cq.push_back(next.as_str());
                            }
                        }
                        if budget_exceeded {
                            break;
                        }
                    }
                }
            }
            if budget_exceeded {
                break;
            }
            // BFS 收集循环体可达节点（入队即去重，限制边遍历与队列内存）。
            let mut body_nodes: HashSet<&str> = HashSet::new();
            let mut queue = VecDeque::new();
            let mut eligible = true;
            if body_start.as_str() == loop_id
                || body_start.as_str() == self.entry.node.as_str()
                || self.flat_for_owner.contains_key(body_start.as_str())
                || completed_reachable.contains(body_start.as_str())
            {
                continue;
            }
            body_nodes.insert(body_start.as_str());
            queue.push_back(body_start.as_str());
            while let Some(nid) = queue.pop_front() {
                total_visits = total_visits.saturating_add(1);
                if total_visits >= MAX_FLAT_LOOP_VISITS {
                    eligible = false;
                    break;
                }
                let Some(n) = self.graph.nodes.get(nid) else {
                    eligible = false;
                    break;
                };
                // 若循环体内含子循环、Switch（未连接分支走公共 EndBranch）、Sequence、Delay、Timeline、ForEach 或带控制分支的状态流控，则走通用续体栈。
                if matches!(
                    n.kind,
                    NodeKind::Delay
                        | NodeKind::Timeline(_)
                        | NodeKind::ForEach { .. }
                        | NodeKind::WaitEvent { .. }
                        | NodeKind::HostTask { .. }
                        | NodeKind::LibraryTask { .. }
                        | NodeKind::PublicCall { .. }
                        | NodeKind::FlowControl(
                            FlowControl::ForLoop
                                | FlowControl::ForLoopWithBreak
                                | FlowControl::WhileLoop
                                | FlowControl::SwitchOnInt { .. }
                                | FlowControl::SwitchOnString { .. }
                                | FlowControl::Sequence { .. }
                                | FlowControl::DoN
                                | FlowControl::DoOnce
                                | FlowControl::FlipFlop
                                | FlowControl::Gate
                                | FlowControl::MultiGate { .. }
                        )
                ) {
                    eligible = false;
                    break;
                }
                for next in n.execution_outputs.values() {
                    total_visits = total_visits.saturating_add(1);
                    if total_visits >= MAX_FLAT_LOOP_VISITS {
                        eligible = false;
                        break;
                    }
                    if next.as_str() == loop_id
                        || next.as_str() == self.entry.node.as_str()
                        || self.flat_for_owner.contains_key(next.as_str())
                        || completed_reachable.contains(next.as_str())
                    {
                        eligible = false;
                        break;
                    }
                    if body_nodes.insert(next.as_str()) {
                        queue.push_back(next.as_str());
                    }
                }
                if !eligible {
                    break;
                }
            }
            if !eligible || body_nodes.is_empty() {
                continue;
            }
            // 确认循环体内所有节点仅被该 ForLoop 的 `loop_body` 边或循环体内部引用（排除 `completed` 边与外部跳入）。
            let isolated = body_nodes.iter().all(|nid| {
                incoming.get(nid).is_none_or(|preds| {
                    preds.iter().all(|(p, pin)| {
                        (*p == loop_id && *pin == "loop_body") || body_nodes.contains(p)
                    })
                })
            });
            if !isolated {
                continue;
            }
            self.flat_for_loops.insert(loop_id.to_owned());
            for nid in body_nodes {
                self.flat_for_owner
                    .insert(nid.to_owned(), loop_id.to_owned());
            }
        }
    }

    /// 编译数据入口图（无执行引脚，直接求值入口节点输出）。
    fn compile_data_entry(&mut self, entry_node: &Node) -> Result<(), Bail> {
        self.reset_temps();
        let out_pin = entry_node
            .outputs
            .first()
            .cloned()
            .unwrap_or_else(|| "out".into());
        let mut cache = HashMap::new();
        let mut active = HashSet::new();
        let mut state_dep = false;
        let start_pc = self.cur_pc()?;
        self.emit(Instr::charge_block(1));
        let (reg, ty) = self.emit_pure_node(
            &entry_node.id,
            &out_pin,
            &mut cache,
            &mut active,
            &mut state_dep,
        )?;
        let ret_reg = if let Some(out_port) = self.entry.outputs.first() {
            self.emit_cast_if_needed(reg, &ty, &out_port.ty)?
        } else {
            reg
        };
        let end_pc = self.cur_pc()?;
        if state_dep && end_pc > start_pc {
            self.demand_regions.push(DemandRegion { start_pc, end_pc });
        }
        let ret_count = u16::try_from(self.entry.outputs.len()).map_err(|_| Bail::overflow("table_u16"))?;
        self.emit(Instr::ab(Opcode::Return, ret_reg, ret_count.min(1)));
        Ok(())
    }

    /// 按可达执行块编译整张执行流图，并在末尾统一回填所有跳转目标 PC。
    fn compile_exec_graph(&mut self, start_node: &str) -> Result<(), Bail> {
        let mut worklist = VecDeque::new();
        let mut queued = HashSet::new();
        let start_key = (start_node.to_owned(), ExecEntryKind::Main);
        worklist.push_back(start_key.clone());
        queued.insert(start_key);

        while let Some((node_id, kind)) = worklist.pop_front() {
            self.budget.charge_work(1)?;
            let pc = self.cur_pc()?;
            self.labels.insert((node_id.clone(), kind), pc);
            self.reset_temps();
            self.record_pc_node(&node_id)?;
            let node_effect_slot = self.effect_slots.get(&node_id).copied().unwrap_or(u16::MAX);
            self.record_debug_point(&node_id, crate::DebugPhase::BeforeNode, node_effect_slot)?;

            let Some(node) = self.graph.nodes.get(&node_id) else {
                let err = self.intern_trap("execution node is missing".into())?;
                self.emit(Instr::ab(Opcode::Trap, err, 0));
                continue;
            };

            let enqueue_edge = |pin: &str,
                                wl: &mut VecDeque<(String, ExecEntryKind)>,
                                q: &mut HashSet<(String, ExecEntryKind)>|
             -> Option<(String, ExecEntryKind)> {
                let target_node = node.execution_outputs.get(pin)?;
                let target_kind = ExecEntryKind::from_pin(node.execution_input_pins.get(pin));
                let target = (target_node.clone(), target_kind);
                if q.insert(target.clone()) {
                    wl.push_back(target.clone());
                }
                Some(target)
            };

            // 静态纯上下文校验：在纯函数内遇到有外部副作用或挂起节点时发射 Trap（仅实际执行到才报错）。
            if self.pure_context && self.node_forbidden_in_pure(node) {
                self.emit(Instr::charge_block(1));
                let err = self.intern_trap(
                    "pure function cannot produce external effects, suspend or call impure code"
                        .into(),
                )?;
                self.emit(Instr::ab(Opcode::Trap, err, 0));
                continue;
            }

            // 属于平坦循环体的节点在无后继执行边时应回跳到所属循环的步进块。
            let flat_owner = self.flat_for_owner.get(&node_id).cloned();

            match &node.kind {
                NodeKind::BeginPlay => {
                    self.emit(Instr::charge_block(1));
                    let next = enqueue_edge("then", &mut worklist, &mut queued);
                    self.emit_branch_or_end(next, flat_owner.as_deref())?;
                }
                NodeKind::Yield => {
                    self.emit(Instr::new(Opcode::CheckSyncAsync, 0, 0, 0, 0));
                    self.emit(Instr::charge_block(1));
                    self.emit(Instr::ab(Opcode::Yield, 0, 0));
                    let next = enqueue_edge("then", &mut worklist, &mut queued);
                    self.emit_branch_or_end(next, flat_owner.as_deref())?;
                }
                NodeKind::SetLocal { variable, ty } => {
                    let (val_reg, val_ty) = self.emit_effect_input(node, "value", ty, 1)?;
                    if let Some((local_reg, local_ty)) = self.local_regs.get(variable).cloned() {
                        let casted = self.emit_cast_if_needed(val_reg, &val_ty, &local_ty)?;
                        let ty_idx = self.intern_type(local_ty.clone())?;
                        let needs_validate = u8::from(!matches!(
                            local_ty,
                            ValueType::Int | ValueType::Float | ValueType::Bool | ValueType::None
                        ));
                        self.record_debug_point(
                            &node_id,
                            crate::DebugPhase::BeforeEffect,
                            node_effect_slot,
                        )?;
                        self.emit(Instr::new(
                            Opcode::SetLocal,
                            needs_validate,
                            local_reg,
                            casted,
                            ty_idx,
                        ));
                        let eff_reg = self
                            .effect_out_regs
                            .get(&(node_id.clone(), "out".into()))
                            .map(|(r, _)| *r);
                        if let Some(eff_r) = eff_reg {
                            self.emit(Instr::ab(Opcode::Move, eff_r, local_reg));
                        }
                        if let Some(&slot) = self.effect_slots.get(&node_id) {
                            self.emit(Instr::ab(Opcode::MarkEffectReady, slot, 0));
                        }
                        self.record_debug_point(
                            &node_id,
                            crate::DebugPhase::AfterEffect,
                            node_effect_slot,
                        )?;
                        let next = enqueue_edge("then", &mut worklist, &mut queued);
                        if next.is_none()
                            && flat_owner.is_none()
                            && self.try_emit_implicit_return(&[(
                                "out".into(),
                                local_reg,
                                local_ty,
                            )])?
                        {
                            continue;
                        }
                        self.emit_branch_or_end(next, flat_owner.as_deref())?;
                    } else {
                        let err =
                            self.intern_trap("local is outside current frame graph".into())?;
                        self.emit(Instr::ab(Opcode::Trap, err, 0));
                    }
                }
                NodeKind::SetVariable { variable, ty } => {
                    let (val_reg, val_ty) = self.emit_effect_input(node, "value", ty, 1)?;
                    let casted = self.emit_cast_if_needed(val_reg, &val_ty, ty)?;
                    let eff_reg = self
                        .effect_out_regs
                        .get(&(node_id.clone(), "out".into()))
                        .map(|(r, _)| *r);
                    let effect_slot = self.effect_slots.get(&node_id).copied();
                    let desc_idx = u16::try_from(self.vars.len()).map_err(|_| Bail::overflow("table_u16"))?;
                    self.vars.push(VarDesc {
                        variable: *variable,
                        ty: ty.clone(),
                        eff_reg,
                        effect_slot,
                    });
                    self.record_pc_node(&node_id)?;
                    self.record_debug_point(
                        &node_id,
                        crate::DebugPhase::BeforeEffect,
                        node_effect_slot,
                    )?;
                    self.emit(Instr::ab(Opcode::SetVar, casted, desc_idx));
                    self.record_debug_point(
                        &node_id,
                        crate::DebugPhase::AfterEffect,
                        node_effect_slot,
                    )?;
                    let next = enqueue_edge("then", &mut worklist, &mut queued);
                    if next.is_none()
                        && flat_owner.is_none()
                        && self.try_emit_implicit_return(&[("out".into(), casted, ty.clone())])?
                    {
                        continue;
                    }
                    self.emit_branch_or_end(next, flat_owner.as_deref())?;
                }
                NodeKind::Branch => {
                    let (cond_reg, cond_ty) =
                        self.emit_effect_input(node, "condition", &ValueType::Bool, 1)?;
                    let bool_reg =
                        self.emit_cast_if_needed(cond_reg, &cond_ty, &ValueType::Bool)?;
                    let true_target = enqueue_edge("true", &mut worklist, &mut queued);
                    let false_target = enqueue_edge("false", &mut worklist, &mut queued);
                    let jif_idx = self.emit(Instr::jump_if_false(bool_reg, 0));
                    self.emit_branch_or_end(true_target, flat_owner.as_deref())?;
                    let false_pc = self.cur_pc()?;
                    self.code[jif_idx].patch_jump(false_pc);
                    self.emit_branch_or_end(false_target, flat_owner.as_deref())?;
                }
                NodeKind::Return { outputs } => {
                    let start_pc = self.cur_pc()?;
                    let charge_idx = self.emit(Instr::charge_block(1));
                    let mut cache = HashMap::new();
                    let mut active = HashSet::new();
                    let mut state_dep = false;
                    let ret_count =
                        u16::try_from(self.entry.outputs.len()).map_err(|_| Bail::overflow("table_u16"))?;
                    let ret_base = self.alloc_temp_block(ret_count)?;
                    for (offset, port) in self.entry.outputs.iter().enumerate() {
                        let pin_key = port.id.to_string();
                        let expected_ty = outputs.get(&pin_key).unwrap_or(&port.ty);
                        let (src_reg, src_ty) = self.emit_pin_input(
                            node,
                            &pin_key,
                            expected_ty,
                            &mut cache,
                            &mut active,
                            &mut state_dep,
                        )?;
                        let casted = self.emit_cast_if_needed(src_reg, &src_ty, &port.ty)?;
                        self.emit(Instr::ab(Opcode::Move, ret_base + offset as u16, casted));
                    }
                    let weight = 1u16.saturating_add(cache.len().min(u16::MAX as usize) as u16);
                    self.code[charge_idx].a = weight;
                    // Return 无外部副作用，demand_region 覆盖至 Return 指令本身（含 `pc == end_pc`），
                    // 但不得越界覆盖紧随其后的下一块或 common_end_pc。
                    let end_pc = self.cur_pc()?;
                    if state_dep && end_pc > start_pc {
                        self.demand_regions.push(DemandRegion { start_pc, end_pc });
                    }
                    self.emit(Instr::ab(Opcode::Return, ret_base, ret_count));
                }
                NodeKind::CallFunction { export, purity, .. } => {
                    let start_pc = self.cur_pc()?;
                    let charge_idx = self.emit(Instr::charge_block(1));
                    let mut cache = HashMap::new();
                    let mut active = HashSet::new();
                    let mut state_dep = false;
                    let (call_outputs, call_pc) = self.emit_call_function_effect(
                        node,
                        *export,
                        *purity,
                        &mut cache,
                        &mut active,
                        &mut state_dep,
                    )?;
                    let weight = 1u16.saturating_add(cache.len().min(u16::MAX as usize) as u16);
                    self.code[charge_idx].a = weight;
                    // `CallFn` 执行时父帧保存 `pc = call_pc + 1`：
                    // - 不纯调用：`end_pc = call_pc`，仅覆盖调用前的纯输入序言，进入子帧后绝不误重放不纯调用；
                    // - 纯调用：`end_pc = call_pc + 1`，无论是否存在 `effect_slot` 都覆盖子帧执行期的父帧返回点，
                    //   保证子帧内 `epoch` 变化截断后父帧能回退到 `start_pc` 重算（后续 `emit_branch_or_end` 或隐式返回必发射至少 1 条指令，零重叠）。
                    let end_pc = if *purity == FunctionPurity::Pure {
                        call_pc.saturating_add(1)
                    } else {
                        call_pc
                    };
                    if state_dep && end_pc > start_pc {
                        self.demand_regions.push(DemandRegion { start_pc, end_pc });
                    }
                    let next = enqueue_edge("then", &mut worklist, &mut queued);
                    if next.is_none()
                        && flat_owner.is_none()
                        && self.try_emit_implicit_return(&call_outputs)?
                    {
                        continue;
                    }
                    self.emit_branch_or_end(next, flat_owner.as_deref())?;
                }
                NodeKind::FlowControl(flow) => {
                    self.compile_flow_control_node(
                        node,
                        flow,
                        kind,
                        flat_owner.as_deref(),
                        &mut worklist,
                        &mut queued,
                    )?;
                }
                NodeKind::Delay => {
                    self.compile_delay_node(node, &mut worklist, &mut queued)?;
                }
                NodeKind::Timeline(def) => {
                    self.compile_timeline_node(node, def, kind, &mut worklist, &mut queued)?;
                }
                NodeKind::HostQuery {
                    operation,
                    inputs,
                    outputs,
                }
                | NodeKind::HostCommand {
                    operation,
                    inputs,
                    outputs,
                }
                | NodeKind::HostTask {
                    operation,
                    inputs,
                    outputs,
                } => {
                    let op_kind = match node.kind {
                        NodeKind::HostQuery { .. } => crate::HostOperationKind::Query,
                        NodeKind::HostTask { .. } => crate::HostOperationKind::Task,
                        _ => crate::HostOperationKind::Command,
                    };
                    if op_kind == crate::HostOperationKind::Task {
                        self.emit(Instr::new(Opcode::CheckSyncAsync, 0, 0, 0, 0));
                    }
                    let start_pc = self.cur_pc()?;
                    let charge_idx = self.emit(Instr::charge_block(1));
                    let mut cache = HashMap::new();
                    let mut active = HashSet::new();
                    let mut state_dep = false;
                    let next_pin = if op_kind == crate::HostOperationKind::Task {
                        "completed"
                    } else {
                        "then"
                    };
                    let next = enqueue_edge(next_pin, &mut worklist, &mut queued);
                    let (host_outputs, commit_pc) = self.compile_host_op(
                        node,
                        *operation,
                        op_kind,
                        inputs,
                        outputs,
                        &mut cache,
                        &mut active,
                        &mut state_dep,
                        next.clone(),
                        true,
                    )?;
                    let weight = 1u16.saturating_add(cache.len().min(u16::MAX as usize) as u16);
                    self.code[charge_idx].a = weight;
                    // 精确以 `HostOp` 提交指令 PC 为闭区间右端：执行前 `pc <= commit_pc` 可回滚重算纯序言，
                    // 执行/挂起后 `frame.pc = commit_pc + 1`（或 `next_pc`）严格落在区间之外，杜绝误重放。
                    let end_pc = commit_pc;
                    if state_dep && end_pc > start_pc {
                        self.demand_regions.push(DemandRegion { start_pc, end_pc });
                    }
                    // 无论同步 HostCommand/HostQuery 还是挂起恢复后的 HostTask，末端无显式 Return 且匹配声明输出时均可隐式返回。
                    if next.is_none() && flat_owner.is_none() && !self.entry.outputs.is_empty() {
                        let ret_pc = self.cur_pc()?;
                        if self.try_emit_implicit_return(&host_outputs)? {
                            let desc_idx = self.host_ops.len() - 1;
                            self.host_ops[desc_idx].next_pc = ret_pc;
                            self.pending_host_op_patches.pop();
                        }
                    } else if op_kind != crate::HostOperationKind::Task
                        && next.is_none()
                        && let Some(owner_loop) = flat_owner.as_deref()
                    {
                        let jmp_pc = self.cur_pc()?;
                        self.emit_end_branch(Some(owner_loop))?;
                        let desc_idx = self.host_ops.len() - 1;
                        self.host_ops[desc_idx].next_pc = jmp_pc;
                        self.pending_host_op_patches.pop();
                    }
                }
                NodeKind::EmitEvent { .. } | NodeKind::WaitEvent { .. } => {
                    self.compile_event_node(
                        node,
                        &mut worklist,
                        &mut queued,
                        flat_owner.as_deref(),
                    )?;
                }
                NodeKind::CallTask { export, .. } => {
                    self.compile_call_task_node(
                        node,
                        *export,
                        &mut worklist,
                        &mut queued,
                        flat_owner.as_deref(),
                    )?;
                }
                NodeKind::ConsoleLog { .. } | NodeKind::PrintString => {
                    self.compile_message_node(
                        node,
                        &mut worklist,
                        &mut queued,
                        flat_owner.as_deref(),
                    )?;
                }
                NodeKind::ForEach { ty, body } => {
                    self.compile_foreach_node(node, ty, *body, &mut worklist, &mut queued)?;
                }
                NodeKind::SubscribePublicSignal { .. } | NodeKind::PublicCall { .. } => {
                    self.compile_public_exec_node(
                        node,
                        &mut worklist,
                        &mut queued,
                        flat_owner.as_deref(),
                    )?;
                }
                NodeKind::LibraryFunction { call } | NodeKind::LibraryTask { call } => {
                    if call.is_task() {
                        self.emit(Instr::new(Opcode::CheckSyncAsync, 0, 0, 0, 0));
                    }
                    let start_pc = self.cur_pc()?;
                    let charge_idx = self.emit(Instr::charge_block(1));
                    let mut cache = HashMap::new();
                    let mut active = HashSet::new();
                    let mut state_dep = false;
                    let then_pin = if call.is_task() { "completed" } else { "then" };
                    let then_target = enqueue_edge(then_pin, &mut worklist, &mut queued);
                    let failed_target = enqueue_edge("failed", &mut worklist, &mut queued);
                    let (lib_outputs, commit_pc) = self.compile_library_call(
                        node,
                        call,
                        &mut cache,
                        &mut active,
                        &mut state_dep,
                        then_target.clone(),
                        failed_target,
                        true,
                    )?;
                    let weight = 1u16.saturating_add(cache.len().min(u16::MAX as usize) as u16);
                    self.code[charge_idx].a = weight;
                    // 精确以 `LibraryCall` 提交指令 PC 为闭区间右端：执行前 `pc <= commit_pc` 可回滚重算纯序言，
                    // 执行/挂起后 `frame.pc` 越过 `commit_pc`，避免挂起恢复后误重放外部库调用。
                    let end_pc = commit_pc;
                    if state_dep && end_pc > start_pc {
                        self.demand_regions.push(DemandRegion { start_pc, end_pc });
                    }
                    if then_target.is_none()
                        && flat_owner.is_none()
                        && !self.entry.outputs.is_empty()
                    {
                        let ret_pc = self.cur_pc()?;
                        if self.try_emit_implicit_return(&lib_outputs)? {
                            let desc_idx = self.lib_calls.len() - 1;
                            self.lib_calls[desc_idx].then_pc = ret_pc;
                            if let Some((d, _, f)) = self.pending_lib_call_patches.pop() {
                                self.pending_lib_call_patches.push((
                                    d,
                                    LibPatchTarget::Resolved,
                                    f,
                                ));
                            }
                        }
                    } else if then_target.is_none()
                        && let Some(owner_loop) = flat_owner.as_deref()
                    {
                        let jmp_pc = self.cur_pc()?;
                        self.emit_end_branch(Some(owner_loop))?;
                        let desc_idx = self.lib_calls.len() - 1;
                        self.lib_calls[desc_idx].then_pc = jmp_pc;
                        if let Some((d, _, f)) = self.pending_lib_call_patches.pop() {
                            self.pending_lib_call_patches.push((
                                d,
                                LibPatchTarget::Resolved,
                                f,
                            ));
                        }
                    }
                }
                _ => return Err(Bail::unsupported("compiler")),
            }
        }

        // 统一回填所有跳转 PC 与续体/Switch 描述符 PC。
        self.patch_all_targets()?;
        Ok(())
    }

    fn compile_flow_control_node(
        &mut self,
        node: &Node,
        flow: &FlowControl,
        kind: ExecEntryKind,
        flat_owner: Option<&str>,
        worklist: &mut VecDeque<(String, ExecEntryKind)>,
        queued: &mut HashSet<(String, ExecEntryKind)>,
    ) -> Result<(), Bail> {
        let enqueue = |pin: &str,
                       wl: &mut VecDeque<(String, ExecEntryKind)>,
                       q: &mut HashSet<(String, ExecEntryKind)>|
         -> Option<(String, ExecEntryKind)> {
            let target_node = node.execution_outputs.get(pin)?;
            let target_kind = ExecEntryKind::from_pin(node.execution_input_pins.get(pin));
            let target = (target_node.clone(), target_kind);
            if q.insert(target.clone()) {
                wl.push_back(target.clone());
            }
            Some(target)
        };

        match flow {
            FlowControl::SwitchOnInt {
                start_index, cases, ..
            } => {
                let (sel_reg, sel_ty) =
                    self.emit_effect_input(node, "selection", &ValueType::Int, 1)?;
                let int_reg = self.emit_cast_if_needed(sel_reg, &sel_ty, &ValueType::Int)?;
                let case_targets: Vec<_> = cases
                    .iter()
                    .map(|role| enqueue(role, worklist, queued))
                    .collect();
                let default_target = enqueue("default", worklist, queued);
                let desc_idx = u16::try_from(self.switch_ints.len()).map_err(|_| Bail::overflow("table_u16"))?;
                self.switch_ints.push(SwitchIntDesc {
                    start_index: *start_index,
                    case_pcs: vec![0; case_targets.len()].into_boxed_slice(),
                    default_pc: 0,
                });
                self.pending_switch_int_patches.push((
                    desc_idx as usize,
                    case_targets,
                    default_target,
                ));
                self.emit(Instr::ab(Opcode::SwitchInt, int_reg, desc_idx));
                // Switch 若命中未连接分支，默认回退到末尾的 EndBranch/步进块。
            }
            FlowControl::SwitchOnString {
                case_sensitive,
                cases,
                ..
            } => {
                let (sel_reg, sel_ty) =
                    self.emit_effect_input(node, "selection", &ValueType::Str, 1)?;
                let str_reg = self.emit_cast_if_needed(sel_reg, &sel_ty, &ValueType::Str)?;
                let mut entries = Vec::with_capacity(cases.len());
                let mut targets = Vec::with_capacity(cases.len());
                for (role, label) in cases {
                    let key = if *case_sensitive {
                        label.clone()
                    } else {
                        label.to_lowercase()
                    };
                    entries.push((key, 0u32));
                    targets.push(enqueue(role, worklist, queued));
                }
                let default_target = enqueue("default", worklist, queued);
                let desc_idx = u16::try_from(self.switch_strs.len()).map_err(|_| Bail::overflow("table_u16"))?;
                self.switch_strs.push(SwitchStrDesc {
                    case_sensitive: *case_sensitive,
                    cases: entries.into_boxed_slice(),
                    default_pc: 0,
                });
                self.pending_switch_str_patches
                    .push((desc_idx as usize, targets, default_target));
                self.emit(Instr::ab(Opcode::SwitchStr, str_reg, desc_idx));
            }
            FlowControl::Sequence { outputs } => {
                self.emit(Instr::charge_block(1));
                let targets: Vec<_> = outputs
                    .iter()
                    .map(|role| enqueue(role, worklist, queued))
                    .collect();
                if targets.len() > 1 {
                    let remaining: Vec<_> = targets[1..].to_vec();
                    let desc_idx =
                        u16::try_from(self.seq_conts.len()).map_err(|_| Bail::overflow("table_u16"))?;
                    self.seq_conts.push(SeqContDesc {
                        remaining_pcs: vec![0; remaining.len()].into_boxed_slice(),
                    });
                    self.pending_seq_patches
                        .push((desc_idx as usize, remaining));
                    self.emit(Instr::ab(Opcode::PushSeqCont, desc_idx, 0));
                }
                let first = targets.into_iter().next().flatten();
                self.emit_branch_or_end(first, flat_owner)?;
            }
            FlowControl::ForLoop | FlowControl::ForLoopWithBreak => {
                let &(loop_id, idx_reg, last_reg) =
                    self.for_loop_regs.get(&node.id).ok_or(Bail::unsupported("compiler"))?;
                if kind == ExecEntryKind::Break {
                    self.emit(Instr::charge_block(1));
                    self.emit(Instr::ab(Opcode::BreakFor, loop_id, 0));
                    self.emit_end_branch(flat_owner)?;
                    return Ok(());
                }

                let start_pc = self.cur_pc()?;
                let charge_idx = self.emit(Instr::charge_block(1));
                let mut cache = HashMap::new();
                let mut active = HashSet::new();
                let mut state_dep = false;
                let (first_r, first_ty) = self.emit_pin_input(
                    node,
                    "first_index",
                    &ValueType::Int,
                    &mut cache,
                    &mut active,
                    &mut state_dep,
                )?;
                let (last_r, last_ty) = self.emit_pin_input(
                    node,
                    "last_index",
                    &ValueType::Int,
                    &mut cache,
                    &mut active,
                    &mut state_dep,
                )?;
                let first_i = self.emit_cast_if_needed(first_r, &first_ty, &ValueType::Int)?;
                let last_i = self.emit_cast_if_needed(last_r, &last_ty, &ValueType::Int)?;
                let weight = 1u16.saturating_add(cache.len().min(u16::MAX as usize) as u16);
                self.code[charge_idx].a = weight;
                let end_pc = self.cur_pc()?;
                if state_dep && end_pc > start_pc {
                    self.demand_regions.push(DemandRegion { start_pc, end_pc });
                }

                let &(eff_index_reg, _) = self
                    .effect_out_regs
                    .get(&(node.id.clone(), "index".into()))
                    .ok_or(Bail::unsupported("compiler"))?;
                let effect_slot = self.required_effect_slot(&node.id)?;

                let body_target = enqueue("loop_body", worklist, queued);
                let completed_target = enqueue("completed", worklist, queued);

                if self.flat_for_loops.contains(&node.id) {
                    // 平坦循环快路径：零续体栈压弹操作，循环步进仅需 4 条定长指令。
                    self.emit(Instr::ab(Opcode::Move, idx_reg, first_i));
                    self.emit(Instr::ab(Opcode::Move, last_reg, last_i));
                    self.emit(Instr::ab(Opcode::Move, eff_index_reg, idx_reg));
                    self.emit(Instr::ab(Opcode::MarkEffectReady, effect_slot, 0));

                    let cond_reg = self.alloc_temp()?;
                    // 若 first_index > last_index，直接跳到 completed。
                    self.emit(Instr::new(
                        Opcode::CmpI64,
                        encode_compare_mode(blueprint_definition::CompareMode::Greater),
                        cond_reg,
                        idx_reg,
                        last_reg,
                    ));
                    let skip_jmp = self.emit(Instr::jump_if_true(cond_reg, 0));
                    // 跳入循环体
                    self.emit_branch_or_end(body_target.clone(), Some(&node.id))?;

                    // 步进块（由循环体所有分支末尾直接跳来）
                    let step_pc = self.cur_pc()?;
                    self.flat_loop_step_labels.insert(node.id.clone(), step_pc);
                    self.emit(Instr::charge_block(1));
                    let done_reg = self.alloc_temp()?;
                    self.emit(Instr::new(
                        Opcode::CmpI64,
                        encode_compare_mode(blueprint_definition::CompareMode::GreaterEqual),
                        done_reg,
                        idx_reg,
                        last_reg,
                    ));
                    let exit_jmp = self.emit(Instr::jump_if_true(done_reg, 0));
                    self.emit(Instr::abc(Opcode::AddI64Imm, idx_reg, idx_reg, 1));
                    self.emit(Instr::ab(Opcode::Move, eff_index_reg, idx_reg));
                    self.emit_branch_or_end(body_target, Some(&node.id))?;

                    // 循环结束出口
                    let done_pc = self.cur_pc()?;
                    self.code[skip_jmp].patch_jump(done_pc);
                    self.code[exit_jmp].patch_jump(done_pc);
                    self.emit_branch_or_end(completed_target, flat_owner)?;
                } else {
                    // 通用续体路径：支持任意嵌套循环、Sequence 与 ForLoopWithBreak。
                    self.emit(Instr::ab(Opcode::Move, idx_reg, first_i));
                    self.emit(Instr::ab(Opcode::Move, last_reg, last_i));
                    let desc_idx =
                        u16::try_from(self.for_conts.len()).map_err(|_| Bail::overflow("table_u16"))?;
                    self.for_conts.push(ForContDesc {
                        loop_id,
                        first_reg: idx_reg,
                        last_reg,
                        index_reg: eff_index_reg,
                        effect_slot,
                        body_pc: 0,
                        completed_pc: 0,
                    });
                    self.pending_for_patches.push((
                        desc_idx as usize,
                        body_target,
                        completed_target,
                    ));
                    self.emit(Instr::ab(Opcode::EnterForCont, desc_idx, 0));
                }
            }
            FlowControl::WhileLoop => {
                let head_pc = self.cur_pc()?;
                let (cond_reg, cond_ty) =
                    self.emit_effect_input(node, "condition", &ValueType::Bool, 1)?;
                let bool_reg = self.emit_cast_if_needed(cond_reg, &cond_ty, &ValueType::Bool)?;
                let body_target = enqueue("loop_body", worklist, queued);
                let completed_target = enqueue("completed", worklist, queued);

                // EnterWhileCont：若 bool_reg 为真则压入回跳至 head_pc 的续体并顺序执行，否则跳至 false_pc。
                let while_idx = self.emit(Instr::new(
                    Opcode::EnterWhileCont,
                    0,
                    bool_reg,
                    (head_pc & 0xFFFF) as u16,
                    (head_pc >> 16) as u16,
                ));
                let _ = while_idx;
                let jif_idx = self.emit(Instr::jump_if_false(bool_reg, 0));
                self.emit_branch_or_end(body_target, flat_owner)?;
                let done_pc = self.cur_pc()?;
                self.code[jif_idx].patch_jump(done_pc);
                self.emit_branch_or_end(completed_target, flat_owner)?;
            }
            FlowControl::DoN
            | FlowControl::DoOnce
            | FlowControl::FlipFlop
            | FlowControl::Gate
            | FlowControl::MultiGate { .. } => {
                self.compile_stateful_flow_node(node, flow, kind, worklist, queued)?;
            }
        }
        Ok(())
    }

    pub(super) fn emit_branch_or_end(
        &mut self,
        target: Option<(String, ExecEntryKind)>,
        flat_owner: Option<&str>,
    ) -> Result<(), Bail> {
        if let Some(target) = target {
            let idx = self.emit(Instr::jump(0));
            self.pending_jumps.push((idx, target));
        } else {
            self.emit_end_branch(flat_owner)?;
        }
        Ok(())
    }

    pub(super) fn emit_end_branch(&mut self, flat_owner: Option<&str>) -> Result<(), Bail> {
        if let Some(loop_id) = flat_owner {
            let idx = self.emit(Instr::jump(0));
            self.pending_flat_step_jumps.push((idx, loop_id.to_owned()));
        } else {
            let allow_implicit_void = u8::from(self.entry.outputs.is_empty());
            self.emit(Instr::new(Opcode::EndBranch, allow_implicit_void, 0, 0, 0));
        }
        Ok(())
    }

    fn patch_all_targets(&mut self) -> Result<(), Bail> {
        // 在字节码末尾放置一个公共 EndBranch 桩，供 Switch/For/Sequence 未连接分支统一落脚。
        let common_end_pc = self.cur_pc()?;
        let allow_implicit_void = u8::from(self.entry.outputs.is_empty());
        self.emit(Instr::new(Opcode::EndBranch, allow_implicit_void, 0, 0, 0));

        let resolve = |target: &Option<(String, ExecEntryKind)>,
                       labels: &HashMap<(String, ExecEntryKind), u32>|
         -> Result<u32, Bail> {
            match target {
                Some(key) => labels.get(key).copied().ok_or(Bail::unsupported("compiler")),
                None => Ok(common_end_pc),
            }
        };

        for (instr_idx, target) in std::mem::take(&mut self.pending_jumps) {
            let pc = self.labels.get(&target).copied().ok_or(Bail::unsupported("compiler"))?;
            self.code[instr_idx].patch_jump(pc);
        }

        for (instr_idx, loop_id) in std::mem::take(&mut self.pending_flat_step_jumps) {
            let pc = self
                .flat_loop_step_labels
                .get(&loop_id)
                .copied()
                .ok_or(Bail::unsupported("compiler"))?;
            self.code[instr_idx].patch_jump(pc);
        }

        for (desc_idx, body, completed) in std::mem::take(&mut self.pending_for_patches) {
            self.for_conts[desc_idx].body_pc = resolve(&body, &self.labels)?;
            self.for_conts[desc_idx].completed_pc = resolve(&completed, &self.labels)?;
        }

        for (desc_idx, targets) in std::mem::take(&mut self.pending_seq_patches) {
            for (slot, target) in targets.iter().enumerate() {
                self.seq_conts[desc_idx].remaining_pcs[slot] = resolve(target, &self.labels)?;
            }
        }

        for (desc_idx, cases, default_t) in std::mem::take(&mut self.pending_switch_int_patches) {
            for (slot, target) in cases.iter().enumerate() {
                self.switch_ints[desc_idx].case_pcs[slot] = resolve(target, &self.labels)?;
            }
            self.switch_ints[desc_idx].default_pc = resolve(&default_t, &self.labels)?;
        }

        for (desc_idx, cases, default_t) in std::mem::take(&mut self.pending_switch_str_patches) {
            for (slot, target) in cases.iter().enumerate() {
                self.switch_strs[desc_idx].cases[slot].1 = resolve(target, &self.labels)?;
            }
            self.switch_strs[desc_idx].default_pc = resolve(&default_t, &self.labels)?;
        }

        for (desc_idx, outputs) in std::mem::take(&mut self.pending_stateful_patches) {
            for (slot, target) in outputs.iter().enumerate() {
                self.stateful_flows[desc_idx].output_pcs[slot] = resolve(target, &self.labels)?;
            }
            self.stateful_flows[desc_idx].fallthrough_pc = common_end_pc;
        }

        for (desc_idx, completed) in std::mem::take(&mut self.pending_delay_patches) {
            self.delays[desc_idx].completed_pc = resolve(&completed, &self.labels)?;
        }

        for (desc_idx, update, finished, events) in
            std::mem::take(&mut self.pending_timeline_patches)
        {
            self.timelines[desc_idx].update_pc = resolve(&update, &self.labels)?;
            self.timelines[desc_idx].finished_pc = resolve(&finished, &self.labels)?;
            self.timelines[desc_idx].fallthrough_pc = common_end_pc;
            for (slot, target) in events.iter().enumerate() {
                self.timelines[desc_idx].event_pcs[slot].1 = resolve(target, &self.labels)?;
            }
        }

        for (desc_idx, next) in std::mem::take(&mut self.pending_host_op_patches) {
            self.host_ops[desc_idx].next_pc = resolve(&next, &self.labels)?;
        }

        for (desc_idx, next) in std::mem::take(&mut self.pending_event_patches) {
            self.events[desc_idx].next_pc = resolve(&next, &self.labels)?;
        }

        for (desc_idx, completed) in std::mem::take(&mut self.pending_foreach_patches) {
            self.for_eaches[desc_idx].completed_pc = resolve(&completed, &self.labels)?;
        }

        for (desc_idx, completed) in std::mem::take(&mut self.pending_public_call_patches) {
            self.public_calls[desc_idx].completed_pc = resolve(&completed, &self.labels)?;
        }

        for (desc_idx, then_t, failed_t) in std::mem::take(&mut self.pending_lib_call_patches) {
            match then_t {
                LibPatchTarget::Resolved => {}
                LibPatchTarget::Unconnected => self.lib_calls[desc_idx].then_pc = common_end_pc,
                LibPatchTarget::Label(key) => {
                    self.lib_calls[desc_idx].then_pc =
                        self.labels.get(&key).copied().ok_or(Bail::unsupported("compiler"))?;
                }
            }
            match failed_t {
                LibPatchTarget::Resolved => {}
                LibPatchTarget::Unconnected => self.lib_calls[desc_idx].failed_pc = common_end_pc,
                LibPatchTarget::Label(key) => {
                    self.lib_calls[desc_idx].failed_pc =
                        self.labels.get(&key).copied().ok_or(Bail::unsupported("compiler"))?;
                }
            }
        }

        Ok(())
    }

    /// 求值单个执行节点的单个数据输入引脚，并按实际参与的纯节点数回填基本块步数权重。
    pub(super) fn emit_effect_input(
        &mut self,
        node: &Node,
        pin: &str,
        expected: &ValueType,
        base_steps: u16,
    ) -> Result<(u16, ValueType), Bail> {
        let start_pc = self.cur_pc()?;
        let charge_idx = self.emit(Instr::charge_block(base_steps));
        let mut cache = HashMap::new();
        let mut active = HashSet::new();
        let mut state_dep = false;
        let result =
            self.emit_pin_input(node, pin, expected, &mut cache, &mut active, &mut state_dep)?;
        let weight = base_steps.saturating_add(cache.len().min(u16::MAX as usize) as u16);
        self.code[charge_idx].a = weight;
        let end_pc = self.cur_pc()?;
        if state_dep && end_pc > start_pc {
            self.demand_regions.push(DemandRegion { start_pc, end_pc });
        }
        Ok(result)
    }

    /// 发射同步函数调用（供执行流 `CallFunction` 与纯数据 `CallFunction` 共享）。
    fn emit_call_function_effect(
        &mut self,
        node: &Node,
        export: blueprint_definition::ExportId,
        purity: FunctionPurity,
        cache: &mut HashMap<(String, String), (u16, ValueType)>,
        active: &mut HashSet<String>,
        state_dep: &mut bool,
    ) -> Result<(Vec<(String, u16, ValueType)>, u32), Bail> {
        let callee_key = EntryKey::Function(export);
        let callee_chunk = *self.entry_index.get(&callee_key).ok_or(Bail::unsupported("compiler"))?;
        let callee_entry = self
            .program
            .entries
            .get(&callee_key)
            .ok_or(Bail::unsupported("compiler"))?;

        let mut arg_regs = Vec::with_capacity(callee_entry.inputs.len());
        let mut arg_types = Vec::with_capacity(callee_entry.inputs.len());
        for port in &callee_entry.inputs {
            let port_key = port.id.to_string();
            let pin = if node.inputs.contains_key(&port_key) {
                port_key.as_str()
            } else {
                port.name.as_str()
            };
            let (r, ty) = self.emit_pin_input(node, pin, &port.ty, cache, active, state_dep)?;
            let casted = self.emit_cast_if_needed(r, &ty, &port.ty)?;
            arg_regs.push(casted);
            arg_types.push(port.ty.clone());
        }

        let mut dst_regs = Vec::with_capacity(callee_entry.outputs.len());
        let mut out_pairs = Vec::with_capacity(callee_entry.outputs.len());
        for port in &callee_entry.outputs {
            let port_key = port.id.to_string();
            let dst = if let Some(&(eff_reg, _)) = self
                .effect_out_regs
                .get(&(node.id.clone(), port_key.clone()))
            {
                eff_reg
            } else {
                self.alloc_temp()?
            };
            dst_regs.push(dst);
            out_pairs.push((port_key, dst, port.ty.clone()));
        }

        let desc_idx = u16::try_from(self.fn_calls.len()).map_err(|_| Bail::overflow("table_u16"))?;
        self.fn_calls.push(FnCallDesc {
            callee_chunk,
            pure_call: purity == FunctionPurity::Pure,
            arg_regs: arg_regs.into_boxed_slice(),
            arg_types: arg_types.into_boxed_slice(),
            dst_regs: dst_regs.into_boxed_slice(),
        });
        let fn_effect_slot = self.effect_slots.get(&node.id).copied().unwrap_or(u16::MAX);
        self.record_debug_point(&node.id, crate::DebugPhase::BeforeEffect, fn_effect_slot)?;
        let call_pc = self.cur_pc()?;
        self.emit(Instr::ab(Opcode::CallFn, desc_idx, 0));

        if let Some(&slot) = self.effect_slots.get(&node.id) {
            self.emit(Instr::ab(Opcode::MarkEffectReady, slot, 0));
        }
        self.record_debug_point(&node.id, crate::DebugPhase::AfterEffect, fn_effect_slot)?;
        *state_dep = true;
        Ok((out_pairs, call_pc))
    }

    /// 读取当前节点的指定输入引脚：若已连接则求值上游节点，否则应用节点默认回退值或发射 Trap。
    pub(super) fn emit_pin_input(
        &mut self,
        node: &Node,
        pin: &str,
        expected: &ValueType,
        cache: &mut HashMap<(String, String), (u16, ValueType)>,
        active: &mut HashSet<String>,
        state_dep: &mut bool,
    ) -> Result<(u16, ValueType), Bail> {
        if let Some((src_id, src_pin)) = node.inputs.get(pin) {
            let (reg, ty) = self.emit_pure_node(src_id, src_pin, cache, active, state_dep)?;
            let slot = self.effect_slots.get(&node.id).copied().unwrap_or(u16::MAX);
            self.record_debug_pin(&node.id, pin, true, reg, slot);
            // 上游纯节点可能推进了 pc_to_node，此处立刻把当前 PC 归属恢复给父节点，确保父节点自身指令精确溯源。
            self.record_pc_node(&node.id)?;
            return Ok((reg, ty));
        }

        // 处理与旧执行器一致的未连接默认引脚语义。
        if let NodeKind::FlowControl(flow) = &node.kind
            && let Some(default_val) = flow.default_input(pin)
        {
            return self.emit_const_value(&default_val);
        }
        if matches!(node.kind, NodeKind::Timeline(_)) && pin == "new_time" {
            return self.emit_const_value(&Value::Float(0.0));
        }
        if matches!(node.kind, NodeKind::NearlyEqual) && pin == "tolerance" {
            return self.emit_const_value(&Value::Float(1e-4));
        }
        if matches!(node.kind, NodeKind::Clamp) && (pin == "min" || pin == "max") {
            let v = if pin == "min" { 0.0 } else { 1.0 };
            return self.emit_const_value(&Value::Float(v));
        }
        if *expected == ValueType::Any {
            let r = self.alloc_temp()?;
            self.emit(Instr::ab(Opcode::LoadNone, r, 0));
            return Ok((r, ValueType::None));
        }

        let err = self.intern_trap(format!("required input {}.{pin} is unconnected", node.id))?;
        self.emit(Instr::ab(Opcode::Trap, err, 0));
        let dummy = self.alloc_temp()?;
        Ok((dummy, expected.clone()))
    }

    fn emit_const_value(&mut self, value: &Value) -> Result<(u16, ValueType), Bail> {
        let dst = self.alloc_temp()?;
        let ty = value.value_type();
        match value {
            Value::None => {
                self.emit(Instr::ab(Opcode::LoadNone, dst, 0));
            }
            Value::Bool(b) => {
                self.emit(Instr::new(Opcode::LoadBool, u8::from(*b), dst, 0, 0));
            }
            Value::Array(_) | Value::Struct(_) | Value::Enum(_) => {
                let k = self.intern_const(VmVal::from_value(value.clone()))?;
                let ty_idx = self.intern_type(ty.clone())?;
                self.emit(Instr::abc(Opcode::LoadTypedConst, dst, k, ty_idx));
            }
            _ => {
                let k = self.intern_const(VmVal::from_value(value.clone()))?;
                self.emit(Instr::ab(Opcode::LoadConst, dst, k));
            }
        }
        Ok((dst, ty))
    }

    /// 递归按拓扑序线性化一个上游数据节点（带 DAG 共享缓存、环检测与静态类型特化）。
    fn emit_pure_node(
        &mut self,
        node_id: &str,
        out_pin: &str,
        cache: &mut HashMap<(String, String), (u16, ValueType)>,
        active: &mut HashSet<String>,
        state_dep: &mut bool,
    ) -> Result<(u16, ValueType), Bail> {
        let cache_key = (node_id.to_owned(), out_pin.to_owned());
        if let Some(hit) = cache.get(&cache_key) {
            return Ok(hit.clone());
        }

        let Some(node) = self.graph.nodes.get(node_id) else {
            let err = self.intern_trap("input source is missing".into())?;
            self.emit(Instr::ab(Opcode::Trap, err, 0));
            let dummy = self.alloc_temp()?;
            return Ok((dummy, ValueType::Any));
        };

        // 若上游是有执行流的 Effect 节点，直接读取其持久输出寄存器（并校验是否已执行）。
        if node.kind.is_effect() {
            if let Some((eff_reg, eff_ty)) = self
                .effect_out_regs
                .get(&(node_id.to_owned(), out_pin.to_owned()))
                .cloned()
            {
                let slot = self.required_effect_slot(node_id)?;
                self.emit(Instr::ab(Opcode::CheckEffectReady, slot, 0));
                return Ok((eff_reg, eff_ty));
            }
            let err = self.intern_trap("flow result output is missing".into())?;
            self.emit(Instr::ab(Opcode::Trap, err, 0));
            let dummy = self.alloc_temp()?;
            return Ok((dummy, ValueType::Any));
        }

        // 模块级编译工作量计数，防止共享 Select DAG 在多分支下指数级重复展开。
        self.budget.charge_work(1)?;
        self.budget.check_chunk_instrs(self.code.len())?;

        // 防止极端超深纯 DAG 触发编译期递归爆栈，超限时优雅回退旧解释器。
        if active.len() >= 128 {
            return Err(Bail::unsupported("compiler"));
        }
        if !active.insert(node_id.to_owned()) {
            let err = self.intern_trap("data evaluation cycle".into())?;
            self.emit(Instr::ab(Opcode::Trap, err, 0));
            let dummy = self.alloc_temp()?;
            return Ok((dummy, ValueType::Any));
        }

        self.record_pc_node(node_id)?;
        self.record_debug_point(node_id, crate::DebugPhase::BeforeNode, u16::MAX)?;
        let res = self.emit_pure_node_inner(node, out_pin, cache, active, state_dep)?;
        self.record_debug_pin(node_id, out_pin, false, res.0, u16::MAX);
        active.remove(node_id);
        cache.insert(cache_key, res.clone());
        Ok(res)
    }

    fn emit_pure_node_inner(
        &mut self,
        node: &Node,
        out_pin: &str,
        cache: &mut HashMap<(String, String), (u16, ValueType)>,
        active: &mut HashSet<String>,
        state_dep: &mut bool,
    ) -> Result<(u16, ValueType), Bail> {
        match &node.kind {
            NodeKind::Const { value } => {
                if matches!(value, Value::Array(_) | Value::Struct(_) | Value::Enum(_)) {
                    let dst = self.alloc_temp()?;
                    let expected_ty = node
                        .output_types
                        .get("out")
                        .cloned()
                        .unwrap_or_else(|| value.value_type());
                    let k = self.intern_const(VmVal::from_value(value.clone()))?;
                    let ty_idx = self.intern_type(expected_ty.clone())?;
                    self.emit(Instr::abc(Opcode::LoadTypedConst, dst, k, ty_idx));
                    Ok((dst, expected_ty))
                } else {
                    self.emit_const_value(value)
                }
            }
            NodeKind::Input { name, ty } => {
                if let Some((reg, src_ty)) = self
                    .input_regs_by_port
                    .get(name)
                    .or_else(|| self.input_regs_by_name.get(name))
                    .cloned()
                {
                    let casted = self.emit_cast_if_needed(reg, &src_ty, ty)?;
                    Ok((casted, ty.clone()))
                } else {
                    let err = self.intern_trap(format!("missing input {name}"))?;
                    self.emit(Instr::ab(Opcode::Trap, err, 0));
                    let dummy = self.alloc_temp()?;
                    Ok((dummy, ty.clone()))
                }
            }
            NodeKind::GetLocal { variable, ty } => {
                *state_dep = true;
                if let Some((reg, src_ty)) = self.local_regs.get(variable).cloned() {
                    let casted = self.emit_cast_if_needed(reg, &src_ty, ty)?;
                    Ok((casted, ty.clone()))
                } else {
                    let err = self.intern_trap("local is outside current frame graph".into())?;
                    self.emit(Instr::ab(Opcode::Trap, err, 0));
                    let dummy = self.alloc_temp()?;
                    Ok((dummy, ty.clone()))
                }
            }
            NodeKind::GetVariable { variable, ty } => {
                *state_dep = true;
                let dst = self.alloc_temp()?;
                let desc_idx = u16::try_from(self.vars.len()).map_err(|_| Bail::overflow("table_u16"))?;
                self.vars.push(VarDesc {
                    variable: *variable,
                    ty: ty.clone(),
                    eff_reg: None,
                    effect_slot: None,
                });
                self.emit(Instr::ab(Opcode::GetVar, dst, desc_idx));
                Ok((dst, ty.clone()))
            }
            NodeKind::Add | NodeKind::Subtract | NodeKind::Mul => {
                let (lr, lt) =
                    self.emit_pin_input(node, "lhs", &ValueType::Any, cache, active, state_dep)?;
                let (rr, rt) =
                    self.emit_pin_input(node, "rhs", &ValueType::Any, cache, active, state_dep)?;
                let dst = self.alloc_temp()?;
                match (&lt, &rt) {
                    (ValueType::Int, ValueType::Int) => {
                        let op = match node.kind {
                            NodeKind::Add => Opcode::AddI64,
                            NodeKind::Subtract => Opcode::SubI64,
                            _ => Opcode::MulI64,
                        };
                        self.emit(Instr::abc(op, dst, lr, rr));
                        Ok((dst, ValueType::Int))
                    }
                    (ValueType::Float | ValueType::Int, ValueType::Float | ValueType::Int) => {
                        let lf = self.emit_cast_if_needed(lr, &lt, &ValueType::Float)?;
                        let rf = self.emit_cast_if_needed(rr, &rt, &ValueType::Float)?;
                        let op = match node.kind {
                            NodeKind::Add => Opcode::AddF64,
                            NodeKind::Subtract => Opcode::SubF64,
                            _ => Opcode::MulF64,
                        };
                        self.emit(Instr::abc(op, dst, lf, rf));
                        Ok((dst, ValueType::Float))
                    }
                    _ => {
                        let op = match node.kind {
                            NodeKind::Add => Opcode::AddAny,
                            NodeKind::Subtract => Opcode::SubAny,
                            _ => Opcode::MulAny,
                        };
                        self.emit(Instr::abc(op, dst, lr, rr));
                        Ok((dst, ValueType::Any))
                    }
                }
            }
            NodeKind::Divide => {
                let (lr, lt) =
                    self.emit_pin_input(node, "lhs", &ValueType::Any, cache, active, state_dep)?;
                let (rr, rt) =
                    self.emit_pin_input(node, "rhs", &ValueType::Any, cache, active, state_dep)?;
                let dst = self.alloc_temp()?;
                if matches!(lt, ValueType::Float | ValueType::Int)
                    && matches!(rt, ValueType::Float | ValueType::Int)
                {
                    let lf = self.emit_cast_if_needed(lr, &lt, &ValueType::Float)?;
                    let rf = self.emit_cast_if_needed(rr, &rt, &ValueType::Float)?;
                    self.emit(Instr::abc(Opcode::DivF64, dst, lf, rf));
                } else {
                    self.emit(Instr::abc(Opcode::DivAny, dst, lr, rr));
                }
                Ok((dst, ValueType::Float))
            }
            NodeKind::Compare { mode } => {
                let (lr, lt) =
                    self.emit_pin_input(node, "lhs", &ValueType::Any, cache, active, state_dep)?;
                let (rr, rt) =
                    self.emit_pin_input(node, "rhs", &ValueType::Any, cache, active, state_dep)?;
                let dst = self.alloc_temp()?;
                let bits = encode_compare_mode(*mode);
                match (&lt, &rt) {
                    (ValueType::Int, ValueType::Int) => {
                        self.emit(Instr::new(Opcode::CmpI64, bits, dst, lr, rr));
                    }
                    (ValueType::Float | ValueType::Int, ValueType::Float | ValueType::Int) => {
                        let lf = self.emit_cast_if_needed(lr, &lt, &ValueType::Float)?;
                        let rf = self.emit_cast_if_needed(rr, &rt, &ValueType::Float)?;
                        self.emit(Instr::new(Opcode::CmpF64, bits, dst, lf, rf));
                    }
                    _ => {
                        self.emit(Instr::new(Opcode::CmpAny, bits, dst, lr, rr));
                    }
                }
                Ok((dst, ValueType::Bool))
            }
            NodeKind::Equal => {
                let (lr, _) =
                    self.emit_pin_input(node, "lhs", &ValueType::Any, cache, active, state_dep)?;
                let (rr, _) =
                    self.emit_pin_input(node, "rhs", &ValueType::Any, cache, active, state_dep)?;
                let dst = self.alloc_temp()?;
                self.emit(Instr::abc(Opcode::EqualAny, dst, lr, rr));
                Ok((dst, ValueType::Bool))
            }
            NodeKind::Less => {
                let (lr, lt) =
                    self.emit_pin_input(node, "lhs", &ValueType::Any, cache, active, state_dep)?;
                let (rr, rt) =
                    self.emit_pin_input(node, "rhs", &ValueType::Any, cache, active, state_dep)?;
                let dst = self.alloc_temp()?;
                let bits = encode_compare_mode(blueprint_definition::CompareMode::Less);
                match (&lt, &rt) {
                    (ValueType::Int, ValueType::Int) => {
                        // 双整数走精确 i64 比较，消除 2^53+1 附近转 f64 的精度丢失，与 Compare(Less) 对齐。
                        self.emit(Instr::new(Opcode::CmpI64, bits, dst, lr, rr));
                    }
                    (ValueType::Float | ValueType::Int, ValueType::Float | ValueType::Int) => {
                        let lf = self.emit_cast_if_needed(lr, &lt, &ValueType::Float)?;
                        let rf = self.emit_cast_if_needed(rr, &rt, &ValueType::Float)?;
                        self.emit(Instr::new(Opcode::CmpF64, bits, dst, lf, rf));
                    }
                    _ => {
                        self.emit(Instr::abc(Opcode::LessAny, dst, lr, rr));
                    }
                }
                Ok((dst, ValueType::Bool))
            }
            NodeKind::Not => {
                let (r, ty) =
                    self.emit_pin_input(node, "in", &ValueType::Bool, cache, active, state_dep)?;
                let br = self.emit_cast_if_needed(r, &ty, &ValueType::Bool)?;
                let dst = self.alloc_temp()?;
                self.emit(Instr::ab(Opcode::NotBool, dst, br));
                Ok((dst, ValueType::Bool))
            }
            NodeKind::And => {
                let (lr, lt) =
                    self.emit_pin_input(node, "lhs", &ValueType::Bool, cache, active, state_dep)?;
                let lb = self.emit_cast_if_needed(lr, &lt, &ValueType::Bool)?;
                let dst = self.alloc_temp()?;
                self.emit(Instr::ab(Opcode::Move, dst, lb));
                let skip = self.emit(Instr::jump_if_false(dst, 0));
                // 短路右侧在局部缓存快照内求值，并按分支新增纯节点数独立计费。
                let branch_charge = self.emit(Instr::charge_block(0));
                let base_cached = cache.len();
                let mut rhs_cache = cache.clone();
                let (rr, rt) = self.emit_pin_input(
                    node,
                    "rhs",
                    &ValueType::Bool,
                    &mut rhs_cache,
                    active,
                    state_dep,
                )?;
                let added = rhs_cache.len().saturating_sub(base_cached).min(u16::MAX as usize) as u16;
                self.code[branch_charge].a = added;
                let rb = self.emit_cast_if_needed(rr, &rt, &ValueType::Bool)?;
                self.emit(Instr::ab(Opcode::Move, dst, rb));
                let end_pc = self.cur_pc()?;
                self.code[skip].patch_jump(end_pc);
                Ok((dst, ValueType::Bool))
            }
            NodeKind::Or => {
                let (lr, lt) =
                    self.emit_pin_input(node, "lhs", &ValueType::Bool, cache, active, state_dep)?;
                let lb = self.emit_cast_if_needed(lr, &lt, &ValueType::Bool)?;
                let dst = self.alloc_temp()?;
                self.emit(Instr::ab(Opcode::Move, dst, lb));
                let skip = self.emit(Instr::jump_if_true(dst, 0));
                let branch_charge = self.emit(Instr::charge_block(0));
                let base_cached = cache.len();
                let mut rhs_cache = cache.clone();
                let (rr, rt) = self.emit_pin_input(
                    node,
                    "rhs",
                    &ValueType::Bool,
                    &mut rhs_cache,
                    active,
                    state_dep,
                )?;
                let added = rhs_cache.len().saturating_sub(base_cached).min(u16::MAX as usize) as u16;
                self.code[branch_charge].a = added;
                let rb = self.emit_cast_if_needed(rr, &rt, &ValueType::Bool)?;
                self.emit(Instr::ab(Opcode::Move, dst, rb));
                let end_pc = self.cur_pc()?;
                self.code[skip].patch_jump(end_pc);
                Ok((dst, ValueType::Bool))
            }
            NodeKind::Select | NodeKind::Conditional => {
                let (cr, ct) = self.emit_pin_input(
                    node,
                    "condition",
                    &ValueType::Bool,
                    cache,
                    active,
                    state_dep,
                )?;
                let cb = self.emit_cast_if_needed(cr, &ct, &ValueType::Bool)?;
                let dst = self.alloc_temp()?;
                let (true_pin, false_pin) = if matches!(node.kind, NodeKind::Select) {
                    ("true_value", "false_value")
                } else {
                    ("true", "false")
                };
                let base_cached = cache.len();
                let jif = self.emit(Instr::jump_if_false(cb, 0));
                let t_charge = self.emit(Instr::charge_block(0));
                let mut true_cache = cache.clone();
                let (tr, tt) = self.emit_pin_input(
                    node,
                    true_pin,
                    &ValueType::Any,
                    &mut true_cache,
                    active,
                    state_dep,
                )?;
                self.code[t_charge].a =
                    true_cache.len().saturating_sub(base_cached).min(u16::MAX as usize) as u16;
                self.emit(Instr::ab(Opcode::Move, dst, tr));
                let jend = self.emit(Instr::jump(0));

                let false_pc = self.cur_pc()?;
                self.code[jif].patch_jump(false_pc);
                let f_charge = self.emit(Instr::charge_block(0));
                let mut false_cache = cache.clone();
                let (fr, ft) = self.emit_pin_input(
                    node,
                    false_pin,
                    &ValueType::Any,
                    &mut false_cache,
                    active,
                    state_dep,
                )?;
                self.code[f_charge].a =
                    false_cache.len().saturating_sub(base_cached).min(u16::MAX as usize) as u16;
                self.emit(Instr::ab(Opcode::Move, dst, fr));

                let end_pc = self.cur_pc()?;
                self.code[jend].patch_jump(end_pc);
                let out_ty = if tt == ft { tt } else { ValueType::Any };
                Ok((dst, out_ty))
            }
            NodeKind::SelectInt => {
                let (ir, it) =
                    self.emit_pin_input(node, "index", &ValueType::Int, cache, active, state_dep)?;
                let idx_reg = self.emit_cast_if_needed(ir, &it, &ValueType::Int)?;
                let dst = self.alloc_temp()?;
                let mut end_jumps = Vec::new();
                let mut common_ty: Option<ValueType> = None;
                let base_cached = cache.len();

                // 仅对实际连接了的 option_0..option_3 生成比较与短路分支，未命中落入 default。
                for opt_idx in 0..4i64 {
                    let pin = match opt_idx {
                        0 => "option_0",
                        1 => "option_1",
                        2 => "option_2",
                        _ => "option_3",
                    };
                    if !node.inputs.contains_key(pin) {
                        continue;
                    }
                    let (k_reg, _) = self.emit_const_value(&Value::Int(opt_idx))?;
                    let cmp_reg = self.alloc_temp()?;
                    self.emit(Instr::new(
                        Opcode::CmpI64,
                        encode_compare_mode(blueprint_definition::CompareMode::Equal),
                        cmp_reg,
                        idx_reg,
                        k_reg,
                    ));
                    let skip = self.emit(Instr::jump_if_false(cmp_reg, 0));
                    let b_charge = self.emit(Instr::charge_block(0));
                    let mut branch_cache = cache.clone();
                    let (vr, vt) = self.emit_pin_input(
                        node,
                        pin,
                        &ValueType::Any,
                        &mut branch_cache,
                        active,
                        state_dep,
                    )?;
                    self.code[b_charge].a =
                        branch_cache.len().saturating_sub(base_cached).min(u16::MAX as usize) as u16;
                    self.emit(Instr::ab(Opcode::Move, dst, vr));
                    end_jumps.push(self.emit(Instr::jump(0)));
                    common_ty = Some(match common_ty {
                        None => vt,
                        Some(prev) if prev == vt => prev,
                        Some(_) => ValueType::Any,
                    });
                    let next_pc = self.cur_pc()?;
                    self.code[skip].patch_jump(next_pc);
                }
                let def_charge = self.emit(Instr::charge_block(0));
                let mut def_cache = cache.clone();
                let (dr, dt) = self.emit_pin_input(
                    node,
                    "default",
                    &ValueType::Any,
                    &mut def_cache,
                    active,
                    state_dep,
                )?;
                self.code[def_charge].a =
                    def_cache.len().saturating_sub(base_cached).min(u16::MAX as usize) as u16;
                self.emit(Instr::ab(Opcode::Move, dst, dr));
                let out_ty = match common_ty {
                    None => dt,
                    Some(prev) if prev == dt => prev,
                    Some(_) => ValueType::Any,
                };
                let end_pc = self.cur_pc()?;
                for j in end_jumps {
                    self.code[j].patch_jump(end_pc);
                }
                Ok((dst, out_ty))
            }
            NodeKind::NearlyEqual => {
                let (ar, _) =
                    self.emit_pin_input(node, "lhs", &ValueType::Any, cache, active, state_dep)?;
                let (br, _) =
                    self.emit_pin_input(node, "rhs", &ValueType::Any, cache, active, state_dep)?;
                let (tr, _) = self.emit_pin_input(
                    node,
                    "tolerance",
                    &ValueType::Any,
                    cache,
                    active,
                    state_dep,
                )?;
                let dst = self.alloc_temp()?;
                let t_idx = self.push_ternary([ar, br, tr])?;
                self.emit(Instr::ab(Opcode::NearlyEqF64, dst, t_idx));
                Ok((dst, ValueType::Bool))
            }
            NodeKind::Clamp => {
                let (vr, _) =
                    self.emit_pin_input(node, "value", &ValueType::Any, cache, active, state_dep)?;
                let (lo, _) =
                    self.emit_pin_input(node, "min", &ValueType::Any, cache, active, state_dep)?;
                let (hi, _) =
                    self.emit_pin_input(node, "max", &ValueType::Any, cache, active, state_dep)?;
                let dst = self.alloc_temp()?;
                let t_idx = self.push_ternary([vr, lo, hi])?;
                self.emit(Instr::ab(Opcode::ClampF64, dst, t_idx));
                Ok((dst, ValueType::Float))
            }
            NodeKind::Cast { ty } => {
                let (r, src_ty) =
                    self.emit_pin_input(node, "in", &ValueType::Any, cache, active, state_dep)?;
                // 显式 Cast 节点直接走 `cast_to`（不拦截 `can_cast_from`，与旧引擎对齐）。
                let casted = self.emit_explicit_cast(r, &src_ty, ty)?;
                Ok((casted, ty.clone()))
            }
            NodeKind::Append => {
                let (ar, _) =
                    self.emit_pin_input(node, "a", &ValueType::Any, cache, active, state_dep)?;
                let (br, _) =
                    self.emit_pin_input(node, "b", &ValueType::Any, cache, active, state_dep)?;
                let dst = self.alloc_temp()?;
                self.emit(Instr::abc(Opcode::AppendStr, dst, ar, br));
                Ok((dst, ValueType::Str))
            }
            NodeKind::FormatText { arguments } => {
                // 限制最大占位参数数，防止未校验的超大参数计数触发编译期内存放大。
                if *arguments > 256 {
                    return Err(Bail::unsupported("format_text_arguments_bound"));
                }
                let (tpl, _) =
                    self.emit_pin_input(node, "format", &ValueType::Any, cache, active, state_dep)?;
                let mut arg_regs = Vec::with_capacity(*arguments);
                for i in 0..*arguments {
                    let (ar, _) = self.emit_pin_input(
                        node,
                        &format!("arg{i}"),
                        &ValueType::Any,
                        cache,
                        active,
                        state_dep,
                    )?;
                    arg_regs.push(ar);
                }
                let desc_idx =
                    u16::try_from(self.format_texts.len()).map_err(|_| Bail::overflow("table_u16"))?;
                self.format_texts.push(FormatTextDesc {
                    template_reg: tpl,
                    arg_regs: arg_regs.into_boxed_slice(),
                });
                let dst = self.alloc_temp()?;
                self.emit(Instr::ab(Opcode::FormatText, dst, desc_idx));
                Ok((dst, ValueType::Str))
            }
            NodeKind::MathExpression(expr) => {
                self.emit_math_expression(node, expr, cache, active, state_dep)
            }
            NodeKind::CallFunction { export, purity, .. } => {
                if self.pure_context && *purity != FunctionPurity::Pure {
                    let err = self.intern_trap(
                        "pure function cannot produce external effects, suspend or call impure code"
                            .into(),
                    )?;
                    self.emit(Instr::ab(Opcode::Trap, err, 0));
                    let dummy = self.alloc_temp()?;
                    return Ok((dummy, ValueType::Any));
                }
                let (outputs, _) = self
                    .emit_call_function_effect(node, *export, *purity, cache, active, state_dep)?;
                for (pin_name, reg, ty) in &outputs {
                    cache.insert((node.id.clone(), pin_name.clone()), (*reg, ty.clone()));
                }
                if let Some((_, reg, ty)) = outputs.iter().find(|(p, _, _)| p == out_pin) {
                    Ok((*reg, ty.clone()))
                } else if let Some((_, reg, ty)) = outputs.first() {
                    Ok((*reg, ty.clone()))
                } else {
                    let r = self.alloc_temp()?;
                    self.emit(Instr::ab(Opcode::LoadNone, r, 0));
                    Ok((r, ValueType::None))
                }
            }
            NodeKind::Output { expected, .. } => {
                let (r, ty) =
                    self.emit_pin_input(node, "in", expected, cache, active, state_dep)?;
                let casted = self.emit_cast_if_needed(r, &ty, expected)?;
                Ok((casted, expected.clone()))
            }
            NodeKind::SelfValue => {
                *state_dep = true;
                let dst = self.alloc_temp()?;
                self.emit(Instr::ab(Opcode::SelfVal, dst, 0));
                Ok((dst, ValueType::Handle))
            }
            NodeKind::OwnerValue => {
                *state_dep = true;
                let dst = self.alloc_temp()?;
                self.emit(Instr::ab(Opcode::OwnerVal, dst, 0));
                Ok((dst, ValueType::Handle))
            }
            NodeKind::GetBinding { binding, ty } => {
                *state_dep = true;
                let desc_idx = u16::try_from(self.bindings.len()).map_err(|_| Bail::overflow("table_u16"))?;
                self.bindings.push(BindingDesc {
                    binding: *binding,
                    ty: ty.clone(),
                });
                let dst = self.alloc_temp()?;
                self.emit(Instr::ab(Opcode::GetBinding, dst, desc_idx));
                Ok((dst, ty.clone()))
            }
            NodeKind::GetPublicProperty { import, ty, .. } => {
                *state_dep = true;
                let (target_reg, _) = self.emit_pin_input(
                    node,
                    "target",
                    &ValueType::Handle,
                    cache,
                    active,
                    state_dep,
                )?;
                let desc_idx =
                    u16::try_from(self.public_props.len()).map_err(|_| Bail::overflow("table_u16"))?;
                self.public_props.push(PublicPropDesc {
                    node_id: node.id.clone(),
                    import: *import,
                    ty: ty.clone(),
                    target_reg,
                });
                let dst = self.alloc_temp()?;
                self.emit(Instr::ab(Opcode::PublicGetProp, dst, desc_idx));
                Ok((dst, ty.clone()))
            }
            NodeKind::HostQuery {
                operation,
                inputs,
                outputs,
            } => {
                // HostQuery 为只读查询，纯函数上下文完全允许调用。
                let (out_pairs, _) = self.compile_host_op(
                    node,
                    *operation,
                    crate::HostOperationKind::Query,
                    inputs,
                    outputs,
                    cache,
                    active,
                    state_dep,
                    None,
                    false,
                )?;
                for (pin_name, reg, ty) in &out_pairs {
                    cache.insert((node.id.clone(), pin_name.clone()), (*reg, ty.clone()));
                }
                if let Some((_, reg, ty)) = out_pairs.iter().find(|(p, _, _)| p == out_pin) {
                    Ok((*reg, ty.clone()))
                } else if let Some((_, reg, ty)) = out_pairs.first() {
                    Ok((*reg, ty.clone()))
                } else {
                    let r = self.alloc_temp()?;
                    self.emit(Instr::ab(Opcode::LoadNone, r, 0));
                    Ok((r, ValueType::None))
                }
            }
            NodeKind::LibraryFunction { call } => {
                if self.pure_context && self.node_forbidden_in_pure(node) {
                    let err = self.intern_trap(
                        "pure function cannot produce external effects, suspend or call impure code"
                            .into(),
                    )?;
                    self.emit(Instr::ab(Opcode::Trap, err, 0));
                    let dummy = self.alloc_temp()?;
                    return Ok((dummy, ValueType::Any));
                }
                let (out_pairs, _) = self.compile_library_call(
                    node, call, cache, active, state_dep, None, None, false,
                )?;
                for (pin_name, reg, ty) in &out_pairs {
                    cache.insert((node.id.clone(), pin_name.clone()), (*reg, ty.clone()));
                }
                if let Some((_, reg, ty)) = out_pairs.iter().find(|(p, _, _)| p == out_pin) {
                    Ok((*reg, ty.clone()))
                } else if let Some((_, reg, ty)) = out_pairs.first() {
                    Ok((*reg, ty.clone()))
                } else {
                    let r = self.alloc_temp()?;
                    self.emit(Instr::ab(Opcode::LoadNone, r, 0));
                    Ok((r, ValueType::None))
                }
            }
            NodeKind::ArrayMake { .. }
            | NodeKind::ArrayGet { .. }
            | NodeKind::ArraySet { .. }
            | NodeKind::StructMake { .. }
            | NodeKind::StructGet { .. }
            | NodeKind::StructSet { .. }
            | NodeKind::EnumConst { .. }
            | NodeKind::EnumIs { .. } => {
                self.compile_collection_pure_node(node, cache, active, state_dep)
            }
            _ => Err(Bail::unsupported("compiler")),
        }
    }

    /// 将 `MathExpression` AST 展平为原生寄存器字节码指令（标量全展平，含向量时安全兜底）。
    fn emit_math_expression(
        &mut self,
        node: &Node,
        expr: &Arc<MathExpression>,
        cache: &mut HashMap<(String, String), (u16, ValueType)>,
        active: &mut HashSet<String>,
        state_dep: &mut bool,
    ) -> Result<(u16, ValueType), Bail> {
        let mut input_regs = Vec::with_capacity(expr.inputs().len());
        let mut has_vector = expr.output_type() == MathExprType::Vector;
        for input in expr.inputs() {
            let expected = match input.data_type {
                MathExprType::Number => ValueType::Float,
                MathExprType::Boolean => ValueType::Bool,
                MathExprType::Vector => {
                    has_vector = true;
                    ValueType::Vector
                }
            };
            let (raw_r, raw_ty) =
                self.emit_pin_input(node, &input.name, &expected, cache, active, state_dep)?;
            let checked_r = match input.data_type {
                MathExprType::Number => {
                    let dst = self.alloc_temp()?;
                    self.emit(Instr::ab(Opcode::EnsureFiniteF64, dst, raw_r));
                    dst
                }
                MathExprType::Boolean => {
                    self.emit_cast_if_needed(raw_r, &raw_ty, &ValueType::Bool)?
                }
                MathExprType::Vector => raw_r,
            };
            input_regs.push(checked_r);
        }

        // 检查表达式内部是否存在向量内建函数调用（如 `length(vector(x, y, z))`）。
        if !has_vector {
            for idx in 0..expr.node_count() {
                if let Some(ir) = expr.ir_node(idx) {
                    let uses_vec = matches!(
                        ir,
                        MathIrNode::Call1 {
                            func: MathIrBuiltin::Length
                                | MathIrBuiltin::Normalize
                                | MathIrBuiltin::GetX
                                | MathIrBuiltin::GetY
                                | MathIrBuiltin::GetZ,
                            ..
                        } | MathIrNode::Call2 {
                            func: MathIrBuiltin::Dot
                                | MathIrBuiltin::Cross
                                | MathIrBuiltin::Distance,
                            ..
                        } | MathIrNode::Call3 {
                            func: MathIrBuiltin::Vector,
                            ..
                        }
                    );
                    if uses_vec {
                        has_vector = true;
                        break;
                    }
                }
            }
        }

        let out_ty = match expr.output_type() {
            MathExprType::Number => ValueType::Float,
            MathExprType::Boolean => ValueType::Bool,
            MathExprType::Vector => ValueType::Vector,
        };

        if has_vector {
            let desc_idx = u16::try_from(self.math_exprs.len()).map_err(|_| Bail::overflow("table_u16"))?;
            self.math_exprs.push(MathExprDesc {
                expr: expr.clone(),
                arg_regs: input_regs.into_boxed_slice(),
            });
            let dst = self.alloc_temp()?;
            self.emit(Instr::ab(Opcode::EvalMathExpr, dst, desc_idx));
            return Ok((dst, out_ty));
        }

        // 纯标量表达式：直接按表达式节点权重一次扣步，随后零递归扁平执行！
        let weight = u16::try_from(expr.node_count().max(1)).unwrap_or(u16::MAX);
        self.emit(Instr::charge_block(weight));
        let reg = self.emit_math_ir_node(expr, expr.ir_root(), &input_regs, 0)?;
        Ok((reg, out_ty))
    }

    fn emit_math_ir_node(
        &mut self,
        expr: &MathExpression,
        idx: usize,
        input_regs: &[u16],
        depth: usize,
    ) -> Result<u16, Bail> {
        // 限制表达式 AST 递归深度，防止极端深嵌套表达式引发编译期栈溢出。
        if depth >= 128 {
            return Err(Bail::unsupported("math_ir_depth"));
        }
        let ir = expr.ir_node(idx).ok_or(Bail::unsupported("compiler"))?;
        match ir {
            MathIrNode::Number(v) => {
                let dst = self.alloc_temp()?;
                let k = self.intern_const(VmVal::Float(v))?;
                self.emit(Instr::ab(Opcode::LoadConst, dst, k));
                Ok(dst)
            }
            MathIrNode::Bool(b) => {
                let dst = self.alloc_temp()?;
                self.emit(Instr::new(Opcode::LoadBool, u8::from(b), dst, 0, 0));
                Ok(dst)
            }
            MathIrNode::Input(slot) => input_regs.get(slot).copied().ok_or(Bail::unsupported("compiler")),
            MathIrNode::Unary { op, operand } => {
                let src = self.emit_math_ir_node(expr, operand, input_regs, depth + 1)?;
                match op {
                    MathIrUnaryOp::Pos => Ok(src),
                    MathIrUnaryOp::Neg => {
                        let dst = self.alloc_temp()?;
                        self.emit(Instr::ab(Opcode::NegF64, dst, src));
                        Ok(dst)
                    }
                    MathIrUnaryOp::Not => {
                        let dst = self.alloc_temp()?;
                        self.emit(Instr::ab(Opcode::NotBool, dst, src));
                        Ok(dst)
                    }
                }
            }
            MathIrNode::Binary { op, lhs, rhs } => match op {
                MathIrBinaryOp::And => {
                    let lr = self.emit_math_ir_node(expr, lhs, input_regs, depth + 1)?;
                    let dst = self.alloc_temp()?;
                    self.emit(Instr::ab(Opcode::Move, dst, lr));
                    let skip = self.emit(Instr::jump_if_false(dst, 0));
                    let rr = self.emit_math_ir_node(expr, rhs, input_regs, depth + 1)?;
                    self.emit(Instr::ab(Opcode::Move, dst, rr));
                    let end_pc = self.cur_pc()?;
                    self.code[skip].patch_jump(end_pc);
                    Ok(dst)
                }
                MathIrBinaryOp::Or => {
                    let lr = self.emit_math_ir_node(expr, lhs, input_regs, depth + 1)?;
                    let dst = self.alloc_temp()?;
                    self.emit(Instr::ab(Opcode::Move, dst, lr));
                    let skip = self.emit(Instr::jump_if_true(dst, 0));
                    let rr = self.emit_math_ir_node(expr, rhs, input_regs, depth + 1)?;
                    self.emit(Instr::ab(Opcode::Move, dst, rr));
                    let end_pc = self.cur_pc()?;
                    self.code[skip].patch_jump(end_pc);
                    Ok(dst)
                }
                _ => {
                    // 常量幂次强度削弱：x**1 -> x，x**2 -> Square(x)（避免高频 powf 40ns 调用开销，有限浮点位级等价）。
                    if matches!(op, MathIrBinaryOp::Pow)
                        && let Some(MathIrNode::Number(exp)) = expr.ir_node(rhs)
                    {
                        if exp == 1.0 {
                            return self.emit_math_ir_node(expr, lhs, input_regs, depth + 1);
                        }
                        if exp == 2.0 {
                            let lr = self.emit_math_ir_node(expr, lhs, input_regs, depth + 1)?;
                            let dst = self.alloc_temp()?;
                            self.emit(Instr::new(
                                Opcode::MathUnaryF64,
                                MathUnaryOp::Square as u8,
                                dst,
                                lr,
                                0,
                            ));
                            return Ok(dst);
                        }
                    }
                    let lr = self.emit_math_ir_node(expr, lhs, input_regs, depth + 1)?;
                    let rr = self.emit_math_ir_node(expr, rhs, input_regs, depth + 1)?;
                    let dst = self.alloc_temp()?;
                    match op {
                        // `flags = 1` 表示来自 MathExpression，要求输出保持有限浮点。
                        MathIrBinaryOp::Add => {
                            self.emit(Instr::new(Opcode::AddF64, 1, dst, lr, rr))
                        }
                        MathIrBinaryOp::Sub => self.emit(Instr::abc(Opcode::SubF64, dst, lr, rr)),
                        MathIrBinaryOp::Mul => {
                            self.emit(Instr::new(Opcode::MulF64, 1, dst, lr, rr))
                        }
                        MathIrBinaryOp::Div => self.emit(Instr::abc(Opcode::DivF64, dst, lr, rr)),
                        MathIrBinaryOp::Rem => self.emit(Instr::abc(Opcode::RemF64, dst, lr, rr)),
                        MathIrBinaryOp::Pow => self.emit(Instr::abc(Opcode::PowF64, dst, lr, rr)),
                        MathIrBinaryOp::Xor => self.emit(Instr::abc(Opcode::XorBool, dst, lr, rr)),
                        MathIrBinaryOp::Lt => self.emit(Instr::new(
                            Opcode::CmpF64,
                            encode_compare_mode(blueprint_definition::CompareMode::Less),
                            dst,
                            lr,
                            rr,
                        )),
                        MathIrBinaryOp::Gt => self.emit(Instr::new(
                            Opcode::CmpF64,
                            encode_compare_mode(blueprint_definition::CompareMode::Greater),
                            dst,
                            lr,
                            rr,
                        )),
                        MathIrBinaryOp::Le => self.emit(Instr::new(
                            Opcode::CmpF64,
                            encode_compare_mode(blueprint_definition::CompareMode::LessEqual),
                            dst,
                            lr,
                            rr,
                        )),
                        MathIrBinaryOp::Ge => self.emit(Instr::new(
                            Opcode::CmpF64,
                            encode_compare_mode(blueprint_definition::CompareMode::GreaterEqual),
                            dst,
                            lr,
                            rr,
                        )),
                        MathIrBinaryOp::Eq => self.emit(Instr::new(
                            Opcode::CmpAny,
                            encode_compare_mode(blueprint_definition::CompareMode::Equal),
                            dst,
                            lr,
                            rr,
                        )),
                        MathIrBinaryOp::Ne => self.emit(Instr::new(
                            Opcode::CmpAny,
                            encode_compare_mode(blueprint_definition::CompareMode::NotEqual),
                            dst,
                            lr,
                            rr,
                        )),
                        MathIrBinaryOp::And | MathIrBinaryOp::Or => unreachable!(),
                    };
                    Ok(dst)
                }
            },
            MathIrNode::Call1 { func, arg0 } => {
                let r0 = self.emit_math_ir_node(expr, arg0, input_regs, depth + 1)?;
                let dst = self.alloc_temp()?;
                let op = match func {
                    MathIrBuiltin::Sin => MathUnaryOp::Sin,
                    MathIrBuiltin::Cos => MathUnaryOp::Cos,
                    MathIrBuiltin::Tan => MathUnaryOp::Tan,
                    MathIrBuiltin::Asin => MathUnaryOp::Asin,
                    MathIrBuiltin::Acos => MathUnaryOp::Acos,
                    MathIrBuiltin::Atan => MathUnaryOp::Atan,
                    MathIrBuiltin::Sind => MathUnaryOp::Sind,
                    MathIrBuiltin::Cosd => MathUnaryOp::Cosd,
                    MathIrBuiltin::Tand => MathUnaryOp::Tand,
                    MathIrBuiltin::DegToRad => MathUnaryOp::DegToRad,
                    MathIrBuiltin::RadToDeg => MathUnaryOp::RadToDeg,
                    MathIrBuiltin::Abs => MathUnaryOp::Abs,
                    MathIrBuiltin::Floor => MathUnaryOp::Floor,
                    MathIrBuiltin::Ceil => MathUnaryOp::Ceil,
                    MathIrBuiltin::Round => MathUnaryOp::Round,
                    MathIrBuiltin::Trunc => MathUnaryOp::Trunc,
                    MathIrBuiltin::Frac => MathUnaryOp::Frac,
                    MathIrBuiltin::Sign => MathUnaryOp::Sign,
                    MathIrBuiltin::Square => MathUnaryOp::Square,
                    MathIrBuiltin::Sqrt => MathUnaryOp::Sqrt,
                    MathIrBuiltin::Exp => MathUnaryOp::Exp,
                    MathIrBuiltin::Ln => MathUnaryOp::Ln,
                    MathIrBuiltin::Log10 => MathUnaryOp::Log10,
                    MathIrBuiltin::Log2 => MathUnaryOp::Log2,
                    MathIrBuiltin::Saturate => MathUnaryOp::Saturate,
                    _ => return Err(Bail::unsupported("compiler")),
                };
                self.emit(Instr::new(Opcode::MathUnaryF64, op as u8, dst, r0, 0));
                Ok(dst)
            }
            MathIrNode::Call2 { func, arg0, arg1 } => {
                let r0 = self.emit_math_ir_node(expr, arg0, input_regs, depth + 1)?;
                let r1 = self.emit_math_ir_node(expr, arg1, input_regs, depth + 1)?;
                let dst = self.alloc_temp()?;
                let op = match func {
                    MathIrBuiltin::Min => MathBinaryOp::Min,
                    MathIrBuiltin::Max => MathBinaryOp::Max,
                    MathIrBuiltin::Pow => MathBinaryOp::Pow,
                    MathIrBuiltin::Atan2 => MathBinaryOp::Atan2,
                    MathIrBuiltin::Fmod => MathBinaryOp::Fmod,
                    _ => return Err(Bail::unsupported("compiler")),
                };
                self.emit(Instr::new(Opcode::MathBinaryF64, op as u8, dst, r0, r1));
                Ok(dst)
            }
            MathIrNode::Call3 {
                func,
                arg0,
                arg1,
                arg2,
            } => match func {
                MathIrBuiltin::Select => {
                    let cond = self.emit_math_ir_node(expr, arg0, input_regs, depth + 1)?;
                    let dst = self.alloc_temp()?;
                    let jif = self.emit(Instr::jump_if_false(cond, 0));
                    let t_reg = self.emit_math_ir_node(expr, arg1, input_regs, depth + 1)?;
                    self.emit(Instr::ab(Opcode::Move, dst, t_reg));
                    let jend = self.emit(Instr::jump(0));
                    let f_pc = self.cur_pc()?;
                    self.code[jif].patch_jump(f_pc);
                    let f_reg = self.emit_math_ir_node(expr, arg2, input_regs, depth + 1)?;
                    self.emit(Instr::ab(Opcode::Move, dst, f_reg));
                    let end_pc = self.cur_pc()?;
                    self.code[jend].patch_jump(end_pc);
                    Ok(dst)
                }
                MathIrBuiltin::Clamp => {
                    let r0 = self.emit_math_ir_node(expr, arg0, input_regs, depth + 1)?;
                    let r1 = self.emit_math_ir_node(expr, arg1, input_regs, depth + 1)?;
                    let r2 = self.emit_math_ir_node(expr, arg2, input_regs, depth + 1)?;
                    let dst = self.alloc_temp()?;
                    let t_idx = self.push_ternary([r0, r1, r2])?;
                    self.emit(Instr::ab(Opcode::ClampF64, dst, t_idx));
                    Ok(dst)
                }
                MathIrBuiltin::Lerp => {
                    let r0 = self.emit_math_ir_node(expr, arg0, input_regs, depth + 1)?;
                    let r1 = self.emit_math_ir_node(expr, arg1, input_regs, depth + 1)?;
                    let r2 = self.emit_math_ir_node(expr, arg2, input_regs, depth + 1)?;
                    let dst = self.alloc_temp()?;
                    let t_idx = self.push_ternary([r0, r1, r2])?;
                    self.emit(Instr::ab(Opcode::LerpF64, dst, t_idx));
                    Ok(dst)
                }
                _ => Err(Bail::unsupported("compiler")),
            },
        }
    }

    /// 显式 `NodeKind::Cast` 节点发射转换指令（`Opcode::Cast` 置 `flags = 1` 跳过 `can_cast_from` 隐式限制）。
    fn emit_explicit_cast(
        &mut self,
        src: u16,
        from: &ValueType,
        to: &ValueType,
    ) -> Result<u16, Bail> {
        if from == to || *to == ValueType::Any {
            return Ok(src);
        }
        let dst = self.alloc_temp()?;
        let ty_idx = self.intern_type(to.clone())?;
        self.emit(Instr::new(Opcode::Cast, 1, dst, src, ty_idx));
        Ok(dst)
    }

    /// 静态类型一致时零指令跳过转换；否则发射最窄的特化转换指令。
    pub(super) fn emit_cast_if_needed(
        &mut self,
        src: u16,
        from: &ValueType,
        to: &ValueType,
    ) -> Result<u16, Bail> {
        if from == to || *to == ValueType::Any {
            return Ok(src);
        }
        let dst = self.alloc_temp()?;
        match (from, to) {
            (ValueType::Int, ValueType::Float) => {
                self.emit(Instr::ab(Opcode::CastI64ToF64, dst, src));
            }
            (ValueType::Float, ValueType::Int) => {
                self.emit(Instr::ab(Opcode::CastF64ToI64, dst, src));
            }
            (_, ValueType::Bool) => {
                self.emit(Instr::ab(Opcode::CastToBool, dst, src));
            }
            _ => {
                let ty_idx = self.intern_type(to.clone())?;
                self.emit(Instr::abc(Opcode::Cast, dst, src, ty_idx));
            }
        }
        Ok(dst)
    }
}
