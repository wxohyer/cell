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
    /// 非事件轨道输出寄存器（与 `def.tracks` 中对应轨道的 `(track_id, reg)` 映射）。
    pub track_regs: Box<[(String, u16)]>,
    /// 事件轨道引脚名 -> 目标 PC 映射。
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

    /// 冻结后轻量字节码静态验证器：校验寄存器边界、侧表索引、跳转目标、编码 flags 与 `DemandRegion` 不重叠不变量。
    pub(crate) fn verify(&self) -> Result<(), &'static str> {
        use super::opcode::{MathBinaryOp, MathUnaryOp, Opcode, decode_compare_mode};

        let code_len = u32::try_from(self.code.len()).map_err(|_| "code len overflow")?;
        let reg_count = self.reg_count;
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

        // 1. 校验 DemandRegion 严格有序且互不重叠。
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
                Opcode::ChargeBlock
                | Opcode::EndBranch
                | Opcode::CheckSyncAsync
                | Opcode::Yield => {}
                Opcode::Return => {
                    let end = instr
                        .a
                        .checked_add(instr.b)
                        .ok_or("return range overflow")?;
                    if end > reg_count {
                        return Err("return register range out of bounds");
                    }
                }
                Opcode::Trap => {
                    if (instr.a as usize) >= self.traps.len() {
                        return Err("trap index out of bounds");
                    }
                }
                Opcode::LoadNone | Opcode::LoadBool | Opcode::SelfVal | Opcode::OwnerVal => {
                    check_reg(instr.a)?
                }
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
                    check_reg(instr.a)?;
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
                    if instr.a >= self.effect_slot_count || instr.a == u16::MAX {
                        return Err("effect slot out of bounds");
                    }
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
                    if (instr.a as usize) >= self.stateful_flows.len() {
                        return Err("stateful_flow desc index out of bounds");
                    }
                }
                Opcode::Delay => {
                    check_reg(instr.a)?;
                    if (instr.b as usize) >= self.delays.len() {
                        return Err("delay desc index out of bounds");
                    }
                }
                Opcode::TimelineOp => {
                    if (instr.a as usize) >= self.timelines.len() {
                        return Err("timeline desc index out of bounds");
                    }
                }
                Opcode::GetBinding => {
                    check_reg(instr.a)?;
                    if (instr.b as usize) >= self.bindings.len() {
                        return Err("binding desc index out of bounds");
                    }
                }
                Opcode::HostOp => {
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
                    if (instr.a as usize) >= self.lib_calls.len() {
                        return Err("lib_call desc index out of bounds");
                    }
                }
            }
        }

        // 3. 校验侧表描述符中的跳转目标 PC 合法。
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
            check_pc(d.body_pc)?;
            check_pc(d.completed_pc)?;
        }
        for d in &self.stateful_flows {
            check_pc(d.fallthrough_pc)?;
            for &tpc in &d.output_pcs {
                check_pc(tpc)?;
            }
        }
        for d in &self.delays {
            check_pc(d.completed_pc)?;
        }
        for d in &self.timelines {
            check_pc(d.update_pc)?;
            check_pc(d.finished_pc)?;
            check_pc(d.fallthrough_pc)?;
            for &(_, tpc) in &d.event_pcs {
                check_pc(tpc)?;
            }
        }
        for d in &self.host_ops {
            check_pc(d.next_pc)?;
        }
        for d in &self.events {
            check_pc(d.next_pc)?;
        }
        for d in &self.for_eaches {
            check_pc(d.completed_pc)?;
        }
        for d in &self.public_calls {
            check_pc(d.completed_pc)?;
        }
        for d in &self.lib_calls {
            check_pc(d.then_pc)?;
            check_pc(d.failed_pc)?;
        }
        Ok(())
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
                .saturating_add(d.track_regs.len().saturating_mul(size_of::<(String, u16)>()))
                .saturating_add(d.event_pcs.len().saturating_mul(size_of::<(String, u32)>()));
            for (k, _) in &d.track_regs {
                total = total.saturating_add(k.len());
            }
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
