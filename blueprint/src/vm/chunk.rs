//! 编译后的不可变字节码模块与描述符侧表。
//!
//! 所有描述符在 `PreparedProgram::prepare` 阶段一次性生成并冻结为只读切片，
//! 运行期 `exec_fast` 仅通过整数索引直访，零哈希、零字符串查找。

use super::{Instr, VmVal};
use crate::{
    CompiledLibraryCall, EntryKey, FlowControl, HostOperation, HostOperationKind, TypeKey,
    ValueType,
};
use blueprint_definition::{
    BindingId, EventId, FieldId, GraphId, ImportId, LocalVariableId, MathExpression, PortId,
    TimelineDefinition, VariableId, VariantId,
};
use std::collections::BTreeMap;
use std::sync::Arc;

/// 帧内 Effect 执行就绪位图（前 64 个槽位内联于单个 `u64`，超出时自动按需扩展）。
#[derive(Clone, Debug, Default)]
pub(crate) struct EffectBitset {
    inline: u64,
    extra: Vec<u64>,
}

impl EffectBitset {
    #[inline]
    pub(crate) fn with_capacity(slots: u16) -> Self {
        let extra = if slots > 64 {
            vec![0u64; ((slots as usize) - 64).div_ceil(64)]
        } else {
            Vec::new()
        };
        Self { inline: 0, extra }
    }

    #[inline]
    pub(crate) fn clear(&mut self) {
        self.inline = 0;
        for w in &mut self.extra {
            *w = 0;
        }
    }

    #[inline]
    pub(crate) fn mark_ready(&mut self, slot: u16) {
        let idx = slot as usize;
        if idx < 64 {
            self.inline |= 1u64 << idx;
        } else {
            let word = (idx - 64) / 64;
            if self.extra.len() <= word {
                self.extra.resize(word + 1, 0);
            }
            self.extra[word] |= 1u64 << ((idx - 64) % 64);
        }
    }

    #[inline]
    pub(crate) fn unmark_ready(&mut self, slot: u16) {
        let idx = slot as usize;
        if idx < 64 {
            self.inline &= !(1u64 << idx);
        } else {
            let word = (idx - 64) / 64;
            if let Some(w) = self.extra.get_mut(word) {
                *w &= !(1u64 << ((idx - 64) % 64));
            }
        }
    }

    #[inline]
    pub(crate) fn is_ready(&self, slot: u16) -> bool {
        let idx = slot as usize;
        if idx < 64 {
            (self.inline >> idx) & 1 != 0
        } else {
            let word = (idx - 64) / 64;
            self.extra
                .get(word)
                .is_some_and(|w| (*w >> ((idx - 64) % 64)) & 1 != 0)
        }
    }
}

/// 整型 `SwitchOnInt` 查表描述符。
#[derive(Debug)]
pub(crate) struct SwitchIntDesc {
    pub start_index: i64,
    /// `cases[i]` 对应 `selection == start_index + i` 的目标 PC。
    pub case_pcs: Box<[u32]>,
    pub default_pc: u32,
}

/// 字符串 `SwitchOnString` 匹配描述符。
#[derive(Debug)]
pub(crate) struct SwitchStrDesc {
    pub case_sensitive: bool,
    /// 若 `case_sensitive == false`，`label` 已在编译期预先折叠为小写。
    pub cases: Box<[(String, u32)]>,
    pub default_pc: u32,
}

/// `Sequence` 后续分支 PC 列表（按执行顺序存放，入栈时逆序压入续体栈）。
#[derive(Debug)]
pub(crate) struct SeqContDesc {
    pub remaining_pcs: Box<[u32]>,
}

/// `ForLoop` / `ForLoopWithBreak` 续体描述符。
#[derive(Debug)]
pub(crate) struct ForContDesc {
    pub loop_id: u16,
    pub first_reg: u16,
    pub last_reg: u16,
    pub index_reg: u16,
    pub effect_slot: u16,
    pub body_pc: u32,
    pub completed_pc: u32,
}

/// 同步函数调用描述符（`CallFunction`）。
#[derive(Debug)]
pub(crate) struct FnCallDesc {
    pub callee_chunk: u16,
    pub pure_call: bool,
    pub arg_regs: Box<[u16]>,
    pub arg_types: Box<[ValueType]>,
    pub dst_regs: Box<[u16]>,
}

/// 实例变量读写描述符（`GetVariable` / `SetVariable`）。
#[derive(Debug)]
pub(crate) struct VarDesc {
    pub variable: VariableId,
    pub ty: ValueType,
    /// 若 `SetVariable` 的输出引脚被后续节点读取，同时写入对应 `eff_reg`。
    pub eff_reg: Option<u16>,
    pub effect_slot: Option<u16>,
}

/// `FormatText` 描述符。
#[derive(Debug)]
pub(crate) struct FormatTextDesc {
    pub template_reg: u16,
    pub arg_regs: Box<[u16]>,
}

/// 复杂 `MathExpression` 兜底求值描述符（用于含向量运算的表达式）。
#[derive(Debug)]
pub(crate) struct MathExprDesc {
    pub expr: Arc<MathExpression>,
    pub arg_regs: Box<[u16]>,
}

/// 有状态流控节点描述符（`DoN`/`DoOnce`/`FlipFlop`/`Gate`/`MultiGate`）。
#[derive(Debug)]
pub(crate) struct StatefulFlowDesc {
    pub node_id: String,
    pub flow: FlowControl,
    pub flow_state_slot: u16,
    pub effect_slot: u16,
    /// 输出数据寄存器（`DoN.counter` / `FlipFlop.is_a`）。
    pub out_reg: Option<u16>,
    /// 输入参数寄存器：`DoN=[n]`、`DoOnce/Gate=[start_closed]`、`MultiGate=[is_random, loop, start_index]`。
    pub arg_regs: Box<[u16]>,
    /// 按角色顺序排列的输出分支 PC（`DoN=[exit]`、`DoOnce=[completed]`、`FlipFlop=[a, b]`、`Gate=[exit]`、`MultiGate=[out_0..]`）。
    pub output_pcs: Box<[u32]>,
    /// 无触发分支时的落脚 PC（通常为 `common_end_pc`）。
    pub fallthrough_pc: u32,
}

/// `Delay` 节点描述符。
#[derive(Debug)]
pub(crate) struct DelayDesc {
    pub node_id: String,
    pub effect_slot: u16,
    pub completed_pc: u32,
}

/// `Timeline` 节点描述符。
#[derive(Debug)]
pub(crate) struct TimelineDesc {
    pub node_id: String,
    pub def: Arc<TimelineDefinition>,
    pub flow_state_slot: u16,
    pub effect_slot: u16,
    /// `direction` 输出寄存器。
    pub direction_reg: Option<u16>,
    /// 非事件轨道输出寄存器（编译期预解析为 `(track_index_in_def_tracks, reg)`，消除运行期 O(T²) 线性查找）。
    pub track_regs: Box<[(usize, u16)]>,
    /// 事件轨道引脚名 -> 目标 PC 映射（按引脚名升序排列，运行期二分查找）。
    pub event_pcs: Box<[(String, u32)]>,
    pub update_pc: u32,
    pub finished_pc: u32,
    pub fallthrough_pc: u32,
}

/// `GetBinding` 描述符。
#[derive(Debug)]
pub(crate) struct BindingDesc {
    pub binding: BindingId,
    pub ty: ValueType,
}

/// `HostQuery` / `HostCommand` / `HostTask` 描述符。
#[derive(Debug)]
pub(crate) struct HostOpDesc {
    pub node_id: String,
    pub operation: HostOperation,
    pub kind: HostOperationKind,
    pub inputs: Box<[(String, u16, ValueType)]>,
    pub outputs: Box<[(String, u16, ValueType)]>,
    pub effect_slot: u16,
    pub next_pc: u32,
}

