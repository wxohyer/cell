//! 编译后的不可变字节码模块与描述符侧表。
//!
//! 所有描述符在 `PreparedProgram::prepare` 阶段一次性生成并冻结为只读切片，
//! 运行期 `exec_fast` 仅通过整数索引直访，零哈希、零字符串查找。

use super::{Instr, VmVal};
use crate::{EntryKey, ValueType};
use blueprint_definition::{GraphId, MathExpression, PortId, VariableId};
use std::collections::BTreeMap;
use std::sync::Arc;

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

/// 纯数据序言区间，用于在 `host.state_epoch` 变更时将未提交的纯求值回退到序言起点重算。
#[derive(Clone, Copy, Debug)]
pub(crate) struct DemandRegion {
    pub start_pc: u32,
    pub end_pc: u32,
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
    /// 帧进入时一次性计费的保留字节数估算。
    pub frame_retained_bytes: usize,
    /// 含状态依赖纯节点的序言 PC 区间（按 `start_pc` 升序）。
    pub demand_regions: Box<[DemandRegion]>,
    /// 冷错误定位表：按 `start_pc` 升序映射回 `(start_pc, node_id)`，仅在 Fault 时二分查找。
    pub pc_to_node: Box<[(u32, String)]>,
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

    /// 查找指定 PC 是否处于未提交的状态依赖纯求值序言中。
    pub(crate) fn demand_region_start(&self, pc: u32) -> Option<u32> {
        let idx = self
            .demand_regions
            .partition_point(|region| region.start_pc <= pc);
        if idx == 0 {
            return None;
        }
        let region = self.demand_regions[idx - 1];
        (pc < region.end_pc).then_some(region.start_pc)
    }
}

/// 整个 `PreparedProgram` 编译产出的不可变字节码模块。
#[derive(Debug)]
pub(crate) struct BytecodeModule {
    pub chunks: Box<[CompiledChunk]>,
    pub entry_index: BTreeMap<EntryKey, u16>,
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
}