/// `EmitEvent` / `WaitEvent` 描述符。
#[derive(Debug)]
pub(crate) struct EventDesc {
    pub node_id: String,
    pub event: EventId,
    pub target_reg: Option<u16>,
    /// `EmitEvent` 使用的实参 `(pin_name, reg, ty)`。
    pub inputs: Box<[(String, u16, ValueType)]>,
    /// `WaitEvent` 恢复后写入的输出 `(pin_name, reg, ty)`。
    pub outputs: Box<[(String, u16, ValueType)]>,
    pub effect_slot: u16,
    pub next_pc: u32,
}

/// `ConsoleLog` / `PrintString` 描述符。
#[derive(Debug)]
pub(crate) enum MessageKindDesc {
    ConsoleLog {
        prefix: Option<String>,
        in_reg: u16,
    },
    PrintString {
        in_reg: u16,
        print_to_screen_reg: u16,
        print_to_log_reg: u16,
        text_color_reg: u16,
        duration_reg: u16,
        key_reg: u16,
    },
}

#[derive(Debug)]
pub(crate) struct MessageDesc {
    pub node_id: String,
    pub kind: MessageKindDesc,
    pub eff_reg: Option<u16>,
    pub effect_slot: u16,
}

/// 受控集合纯算子描述符。
#[derive(Debug)]
pub(crate) enum CollectionOpKind {
    ArrayMake {
        ty: TypeKey,
        item_regs: Box<[u16]>,
    },
    ArrayGet {
        ty: TypeKey,
        array_reg: u16,
        index_reg: u16,
    },
    ArraySet {
        ty: TypeKey,
        array_reg: u16,
        index_reg: u16,
        value_reg: u16,
    },
    StructMake {
        ty: TypeKey,
        field_regs: Box<[(FieldId, u16)]>,
    },
    StructGet {
        ty: TypeKey,
        struct_reg: u16,
        field: FieldId,
    },
    StructSet {
        ty: TypeKey,
        struct_reg: u16,
        field: FieldId,
        value_reg: u16,
    },
    EnumConst {
        ty: TypeKey,
        variant: VariantId,
    },
    EnumIs {
        ty: TypeKey,
        variant: VariantId,
        in_reg: u16,
    },
}

#[derive(Debug)]
pub(crate) struct CollectionDesc {
    pub node_id: String,
    pub kind: CollectionOpKind,
}

/// `ForEach` 集合遍历描述符。
#[derive(Debug)]
pub(crate) struct ForEachDesc {
    pub node_id: String,
    pub ty: TypeKey,
    pub body_entry: EntryKey,
    pub body_chunk: u16,
    pub body_is_task: bool,
    pub array_reg: u16,
    pub count_reg: Option<u16>,
    pub effect_slot: u16,
    pub completed_pc: u32,
}

/// `GetPublicProperty` 描述符。
#[derive(Debug)]
pub(crate) struct PublicPropDesc {
    pub node_id: String,
    pub import: ImportId,
    pub ty: ValueType,
    pub target_reg: u16,
}

/// `SubscribePublicSignal` 描述符。
#[derive(Debug)]
pub(crate) struct PublicSubDesc {
    pub node_id: String,
    pub import: ImportId,
    pub event: EventId,
    pub target_reg: u16,
    pub effect_slot: u16,
}

/// `PublicCall` 描述符。
#[derive(Debug)]
pub(crate) struct PublicCallDesc {
    pub node_id: String,
    pub import: ImportId,
    pub target_reg: u16,
    /// `(pin_name, Option<PortId>, reg, ty)`（编译期预解析 PortId，零运行期字符串解析）。
    pub args: Box<[(String, Option<PortId>, u16, ValueType)]>,
    pub outputs: Box<[(String, u16, ValueType)]>,
    pub effect_slot: u16,
    pub completed_pc: u32,
}

/// `LibraryFunction` / `LibraryTask` 描述符。
#[derive(Debug)]
pub(crate) struct LibraryCallDesc {
    pub node_id: String,
    pub call: Arc<CompiledLibraryCall>,
    pub public_target_reg: Option<u16>,
    /// 业务输入引脚（已按 pin 名排序）：`(pin_name, Option<PortId>, reg, ty)`。
    pub args: Box<[(String, Option<PortId>, u16, ValueType)]>,
    /// 正常输出寄存器：`(pin_name, reg, ty)`。
    pub outputs: Box<[(String, u16, ValueType)]>,
    /// 捕获业务错误时的错误输出寄存器（`code`/`message`/`field` 的 PortId 字符串 -> reg）。
    pub error_outputs: Box<[(String, u16)]>,
    pub effect_slot: u16,
    pub then_pc: u32,
    pub failed_pc: u32,
}

/// 纯数据序言区间，用于在 `host.state_epoch` 变更时将未提交的纯求值回退到序言起点重算。
#[derive(Clone, Copy, Debug)]
pub(crate) struct DemandRegion {
    pub start_pc: u32,
    pub end_pc: u32,
}

/// 指令级冷调试检查点（仅在开启调试或轨迹捕获时读取，`exec_fast` 零访问）。
#[derive(Clone, Debug)]
pub(crate) struct DebugPoint {
    pub pc: u32,
    pub node_id: String,
    pub phase: crate::DebugPhase,
}

/// 节点引脚到寄存器槽位的冷映射（供 `debug_watch`、`debug_snapshot` 与 `debug_failure_snapshot` 直读）。
#[derive(Clone, Debug)]
pub(crate) struct DebugPinBinding {
    pub node_id: String,
    pub pin: String,
    pub input: bool,
    pub reg: u16,
    /// 若属于 Effect 节点则为对应 `effect_slot`，否则为 `u16::MAX`。
    pub effect_slot: u16,
}

/// 局部变量调试元信息（与帧内 `local_base + i` 一一对应）。
#[derive(Clone, Debug)]
pub(crate) struct DebugLocalMeta {
    pub id: LocalVariableId,
    pub name: String,
    pub ty: ValueType,
}

/// 入口输入/输出端口调试元信息。
#[derive(Clone, Debug)]
pub(crate) struct DebugPortMeta {
    pub id: PortId,
    pub name: String,
    pub ty: ValueType,
}

/// 不可变冷调试元数据表（与 `CompiledChunk` 一同缓存于 `Arc<PreparedProgram>`）。
#[derive(Clone, Debug, Default)]
pub(crate) struct DebugTable {
    /// 按 `pc` 升序排列的调试检查点（允许同一 PC 关联多个阶段点）。
    pub points: Box<[DebugPoint]>,
    /// 按 `(node_id, pin, input)` 排序的引脚寄存器绑定表。
    pub pins: Box<[DebugPinBinding]>,
    /// 图局部变量元信息（索引与 `local_defaults` 一致）。
    pub locals: Box<[DebugLocalMeta]>,
    /// 入口输入端口元信息（索引对应寄存器 `0..input_ports.len()`）。
    pub input_ports: Box<[DebugPortMeta]>,
    /// 入口输出端口元信息（索引对应 `Return` 寄存器区间）。
    pub output_ports: Box<[DebugPortMeta]>,
}

impl DebugTable {
    /// 二分查找指定 PC 上的所有调试检查点。
    pub(crate) fn points_at_pc(&self, pc: u32) -> &[DebugPoint] {
        let start = self.points.partition_point(|p| p.pc < pc);
        if start >= self.points.len() || self.points[start].pc != pc {
            return &[];
        }
        let mut end = start + 1;
        while end < self.points.len() && self.points[end].pc == pc {
            end += 1;
        }
        &self.points[start..end]
    }

    /// 二分查找指定节点引脚的寄存器绑定。
    pub(crate) fn find_pin(
        &self,
        node_id: &str,
        pin: &str,
        input: bool,
    ) -> Option<&DebugPinBinding> {
        let idx = self
            .pins
            .binary_search_by(|entry| {
                (entry.node_id.as_str(), entry.pin.as_str(), entry.input)
                    .cmp(&(node_id, pin, input))
            })
            .ok()?;
        Some(&self.pins[idx])
    }

    /// 返回指定节点的全部引脚绑定切片。
    pub(crate) fn pins_for_node(&self, node_id: &str) -> &[DebugPinBinding] {
        let start = self
            .pins
            .partition_point(|entry| entry.node_id.as_str() < node_id);
        let mut end = start;
        while end < self.pins.len() && self.pins[end].node_id == node_id {
            end += 1;
        }
        &self.pins[start..end]
    }
}

/// 单个入口（`EntryKey`）对应的不可变字节码块。
#[derive(Debug)]
pub(crate) struct CompiledChunk {
    pub graph_id: GraphId,
    pub entry_key: EntryKey,
    pub code: Box<[Instr]>,
    pub consts: Box<[VmVal]>,
    pub types: Box<[ValueType]>,
    pub ternary_descs: Box<[[u16; 3]]>,
    pub switch_ints: Box<[SwitchIntDesc]>,
    pub switch_strs: Box<[SwitchStrDesc]>,
    pub seq_conts: Box<[SeqContDesc]>,
    pub for_conts: Box<[ForContDesc]>,
    pub fn_calls: Box<[FnCallDesc]>,
    pub vars: Box<[VarDesc]>,
    pub format_texts: Box<[FormatTextDesc]>,
    pub math_exprs: Box<[MathExprDesc]>,
    pub stateful_flows: Box<[StatefulFlowDesc]>,
    pub delays: Box<[DelayDesc]>,
    pub timelines: Box<[TimelineDesc]>,
    pub bindings: Box<[BindingDesc]>,
    pub host_ops: Box<[HostOpDesc]>,
    pub events: Box<[EventDesc]>,
    pub messages: Box<[MessageDesc]>,
    pub collections: Box<[CollectionDesc]>,
    pub for_eaches: Box<[ForEachDesc]>,
    pub public_props: Box<[PublicPropDesc]>,
    pub public_subs: Box<[PublicSubDesc]>,
    pub public_calls: Box<[PublicCallDesc]>,
    pub lib_calls: Box<[LibraryCallDesc]>,
    pub traps: Box<[String]>,
    /// 入口输入端口信息（按编译期固定寄存器 `0..inputs.len()` 排列）。
    pub inputs: Box<[(PortId, ValueType)]>,
    /// 入口输出端口信息（与 `Return` 寄存器顺序一一对应）。
    pub outputs: Box<[(PortId, ValueType)]>,
    /// 图局部变量默认初值，对应帧内 `local_base .. local_base + local_defaults.len()`。
    pub local_base: u16,
    pub local_defaults: Box<[VmVal]>,
    /// 本帧总寄存器数。
    pub reg_count: u16,
    /// 本帧 Effect 槽位总数（用于运行期位图校验未执行 Effect 输出禁读）。
    pub effect_slot_count: u16,
    /// 本入口是否默认处于纯函数上下文。
    pub pure_context: bool,
    /// 本入口是否为 Function（与 `EntryKey::Function(_)` 对应，用于禁止函数内挂起）。
    pub is_function: bool,
    /// 帧进入时一次性计费的保留字节数估算。
    pub frame_retained_bytes: usize,
    /// 含状态依赖纯节点的序言 PC 区间（按 `start_pc` 升序）。
    pub demand_regions: Box<[DemandRegion]>,
    /// 冷错误定位表：按 `start_pc` 升序映射回 `(start_pc, node_id)`，仅在 Fault 时二分查找。
    pub pc_to_node: Box<[(u32, String)]>,
    /// 冷调试元数据表（`exec_fast` 永不访问，供 `exec_debug`/动态附加调试器/故障快照直读）。
    pub debug: DebugTable,
}

impl CompiledChunk {
    /// 仅在发生运行期错误时通过二分查找还原源码节点 ID，零热路径成本。
    pub(crate) fn node_at_pc(&self, pc: u32) -> Option<&str> {
        let idx = self.pc_to_node.partition_point(|(start, _)| *start <= pc);
        if idx == 0 {
            None
        } else {
            Some(self.pc_to_node[idx - 1].1.as_str())
        }
    }

    /// 查找指定 PC 是否处于未提交的状态依赖纯求值序言中（含尾格 `pc == end_pc`，覆盖纯 HostQuery/LibraryCall 位于需求区尾格让出后的 epoch 回滚）。
    pub(crate) fn demand_region_start(&self, pc: u32) -> Option<u32> {
        let idx = self
            .demand_regions
            .partition_point(|region| region.start_pc <= pc);
        if idx == 0 {
            return None;
        }
        let region = self.demand_regions[idx - 1];
        (pc <= region.end_pc).then_some(region.start_pc)
    }

    /// 冻结后完整字节码静态验证器：校验帧布局、寄存器边界、侧表内部字段、flags、调试/定位表排序、
    /// `DemandRegion` 不重叠不变量，以及控制流图不存在无正成本计费的零成本闭环。
    pub(crate) fn verify(&self) -> Result<(), &'static str> {
        use super::opcode::{MathBinaryOp, MathUnaryOp, Opcode, decode_compare_mode};

        let code_len = u32::try_from(self.code.len()).map_err(|_| "code len overflow")?;
        let reg_count = self.reg_count;
        if self.effect_slot_count == u16::MAX {
            return Err("effect slot count collides with sentinel");
        }
        // 0. 校验帧寄存器静态布局（输入区、局部变量区不越界且不重叠）。
        if self.inputs.len() > reg_count as usize {
            return Err("inputs exceed reg_count");
        }
        let local_len = u16::try_from(self.local_defaults.len())
            .map_err(|_| "local defaults len overflow")?;
        let local_end = self
            .local_base
            .checked_add(local_len)
            .ok_or("local register range overflow")?;
        if (self.local_base as usize) < self.inputs.len() || local_end > reg_count {
            return Err("local register range invalid or overlaps inputs");
        }

        let check_reg = |r: u16| {
            if r < reg_count {
                Ok(())
            } else {
                Err("register out of bounds")
            }
        };
        let check_pc = |pc: u32| {
            if pc <= code_len {
                Ok(())
            } else {
                Err("jump target out of bounds")
            }
        };
        let check_effect_slot = |slot: u16| {
            if slot < self.effect_slot_count && slot != u16::MAX {
                Ok(())
            } else {
                Err("effect slot out of bounds")
            }
        };
        let check_opt_effect_slot = |slot: u16| {
            if slot == u16::MAX || slot < self.effect_slot_count {
                Ok(())
            } else {
                Err("optional effect slot out of bounds")
            }
        };

        // 1. 校验 DemandRegion 严格有序且互不重叠，以及冷定位表/调试表排序与绑定合法。
        for region in &self.demand_regions {
            if region.start_pc > region.end_pc || region.end_pc > code_len {
                return Err("invalid demand region bounds");
            }
        }
        for w in self.demand_regions.windows(2) {
            if w[0].end_pc >= w[1].start_pc {
                return Err("overlapping demand regions");
            }
        }
        for &(start_pc, _) in &self.pc_to_node {
            check_pc(start_pc)?;
        }
        for w in self.pc_to_node.windows(2) {
            if w[0].0 > w[1].0 {
                return Err("pc_to_node table is not sorted");
            }
        }
        for p in &self.debug.points {
            check_pc(p.pc)?;
        }
        for w in self.debug.points.windows(2) {
            if w[0].pc > w[1].pc {
                return Err("debug points table is not sorted");
            }
        }
        for pin in &self.debug.pins {
            check_reg(pin.reg)?;
            check_opt_effect_slot(pin.effect_slot)?;
        }
        for w in self.debug.pins.windows(2) {
            let k0 = (w[0].node_id.as_str(), w[0].pin.as_str(), w[0].input);
            let k1 = (w[1].node_id.as_str(), w[1].pin.as_str(), w[1].input);
            if k0 > k1 {
                return Err("debug pins table is not sorted");
            }
        }

        // 2. 校验主指令流。
        for instr in &self.code {
            match instr.op {
                Opcode::Jump => check_pc(instr.jump_target())?,
                Opcode::JumpIfFalse | Opcode::JumpIfTrue => {
                    check_reg(instr.a)?;
                    check_pc(instr.jump_target())?;
                }
                Opcode::EnterWhileCont => {
                    check_reg(instr.a)?;
                    check_pc(instr.jump_target())?;
                }
                Opcode::ChargeBlock => {
                    if instr.a == 0 {
                        return Err("zero-weight charge block");
                    }
                }
                Opcode::EndBranch => {
                    if instr.flags > 1 {
                        return Err("invalid end_branch flags");
                    }
                }
                Opcode::CheckSyncAsync => {
                    if instr.flags > 1 {
                        return Err("invalid check_sync_async flags");
                    }
                }
                Opcode::Yield => {}
                Opcode::Return => {
                    let end = instr
                        .a
                        .checked_add(instr.b)
                        .ok_or("return range overflow")?;
                    if end > reg_count {
                        return Err("return register range out of bounds");
                    }
                    if instr.b as usize != self.outputs.len() {
                        return Err("return count mismatches chunk outputs");
                    }
                }
                Opcode::Trap => {
                    if (instr.a as usize) >= self.traps.len() {
                        return Err("trap index out of bounds");
                    }
                }
                Opcode::LoadBool => {
                    if instr.flags > 1 {
                        return Err("invalid load_bool flags");
                    }
                    check_reg(instr.a)?;
                }
                Opcode::LoadNone | Opcode::SelfVal | Opcode::OwnerVal => check_reg(instr.a)?,
                Opcode::LoadConst => {
                    check_reg(instr.a)?;
                    if (instr.b as usize) >= self.consts.len() {
                        return Err("const index out of bounds");
                    }
                }
                Opcode::LoadTypedConst => {
                    check_reg(instr.a)?;
                    if (instr.b as usize) >= self.consts.len()
                        || (instr.c as usize) >= self.types.len()
                    {
                        return Err("typed const index out of bounds");
                    }
                }
                Opcode::Move
                | Opcode::AddI64Imm
                | Opcode::NegF64
                | Opcode::NotBool
                | Opcode::EnsureFiniteF64
                | Opcode::CastI64ToF64
                | Opcode::CastF64ToI64
                | Opcode::CastToBool => {
                    check_reg(instr.a)?;
                    check_reg(instr.b)?;
                }
                Opcode::Cast => {
                    check_reg(instr.a)?;
                    check_reg(instr.b)?;
                    if (instr.c as usize) >= self.types.len() {
                        return Err("cast type index out of bounds");
                    }
                }
                Opcode::SetLocal => {
                    if instr.a < self.local_base || instr.a >= local_end {
                        return Err("set_local target outside local register range");
                    }
                    check_reg(instr.b)?;
                    if instr.flags != 0 && (instr.c as usize) >= self.types.len() {
                        return Err("set_local type index out of bounds");
                    }
                }
                Opcode::GetVar | Opcode::SetVar => {
                    check_reg(instr.a)?;
                    if (instr.b as usize) >= self.vars.len() {
                        return Err("var desc index out of bounds");
                    }
                }
                Opcode::CheckEffectReady | Opcode::MarkEffectReady => {
                    check_effect_slot(instr.a)?;
                }
                Opcode::AddI64
                | Opcode::SubI64
                | Opcode::MulI64
                | Opcode::AddF64
                | Opcode::SubF64
                | Opcode::MulF64
                | Opcode::DivF64
                | Opcode::RemF64
                | Opcode::PowF64
                | Opcode::XorBool
                | Opcode::AddAny
                | Opcode::SubAny
                | Opcode::MulAny
                | Opcode::DivAny
                | Opcode::EqualAny
                | Opcode::LessAny
                | Opcode::AppendStr => {
                    check_reg(instr.a)?;
                    check_reg(instr.b)?;
                    check_reg(instr.c)?;
                }
                Opcode::CmpI64 | Opcode::CmpF64 | Opcode::CmpAny => {
                    if decode_compare_mode(instr.flags).is_none() {
                        return Err("invalid compare mode flags");
                    }
                    check_reg(instr.a)?;
                    check_reg(instr.b)?;
                    check_reg(instr.c)?;
                }
                Opcode::MathUnaryF64 => {
                    if MathUnaryOp::from_u8(instr.flags).is_none() {
                        return Err("invalid math unary op flags");
                    }
                    check_reg(instr.a)?;
                    check_reg(instr.b)?;
                }
                Opcode::MathBinaryF64 => {
                    if MathBinaryOp::from_u8(instr.flags).is_none() {
                        return Err("invalid math binary op flags");
                    }
                    check_reg(instr.a)?;
                    check_reg(instr.b)?;
                    check_reg(instr.c)?;
                }
                Opcode::ClampF64 | Opcode::LerpF64 | Opcode::NearlyEqF64 => {
                    check_reg(instr.a)?;
                    let Some(&[r0, r1, r2]) = self.ternary_descs.get(instr.b as usize) else {
                        return Err("ternary desc index out of bounds");
                    };
                    check_reg(r0)?;
                    check_reg(r1)?;
                    check_reg(r2)?;
                }
                Opcode::EvalMathExpr => {
                    check_reg(instr.a)?;
                    if (instr.b as usize) >= self.math_exprs.len() {
                        return Err("math_expr desc index out of bounds");
                    }
                }
                Opcode::FormatText => {
                    check_reg(instr.a)?;
                    if (instr.b as usize) >= self.format_texts.len() {
                        return Err("format_text desc index out of bounds");
                    }
                }
                Opcode::SwitchInt => {
                    check_reg(instr.a)?;
                    if (instr.b as usize) >= self.switch_ints.len() {
                        return Err("switch_int desc index out of bounds");
                    }
                }
                Opcode::SwitchStr => {
                    check_reg(instr.a)?;
                    if (instr.b as usize) >= self.switch_strs.len() {
                        return Err("switch_str desc index out of bounds");
                    }
                }
                Opcode::PushSeqCont => {
                    if (instr.a as usize) >= self.seq_conts.len() {
                        return Err("seq_cont desc index out of bounds");
                    }
                }
                Opcode::EnterForCont => {
                    if (instr.a as usize) >= self.for_conts.len() {
                        return Err("for_cont desc index out of bounds");
                    }
                }
                Opcode::BreakFor => {}
                Opcode::CallFn | Opcode::CallTask => {
                    if (instr.a as usize) >= self.fn_calls.len() {
                        return Err("fn_call desc index out of bounds");
                    }
                }
                Opcode::StatefulFlow => {
                    if instr.flags > 5 {
                        return Err("invalid stateful_flow entry flags");
                    }
                    let Some(desc) = self.stateful_flows.get(instr.a as usize) else {
                        return Err("stateful_flow desc index out of bounds");
                    };
                    // 校验需要数据输入的入口模式具有足够的 arg_regs。
                    let needs_data = matches!(instr.flags, 0 | 4);
                    if needs_data && desc.arg_regs.len() < desc.flow.data_inputs().len() {
                        return Err("stateful_flow arg_regs shorter than required data inputs");
                    }
                }
                Opcode::Delay => {
                    check_reg(instr.a)?;
                    if (instr.b as usize) >= self.delays.len() {
                        return Err("delay desc index out of bounds");
                    }
                }
                Opcode::TimelineOp => {
                    if instr.flags > 11 {
                        return Err("invalid timeline_op entry flags");
                    }
                    if (instr.a as usize) >= self.timelines.len() {
                        return Err("timeline desc index out of bounds");
                    }
                    if instr.flags == 11 {
                        check_reg(instr.b)?;
                    }
                }
                Opcode::GetBinding => {
                    check_reg(instr.a)?;
                    if (instr.b as usize) >= self.bindings.len() {
                        return Err("binding desc index out of bounds");
                    }
                }
                Opcode::HostOp => {
                    if instr.flags > 1 {
                        return Err("invalid host_op flags");
                    }
                    if (instr.a as usize) >= self.host_ops.len() {
                        return Err("host_op desc index out of bounds");
                    }
                }
                Opcode::EmitEvent | Opcode::WaitEvent => {
                    if (instr.a as usize) >= self.events.len() {
                        return Err("event desc index out of bounds");
                    }
                }
                Opcode::EmitMessage => {
                    if (instr.a as usize) >= self.messages.len() {
                        return Err("message desc index out of bounds");
                    }
                }
                Opcode::CollectionOp => {
                    check_reg(instr.a)?;
                    if (instr.b as usize) >= self.collections.len() {
                        return Err("collection desc index out of bounds");
                    }
                }
                Opcode::ForEachEnter => {
                    if (instr.a as usize) >= self.for_eaches.len() {
                        return Err("foreach desc index out of bounds");
                    }
                }
                Opcode::PublicGetProp => {
                    check_reg(instr.a)?;
                    if (instr.b as usize) >= self.public_props.len() {
                        return Err("public_prop desc index out of bounds");
                    }
                }
                Opcode::PublicSubscribe => {
                    if (instr.a as usize) >= self.public_subs.len() {
                        return Err("public_sub desc index out of bounds");
                    }
                }
                Opcode::PublicCall => {
                    if (instr.a as usize) >= self.public_calls.len() {
                        return Err("public_call desc index out of bounds");
                    }
                }
                Opcode::LibraryCall => {
                    if instr.flags > 1 {
                        return Err("invalid library_call flags");
                    }
                    if (instr.a as usize) >= self.lib_calls.len() {
                        return Err("lib_call desc index out of bounds");
                    }
                }
            }
        }

        // 3. 深度校验全部侧表描述符内部的寄存器、Effect 槽位、数组长度与跳转目标 PC。
        for d in &self.switch_ints {
            check_pc(d.default_pc)?;
            for &tpc in &d.case_pcs {
                check_pc(tpc)?;
            }
        }
        for d in &self.switch_strs {
            check_pc(d.default_pc)?;
            for &(_, tpc) in &d.cases {
                check_pc(tpc)?;
            }
        }
        for d in &self.seq_conts {
            for &tpc in &d.remaining_pcs {
                check_pc(tpc)?;
            }
        }
        for d in &self.for_conts {
            check_reg(d.first_reg)?;
            check_reg(d.last_reg)?;
            check_reg(d.index_reg)?;
            check_effect_slot(d.effect_slot)?;
            check_pc(d.body_pc)?;
            check_pc(d.completed_pc)?;
        }
        for d in &self.fn_calls {
            if d.arg_regs.len() != d.arg_types.len() {
                return Err("fn_call arg_regs/arg_types length mismatch");
            }
            for &r in &d.arg_regs {
                check_reg(r)?;
            }
            for &r in &d.dst_regs {
                check_reg(r)?;
            }
        }
        for d in &self.vars {
            if let Some(r) = d.eff_reg {
                check_reg(r)?;
            }
            if let Some(slot) = d.effect_slot {
                check_effect_slot(slot)?;
            }
        }
        for d in &self.format_texts {
            check_reg(d.template_reg)?;
            for &r in &d.arg_regs {
                check_reg(r)?;
            }
        }
        for d in &self.math_exprs {
            for &r in &d.arg_regs {
                check_reg(r)?;
            }
        }
        for d in &self.stateful_flows {
            check_effect_slot(d.effect_slot)?;
            if let Some(r) = d.out_reg {
                check_reg(r)?;
            }
            for &r in &d.arg_regs {
                check_reg(r)?;
            }
            let expected_outs = match &d.flow {
                FlowControl::DoN | FlowControl::DoOnce | FlowControl::Gate => 1,
                FlowControl::FlipFlop => 2,
                FlowControl::MultiGate { outputs } => outputs.len(),
                _ => return Err("unexpected non-stateful flow in StatefulFlowDesc"),
            };
            if d.output_pcs.len() != expected_outs {
                return Err("stateful_flow output_pcs length mismatch");
            }
            check_pc(d.fallthrough_pc)?;
            for &tpc in &d.output_pcs {
                check_pc(tpc)?;
            }
        }
        for d in &self.delays {
            check_effect_slot(d.effect_slot)?;
            check_pc(d.completed_pc)?;
        }
        for d in &self.timelines {
            check_effect_slot(d.effect_slot)?;
            if let Some(r) = d.direction_reg {
                check_reg(r)?;
            }
            for &(track_idx, r) in &d.track_regs {
                if track_idx >= d.def.tracks.len() {
                    return Err("timeline track_idx out of bounds");
                }
                check_reg(r)?;
            }
            check_pc(d.update_pc)?;
            check_pc(d.finished_pc)?;
            check_pc(d.fallthrough_pc)?;
            for &(_, tpc) in &d.event_pcs {
                check_pc(tpc)?;
            }
            for w in d.event_pcs.windows(2) {
                if w[0].0 > w[1].0 {
                    return Err("timeline event_pcs not sorted");
                }
            }
        }
        for d in &self.host_ops {
            check_opt_effect_slot(d.effect_slot)?;
            for &(_, r, _) in &d.inputs {
                check_reg(r)?;
            }
            for &(_, r, _) in &d.outputs {
                check_reg(r)?;
            }
            check_pc(d.next_pc)?;
        }
        for d in &self.events {
            check_effect_slot(d.effect_slot)?;
            if let Some(r) = d.target_reg {
                check_reg(r)?;
            }
            for &(_, r, _) in &d.inputs {
                check_reg(r)?;
            }
            for &(_, r, _) in &d.outputs {
                check_reg(r)?;
            }
            check_pc(d.next_pc)?;
        }
        for d in &self.messages {
            check_effect_slot(d.effect_slot)?;
            if let Some(r) = d.eff_reg {
                check_reg(r)?;
            }
            match &d.kind {
                MessageKindDesc::ConsoleLog { in_reg, .. } => check_reg(*in_reg)?,
                MessageKindDesc::PrintString {
                    in_reg,
                    print_to_screen_reg,
                    print_to_log_reg,
                    text_color_reg,
                    duration_reg,
                    key_reg,
                } => {
                    check_reg(*in_reg)?;
                    check_reg(*print_to_screen_reg)?;
                    check_reg(*print_to_log_reg)?;
                    check_reg(*text_color_reg)?;
                    check_reg(*duration_reg)?;
                    check_reg(*key_reg)?;
                }
            }
        }
        for d in &self.collections {
            match &d.kind {
                CollectionOpKind::ArrayMake { item_regs, .. } => {
                    for &r in item_regs {
                        check_reg(r)?;
                    }
                }
                CollectionOpKind::ArrayGet {
                    array_reg,
                    index_reg,
                    ..
                } => {
                    check_reg(*array_reg)?;
                    check_reg(*index_reg)?;
                }
                CollectionOpKind::ArraySet {
                    array_reg,
                    index_reg,
                    value_reg,
                    ..
                } => {
                    check_reg(*array_reg)?;
                    check_reg(*index_reg)?;
                    check_reg(*value_reg)?;
                }
                CollectionOpKind::StructMake { field_regs, .. } => {
                    for &(_, r) in field_regs {
                        check_reg(r)?;
                    }
                }
                CollectionOpKind::StructGet { struct_reg, .. } => {
                    check_reg(*struct_reg)?;
                }
                CollectionOpKind::StructSet {
                    struct_reg,
                    value_reg,
                    ..
                } => {
                    check_reg(*struct_reg)?;
                    check_reg(*value_reg)?;
                }
                CollectionOpKind::EnumConst { .. } => {}
                CollectionOpKind::EnumIs { in_reg, .. } => check_reg(*in_reg)?,
            }
        }
        for d in &self.for_eaches {
            check_effect_slot(d.effect_slot)?;
            check_reg(d.array_reg)?;
            if let Some(r) = d.count_reg {
                check_reg(r)?;
            }
            check_pc(d.completed_pc)?;
        }
        for d in &self.public_props {
            check_reg(d.target_reg)?;
        }
        for d in &self.public_subs {
            check_effect_slot(d.effect_slot)?;
            check_reg(d.target_reg)?;
        }
        for d in &self.public_calls {
            check_effect_slot(d.effect_slot)?;
            check_reg(d.target_reg)?;
            for &(_, _, r, _) in &d.args {
                check_reg(r)?;
            }
            for &(_, r, _) in &d.outputs {
                check_reg(r)?;
            }
            check_pc(d.completed_pc)?;
        }
        for d in &self.lib_calls {
            check_opt_effect_slot(d.effect_slot)?;
            if let Some(r) = d.public_target_reg {
                check_reg(r)?;
            }
            for &(_, _, r, _) in &d.args {
                check_reg(r)?;
            }
            for &(_, r, _) in &d.outputs {
                check_reg(r)?;
            }
            for &(_, r) in &d.error_outputs {
                check_reg(r)?;
            }
            check_pc(d.then_pc)?;
            check_pc(d.failed_pc)?;
        }

        // 4. CFG 零成本闭环检测：移除全部正成本计费点（ChargeBlock，前文已强制 a > 0）及终止/让出指令后，
        // 若仍存在任何零成本控制流环（如 `Jump 0`），立即拒绝该字节码块。
        self.verify_no_uncharged_cycles()?;
        Ok(())
    }

    /// 迭代三色 DFS 检测零成本控制流图是否存在环。
    /// 仅在栈上保存 `(pc, edge_idx)` 游标，直接按需读取侧表出边，彻底消除 `O(N×M)` 后继列表克隆放大。
    fn verify_no_uncharged_cycles(&self) -> Result<(), &'static str> {
        let n = self.code.len();
        // 0 = 未访问, 1 = 当前栈中, 2 = 已完成
        let mut color = vec![0u8; n];
        let mut stack: Vec<(usize, usize)> = Vec::new();

        for start in 0..n {
            if color[start] != 0 {
                continue;
            }
            color[start] = 1;
            stack.push((start, 0));

            while let Some((node, edge_idx)) = stack.last_mut() {
                let cur_pc = *node;
                let cur_edge = *edge_idx;
                if let Some(next_pc_u32) = self.zero_cost_succ_at(cur_pc, cur_edge) {
                    *edge_idx = cur_edge + 1;
                    let next_pc = next_pc_u32 as usize;
                    if next_pc >= n {
                        // `pc == code_len` 为虚拟退出汇点，无出边。
                        continue;
                    }
                    match color[next_pc] {
                        1 => return Err("uncharged control-flow cycle detected"),
                        0 => {
                            color[next_pc] = 1;
                            stack.push((next_pc, 0));
                        }
                        _ => {}
                    }
                } else {
                    color[cur_pc] = 2;
                    stack.pop();
                }
            }
        }
        Ok(())
    }

    /// 零分配按索引返回单条指令在不经过正成本 `ChargeBlock` 时的第 `edge_idx` 条直接后继 PC。
    #[inline]
    fn zero_cost_succ_at(&self, pc: usize, edge_idx: usize) -> Option<u32> {
        use super::opcode::Opcode;
        let instr = self.code[pc];
        let fallthrough = (pc + 1) as u32;
        match instr.op {
            // 计费屏障、主动让出或终止/弹续体点：无零成本直接出边（续体循环重入在执行器内均有独立正成本扣费）。
            Opcode::ChargeBlock
            | Opcode::Yield
            | Opcode::Return
            | Opcode::Trap
            | Opcode::EndBranch
            | Opcode::BreakFor => None,
            Opcode::Jump => (edge_idx == 0).then(|| instr.jump_target()),
            Opcode::JumpIfFalse | Opcode::JumpIfTrue | Opcode::EnterWhileCont => match edge_idx {
                0 => Some(fallthrough),
                1 => Some(instr.jump_target()),
                _ => None,
            },
            Opcode::SwitchInt => {
                let d = &self.switch_ints[instr.b as usize];
                if edge_idx == 0 {
                    Some(d.default_pc)
                } else {
                    d.case_pcs.get(edge_idx - 1).copied()
                }
            }
            Opcode::SwitchStr => {
                let d = &self.switch_strs[instr.b as usize];
                if edge_idx == 0 {
                    Some(d.default_pc)
                } else {
                    d.cases.get(edge_idx - 1).map(|&(_, tpc)| tpc)
                }
            }
            Opcode::PushSeqCont => {
                let d = &self.seq_conts[instr.a as usize];
                if edge_idx == 0 {
                    Some(fallthrough)
                } else {
                    d.remaining_pcs.get(edge_idx - 1).copied()
                }
            }
            Opcode::EnterForCont => {
                let d = &self.for_conts[instr.a as usize];
                match edge_idx {
                    0 => Some(d.body_pc),
                    1 => Some(d.completed_pc),
                    _ => None,
                }
            }
            Opcode::StatefulFlow => {
                let d = &self.stateful_flows[instr.a as usize];
                if edge_idx == 0 {
                    Some(d.fallthrough_pc)
                } else {
                    d.output_pcs.get(edge_idx - 1).copied()
                }
            }
            Opcode::Delay => (edge_idx == 0).then(|| self.delays[instr.b as usize].completed_pc),
            Opcode::TimelineOp => {
                let d = &self.timelines[instr.a as usize];
                match edge_idx {
                    0 => Some(d.update_pc),
                    1 => Some(d.finished_pc),
                    2 => Some(d.fallthrough_pc),
                    i => d.event_pcs.get(i - 3).map(|&(_, tpc)| tpc),
                }
            }
            Opcode::HostOp => (edge_idx == 0).then(|| {
                if instr.flags == 0 {
                    fallthrough
                } else {
                    self.host_ops[instr.a as usize].next_pc
                }
            }),
            Opcode::EmitEvent | Opcode::WaitEvent => {
                (edge_idx == 0).then(|| self.events[instr.a as usize].next_pc)
            }
            Opcode::ForEachEnter => {
                (edge_idx == 0).then(|| self.for_eaches[instr.a as usize].completed_pc)
            }
            Opcode::PublicCall => {
                (edge_idx == 0).then(|| self.public_calls[instr.a as usize].completed_pc)
            }
            Opcode::LibraryCall => {
                if instr.flags == 0 {
                    (edge_idx == 0).then_some(fallthrough)
                } else {
                    let d = &self.lib_calls[instr.a as usize];
                    match edge_idx {
                        0 => Some(d.then_pc),
                        1 => Some(d.failed_pc),
                        _ => None,
                    }
                }
            }
            // 普通顺序执行指令：仅存在唯一顺序后继 `pc + 1`。
            _ => (edge_idx == 0).then_some(fallthrough),
        }
    }
}

/// 整个 `PreparedProgram` 编译产出的不可变字节码模块。
#[derive(Debug)]
pub(crate) struct BytecodeModule {
    pub chunks: Box<[CompiledChunk]>,
    pub entry_index: BTreeMap<EntryKey, u16>,
}

impl DebugTable {
    pub(crate) fn estimated_bytes(&self) -> usize {
        use std::mem::size_of;
        let mut total = self.points.len().saturating_mul(size_of::<DebugPoint>())
            .saturating_add(self.pins.len().saturating_mul(size_of::<DebugPinBinding>()))
            .saturating_add(self.locals.len().saturating_mul(size_of::<DebugLocalMeta>()))
            .saturating_add(
                (self.input_ports.len() + self.output_ports.len())
                    .saturating_mul(size_of::<DebugPortMeta>()),
            );
        for p in &self.points {
            total = total.saturating_add(p.node_id.len());
        }
        for pin in &self.pins {
            total = total
                .saturating_add(pin.node_id.len())
                .saturating_add(pin.pin.len());
        }
        for local in &self.locals {
            total = total.saturating_add(local.name.len());
        }
        for port in self.input_ports.iter().chain(self.output_ports.iter()) {
            total = total.saturating_add(port.name.len());
        }
        total
    }
}

impl CompiledChunk {
    pub(crate) fn estimated_bytes(&self) -> usize {
        use std::mem::size_of;
        let mut total = size_of::<Self>()
            .saturating_add(self.code.len().saturating_mul(size_of::<Instr>()))
            .saturating_add(self.consts.len().saturating_mul(size_of::<VmVal>()))
            .saturating_add(self.types.len().saturating_mul(size_of::<ValueType>()))
            .saturating_add(self.ternary_descs.len().saturating_mul(size_of::<[u16; 3]>()))
            .saturating_add(self.switch_ints.len().saturating_mul(size_of::<SwitchIntDesc>()))
            .saturating_add(self.switch_strs.len().saturating_mul(size_of::<SwitchStrDesc>()))
            .saturating_add(self.seq_conts.len().saturating_mul(size_of::<SeqContDesc>()))
            .saturating_add(self.for_conts.len().saturating_mul(size_of::<ForContDesc>()))
            .saturating_add(self.fn_calls.len().saturating_mul(size_of::<FnCallDesc>()))
            .saturating_add(self.vars.len().saturating_mul(size_of::<VarDesc>()))
            .saturating_add(self.format_texts.len().saturating_mul(size_of::<FormatTextDesc>()))
            .saturating_add(self.math_exprs.len().saturating_mul(size_of::<MathExprDesc>()))
            .saturating_add(self.stateful_flows.len().saturating_mul(size_of::<StatefulFlowDesc>()))
            .saturating_add(self.delays.len().saturating_mul(size_of::<DelayDesc>()))
            .saturating_add(self.timelines.len().saturating_mul(size_of::<TimelineDesc>()))
            .saturating_add(self.bindings.len().saturating_mul(size_of::<BindingDesc>()))
            .saturating_add(self.host_ops.len().saturating_mul(size_of::<HostOpDesc>()))
            .saturating_add(self.events.len().saturating_mul(size_of::<EventDesc>()))
            .saturating_add(self.messages.len().saturating_mul(size_of::<MessageDesc>()))
            .saturating_add(self.collections.len().saturating_mul(size_of::<CollectionDesc>()))
            .saturating_add(self.for_eaches.len().saturating_mul(size_of::<ForEachDesc>()))
            .saturating_add(self.public_props.len().saturating_mul(size_of::<PublicPropDesc>()))
            .saturating_add(self.public_subs.len().saturating_mul(size_of::<PublicSubDesc>()))
            .saturating_add(self.public_calls.len().saturating_mul(size_of::<PublicCallDesc>()))
            .saturating_add(self.lib_calls.len().saturating_mul(size_of::<LibraryCallDesc>()))
            .saturating_add(self.traps.len().saturating_mul(size_of::<String>()))
            .saturating_add(
                (self.inputs.len() + self.outputs.len())
                    .saturating_mul(size_of::<(PortId, ValueType)>()),
            )
            .saturating_add(self.local_defaults.len().saturating_mul(size_of::<VmVal>()))
            .saturating_add(self.demand_regions.len().saturating_mul(size_of::<DemandRegion>()))
            .saturating_add(self.pc_to_node.len().saturating_mul(size_of::<(u32, String)>()))
            .saturating_add(self.debug.estimated_bytes());

        for v in self.consts.iter().chain(self.local_defaults.iter()) {
            if !v.is_inline() {
                total = total.saturating_add(v.byte_size());
            }
        }
        for d in &self.switch_ints {
            total = total.saturating_add(d.case_pcs.len().saturating_mul(size_of::<u32>()));
        }
        for d in &self.switch_strs {
            total = total.saturating_add(d.cases.len().saturating_mul(size_of::<(String, u32)>()));
            for (label, _) in &d.cases {
                total = total.saturating_add(label.len());
            }
        }
        for d in &self.seq_conts {
            total = total.saturating_add(d.remaining_pcs.len().saturating_mul(size_of::<u32>()));
        }
        for d in &self.fn_calls {
            total = total
                .saturating_add(
                    (d.arg_regs.len() + d.dst_regs.len()).saturating_mul(size_of::<u16>()),
                )
                .saturating_add(d.arg_types.len().saturating_mul(size_of::<ValueType>()));
        }
        for d in &self.format_texts {
            total = total.saturating_add(d.arg_regs.len().saturating_mul(size_of::<u16>()));
        }
        for d in &self.math_exprs {
            total = total.saturating_add(d.arg_regs.len().saturating_mul(size_of::<u16>()));
        }
        for d in &self.stateful_flows {
            total = total
                .saturating_add(d.node_id.len())
                .saturating_add(d.arg_regs.len().saturating_mul(size_of::<u16>()))
                .saturating_add(d.output_pcs.len().saturating_mul(size_of::<u32>()));
        }
        for d in &self.delays {
            total = total.saturating_add(d.node_id.len());
        }
        for d in &self.timelines {
            total = total
                .saturating_add(d.node_id.len())
                .saturating_add(d.track_regs.len().saturating_mul(size_of::<(usize, u16)>()))
                .saturating_add(d.event_pcs.len().saturating_mul(size_of::<(String, u32)>()));
            for (k, _) in &d.event_pcs {
                total = total.saturating_add(k.len());
            }
        }
        for d in &self.host_ops {
            total = total
                .saturating_add(d.node_id.len())
                .saturating_add(
                    (d.inputs.len() + d.outputs.len())
                        .saturating_mul(size_of::<(String, u16, ValueType)>()),
                );
            for (k, _, _) in d.inputs.iter().chain(d.outputs.iter()) {
                total = total.saturating_add(k.len());
            }
        }
        for d in &self.events {
            total = total
                .saturating_add(d.node_id.len())
                .saturating_add(
                    (d.inputs.len() + d.outputs.len())
                        .saturating_mul(size_of::<(String, u16, ValueType)>()),
                );
            for (k, _, _) in d.inputs.iter().chain(d.outputs.iter()) {
                total = total.saturating_add(k.len());
            }
        }
        for d in &self.messages {
            total = total.saturating_add(d.node_id.len());
            if let MessageKindDesc::ConsoleLog {
                prefix: Some(prefix),
                ..
            } = &d.kind
            {
                total = total.saturating_add(prefix.len());
            }
        }
        for d in &self.collections {
            total = total.saturating_add(d.node_id.len());
            match &d.kind {
                CollectionOpKind::ArrayMake { item_regs, .. } => {
                    total = total.saturating_add(item_regs.len().saturating_mul(size_of::<u16>()));
                }
                CollectionOpKind::StructMake { field_regs, .. } => {
                    total = total.saturating_add(
                        field_regs
                            .len()
                            .saturating_mul(size_of::<(FieldId, u16)>()),
                    );
                }
                _ => {}
            }
        }
        for d in &self.for_eaches {
            total = total.saturating_add(d.node_id.len());
        }
        for d in &self.public_props {
            total = total.saturating_add(d.node_id.len());
        }
        for d in &self.public_subs {
            total = total.saturating_add(d.node_id.len());
        }
        for d in &self.public_calls {
            total = total
                .saturating_add(d.node_id.len())
                .saturating_add(
                    d.args
                        .len()
                        .saturating_mul(size_of::<(String, Option<PortId>, u16, ValueType)>()),
                )
                .saturating_add(
                    d.outputs
                        .len()
                        .saturating_mul(size_of::<(String, u16, ValueType)>()),
                );
            for (k, _, _, _) in &d.args {
                total = total.saturating_add(k.len());
            }
            for (k, _, _) in &d.outputs {
                total = total.saturating_add(k.len());
            }
        }
        for d in &self.lib_calls {
            total = total
                .saturating_add(d.node_id.len())
                .saturating_add(
                    d.args
                        .len()
                        .saturating_mul(size_of::<(String, Option<PortId>, u16, ValueType)>()),
                )
                .saturating_add(
                    d.outputs
                        .len()
                        .saturating_mul(size_of::<(String, u16, ValueType)>()),
                )
                .saturating_add(
                    d.error_outputs
                        .len()
                        .saturating_mul(size_of::<(String, u16)>()),
                );
            for (k, _, _, _) in &d.args {
                total = total.saturating_add(k.len());
            }
            for (k, _, _) in &d.outputs {
                total = total.saturating_add(k.len());
            }
            for (k, _) in &d.error_outputs {
                total = total.saturating_add(k.len());
            }
        }
        for msg in &self.traps {
            total = total.saturating_add(msg.len());
        }
        for (_, node_id) in &self.pc_to_node {
            total = total.saturating_add(node_id.len());
        }
        total
    }
}

impl BytecodeModule {
    /// 模块级静态验证：校验全部 Chunk、入口索引映射以及跨 Chunk 调用/ForEach 签名契约。
    pub(crate) fn verify(&self) -> Result<(), &'static str> {
        for chunk in &self.chunks {
            chunk.verify()?;
        }
        for (&entry_key, &idx) in &self.entry_index {
            let Some(chunk) = self.chunks.get(idx as usize) else {
                return Err("entry_index chunk out of bounds");
            };
            if chunk.entry_key != entry_key {
                return Err("entry_index key mismatches chunk entry_key");
            }
        }
        for chunk in &self.chunks {
            for d in &chunk.fn_calls {
                let Some(callee) = self.chunks.get(d.callee_chunk as usize) else {
                    return Err("fn_call callee_chunk out of bounds");
                };
                if d.arg_regs.len() != callee.inputs.len() {
                    return Err("fn_call arg count mismatches callee inputs");
                }
                if d.dst_regs.len() != callee.outputs.len() {
                    return Err("fn_call dst count mismatches callee outputs");
                }
            }
            for d in &chunk.for_eaches {
                let Some(body) = self.chunks.get(d.body_chunk as usize) else {
                    return Err("foreach body_chunk out of bounds");
                };
                if body.entry_key != d.body_entry {
                    return Err("foreach body_chunk entry_key mismatch");
                }
            }
        }
        Ok(())
    }

    #[inline]
    pub(crate) fn chunk_index(&self, entry: EntryKey) -> Option<u16> {
        self.entry_index.get(&entry).copied()
    }

    #[inline]
    pub(crate) fn chunk(&self, idx: u16) -> &CompiledChunk {
        &self.chunks[idx as usize]
    }

    /// 估算整个字节码模块（指令、常量、描述符侧表与冷调试表）的常驻字节数。
    pub(crate) fn estimated_bytes(&self) -> usize {
        use std::mem::size_of;
        let mut total = size_of::<Self>()
            .saturating_add(
                self.entry_index
                    .len()
                    .saturating_mul(size_of::<(EntryKey, u16)>().saturating_add(24)),
            );
        for chunk in &self.chunks {
            total = total.saturating_add(chunk.estimated_bytes());
        }
        total
    }
}

/// 无堆分配的字节码常驻预算预估（供 `PreparedProgram::preflight_cost` 预约上限使用）。
pub(crate) fn estimate_bytecode_preflight_bytes(program: &crate::CompiledProgram) -> usize {
    use std::mem::size_of;
    if program.entries.is_empty() {
        return 0;
    }
    let mut total = size_of::<BytecodeModule>().saturating_add(
        program
            .entries
            .len()
            .saturating_mul(size_of::<(EntryKey, u16)>().saturating_add(24)),
    );
    for entry in program.entries.values() {
        total = total.saturating_add(size_of::<CompiledChunk>().saturating_add(256));
        for port in entry.inputs.iter().chain(&entry.outputs) {
            total = total.saturating_add(
                size_of::<(PortId, ValueType)>()
                    .saturating_add(size_of::<DebugPortMeta>())
                    .saturating_add(port.name.len())
                    .saturating_add(64),
            );
        }
        if let Some(graph) = program.graphs.get(&entry.graph) {
            for (node_id, node) in &graph.nodes {
                let pins = node.input_types.len().saturating_add(node.output_types.len());
                total = total
                    .saturating_add(512)
                    .saturating_add(node_id.len().saturating_mul(pins.saturating_add(8)))
                    .saturating_add(pins.saturating_mul(size_of::<DebugPinBinding>() + 64));
                for key in node.input_types.keys().chain(node.output_types.keys()) {
                    total = total.saturating_add(key.len().saturating_mul(4));
                }
                match &node.kind {
                    crate::NodeKind::Const { value } => {
                        total = total.saturating_add(crate::run_support::value_bytes(value));
                    }
                    crate::NodeKind::ConsoleLog {
                        prefix: Some(prefix),
                    } => {
                        total = total.saturating_add(prefix.len());
                    }
                    crate::NodeKind::FlowControl(crate::FlowControl::SwitchOnString {
                        cases,
                        ..
                    }) => {
                        total = total.saturating_add(
                            cases.len().saturating_mul(size_of::<(String, u32)>()),
                        );
                        for (_, label) in cases {
                            total = total.saturating_add(label.len());
                        }
                    }
                    crate::NodeKind::Timeline(def) => {
                        for track in &def.tracks {
                            total = total
                                .saturating_add(size_of::<(String, u32)>())
                                .saturating_add(track.id.len());
                        }
                    }
                    _ => {}
                }
            }
            if let Some(locals) = program.locals.get(&entry.graph) {
                for local in locals.values() {
                    total = total
                        .saturating_add(size_of::<DebugLocalMeta>() + size_of::<VmVal>() + 32)
                        .saturating_add(local.name.len())
                        .saturating_add(crate::run_support::value_bytes(&local.default));
                }
            }
        }
    }
    total
}
