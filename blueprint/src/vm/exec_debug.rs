//! 寄存器字节码虚拟机的调试执行与检视支持（`exec_debug`）。
//!
//! 职责边界：
//! - 复用 `CompiledChunk::debug`（冷侧表）与 `FastVm::run_loop::<true>`（编译期单步特化），
//!   在不向 `exec_fast` 热循环注入任何调试分支的前提下，支持运行中动态附加断点/单步/轨迹捕获、
//!   真实现场栈快照（`arguments`/`locals`/`local_epoch`/`outputs`/`temporaries`）、
//!   引脚监视（`debug_watch`）与故障快照（`debug_failure_snapshot`）。

use super::chunk::{CompiledChunk, DebugLocalMeta, DebugPinBinding, DebugPoint, DebugPortMeta};
use super::exec_fast::{FastVm, VmFrame};
use crate::{
    DebugPause, DebugPhase, DebugPinState, EffectCallId, EntryKey, FrameId, Host, InvocationState,
    NodeKind, Value, ValueType,
};
use blueprint_definition::GraphId;

/// 供 `ProgramInvocation::snapshot_frames` 直接读取的单个 `FastVm` 帧调试视图。
pub(crate) struct FastDebugFrameData {
    pub frame: FrameId,
    pub graph: GraphId,
    pub entry: EntryKey,
    pub node_id: Option<String>,
    pub local_epoch: u64,
    pub arguments: Vec<(
        String,
        Option<blueprint_definition::PortId>,
        ValueType,
        Value,
    )>,
    pub locals: Vec<(
        blueprint_definition::LocalVariableId,
        String,
        ValueType,
        Value,
    )>,
    pub outputs: Vec<(
        String,
        Option<blueprint_definition::PortId>,
        ValueType,
        Option<Value>,
    )>,
    pub temporaries: Vec<(String, ValueType, Value)>,
}

/// 单步推进一次 `FastVm` 调试指令后的事件摘要。
pub(crate) struct FastDebugStepOutcome {
    pub steps_consumed: u32,
    pub depth_before: usize,
    pub depth_after: usize,
    pub top_frame_after: Option<(FrameId, GraphId, u32, u64)>,
    pub effect_call: Option<EffectCallId>,
}

impl FastVm {
    /// 启用调试追踪：为当前所有活跃帧补齐稳定 `FrameId` 并打开 `debug_tracking`。
    /// 若在首步执行前即开启调试，同时初始化根帧已写寄存器位图（参数与局部变量槽），避免未求值寄存器被误报为 Cached。
    pub(crate) fn enable_debug_tracking(&mut self) {
        self.debug_tracking = true;
        let pre_step = !self.stepped;
        for frame in &mut self.frames {
            let _ = frame.ensure_frame_id();
            if pre_step && !frame.reg_written_tracked {
                let chunk = self.module.chunk(frame.chunk_idx);
                for slot in 0..chunk.inputs.len() {
                    frame.reg_written.mark_ready(slot as u16);
                }
                for i in 0..chunk.local_defaults.len() {
                    frame.reg_written.mark_ready(chunk.local_base + i as u16);
                }
                frame.reg_written_tracked = true;
            }
        }
    }

    #[inline]
    pub(crate) fn frame_depth(&self) -> usize {
        self.frames.len()
    }

    #[inline]
    pub(crate) fn set_state(&mut self, state: InvocationState) {
        self.state = state;
    }

    #[inline]
    pub(crate) fn set_last_source(&mut self, source: Option<crate::SourceLocation>) {
        self.last_source = source;
    }

    /// 获取帧的轨迹去重槽位（供 `record_debug_trace` 复用）。
    pub(crate) fn frame_trace_visit_mut(
        &mut self,
        frame_id: FrameId,
    ) -> Option<&mut Option<(u64, u8)>> {
        self.frames
            .iter_mut()
            .find(|f| f.id.get() == Some(&frame_id))
            .map(|f| &mut f.trace_visit)
    }

    /// 查找当前栈顶帧当前 `pc` 下尚未处理的下一个 `DebugPoint`。
    pub(crate) fn peek_next_debug_point(&mut self) -> Option<(FrameId, GraphId, u64, DebugPoint)> {
        let frame = self.frames.last_mut()?;
        let fid = frame.ensure_frame_id();
        let pc = frame.pc;
        let chunk = self.module.chunk(frame.chunk_idx);
        let points = chunk.debug.points_at_pc(pc);
        if points.is_empty() {
            return None;
        }
        let next_idx = match frame.debug_point_cursor {
            Some((cursor_pc, idx)) if cursor_pc == pc => idx,
            _ => 0,
        };
        let point = points.get(next_idx)?.clone();
        // `BeforeNode` 表示进入一次新的节点访问，仅推进独立的 `debug_ordinal`，严禁污染业务 `frame.ordinal`。
        if point.phase == DebugPhase::BeforeNode {
            let ordinal = frame.debug_ordinal.saturating_add(1);
            Some((fid, chunk.graph_id, ordinal, point))
        } else {
            Some((fid, chunk.graph_id, frame.debug_ordinal.max(1), point))
        }
    }

    /// 将当前栈顶帧的 `DebugPoint` 游标前移一位（仅在确认不暂停或已处理该点后调用）。
    pub(crate) fn consume_debug_point(&mut self, phase: DebugPhase) {
        let Some(frame) = self.frames.last_mut() else {
            return;
        };
        let pc = frame.pc;
        let next_idx = match frame.debug_point_cursor {
            Some((cursor_pc, idx)) if cursor_pc == pc => idx + 1,
            _ => 1,
        };
        if phase == DebugPhase::BeforeNode {
            frame.debug_ordinal = frame.debug_ordinal.saturating_add(1);
        }
        frame.debug_point_cursor = Some((pc, next_idx));
    }

    /// 检查外部 `host.state_epoch` 并在变更时回退未提交的状态依赖纯序言。
    pub(crate) fn sync_host_epoch_for_debug(&mut self, host: &dyn Host) {
        let epoch = host.state_epoch(&self.scope);
        if self.host_epoch != Some(epoch) {
            self.rollback_provisional_pure();
            self.host_epoch = Some(epoch);
            if let Some(f) = self.frames.last_mut() {
                f.debug_point_cursor = None;
            }
        }
    }

    /// 租借单次调试步进预算并执行恰好 1 条字节码指令（复用于 `run_loop::<true>`）。
    pub(crate) fn step_one_debug_instr(
        &mut self,
        host: &mut dyn Host,
        max_steps: u32,
    ) -> FastDebugStepOutcome {
        let depth_before = self.frames.len();
        self.last_effect_call = None;
        if max_steps == 0 {
            self.state = InvocationState::Yielded;
            return FastDebugStepOutcome {
                steps_consumed: 0,
                depth_before,
                depth_after: depth_before,
                top_frame_after: self.top_frame_meta(),
                effect_call: None,
            };
        }

        let leased = match self.budget.lease_steps(max_steps) {
            Ok(n) => n,
            Err(err) => {
                self.state = if self.budget.is_cancelled() {
                    InvocationState::Cancelled
                } else {
                    InvocationState::Faulted(err.clone())
                };
                let settled = self.settle_executed_debt_on_terminal();
                return FastDebugStepOutcome {
                    steps_consumed: settled,
                    depth_before,
                    depth_after: self.frames.len(),
                    top_frame_after: self.top_frame_meta(),
                    effect_call: None,
                };
            }
        };

        self.stepped = true;
        self.extra_steps_this_step = 0;
        self.state = InvocationState::Ready;
        let mut remaining = leased;

        // 优先清偿已执行动态操作欠款与小切片块欠款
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
                    self.state =
                        InvocationState::Faulted("execution step budget exhausted".to_owned());
                    consumed = consumed.saturating_add(self.settle_executed_debt_on_terminal());
                } else {
                    self.state = InvocationState::Yielded;
                }
                return FastDebugStepOutcome {
                    steps_consumed: consumed,
                    depth_before,
                    depth_after: self.frames.len(),
                    top_frame_after: self.top_frame_meta(),
                    effect_call: None,
                };
            }
        }

        let prev_pc = self.frames.last().map(|f| f.pc);
        let result = self.run_loop::<true>(host, &mut remaining);
        let mut consumed = leased
            .saturating_sub(remaining)
            .saturating_add(std::mem::take(&mut self.extra_steps_this_step));
        self.budget.refund_steps(remaining);

        // 若指令推进了 PC 或切换了帧，重置新位置的调试点游标，确保目标 PC 的检查点正常触发。
        let new_depth = self.frames.len();
        if let Some(top) = self.frames.last_mut() {
            let _ = top.ensure_frame_id();
            if new_depth != depth_before || prev_pc != Some(top.pc) {
                top.debug_point_cursor = None;
            }
        }

        if let Err(err) = result {
            self.populate_fault_source();
            self.state = if self.budget.is_cancelled() {
                InvocationState::Cancelled
            } else {
                InvocationState::Faulted(err)
            };
        }
        // 终态同样结算已执行动态操作超额欠款，确保调试模式与快速模式步数口径完全一致。
        if self.is_terminal() && self.executed_step_debt > 0 {
            let settled = self.settle_executed_debt_on_terminal();
            consumed = consumed.saturating_add(settled);
        }

        FastDebugStepOutcome {
            steps_consumed: consumed,
            depth_before,
            depth_after: self.frames.len(),
            top_frame_after: self.top_frame_meta(),
            effect_call: self.last_effect_call.take(),
        }
    }

    fn top_frame_meta(&mut self) -> Option<(FrameId, GraphId, u32, u64)> {
        let frame = self.frames.last_mut()?;
        let fid = frame.ensure_frame_id();
        let graph = self.module.chunk(frame.chunk_idx).graph_id;
        Some((fid, graph, frame.pc, frame.debug_ordinal))
    }

    /// 返回当前帧栈顶部对应的源码节点 ID（若存在）。
    pub(crate) fn top_node_id(&self) -> Option<String> {
        let frame = self.frames.last()?;
        let chunk = self.module.chunk(frame.chunk_idx);
        if let Some(pending) = &self.pending_suspend {
            return Some(pending.node_id().to_owned());
        }
        chunk.node_at_pc(frame.pc).map(str::to_owned)
    }

    /// 为 `snapshot_frames` 提取按栈顶到栈底顺序的完整帧数据（读取真实寄存器值）。
    pub(crate) fn collect_debug_frames(
        &self,
        pause: Option<&DebugPause>,
    ) -> Vec<FastDebugFrameData> {
        let mut out = Vec::with_capacity(self.frames.len());
        for (idx, frame) in self.frames.iter().enumerate().rev() {
            let chunk = self.module.chunk(frame.chunk_idx);
            let is_top = idx + 1 == self.frames.len();
            let fid = frame.ensure_frame_id();
            let node_id = if is_top {
                if let Some(p) = pause.filter(|p| p.cursor.frame == fid) {
                    Some(p.cursor.runtime_node.clone())
                } else if let Some(pending) = &self.pending_suspend {
                    Some(pending.node_id().to_owned())
                } else {
                    chunk.node_at_pc(frame.pc).map(str::to_owned)
                }
            } else {
                chunk
                    .node_at_pc(frame.pc.saturating_sub(1))
                    .or_else(|| chunk.node_at_pc(frame.pc))
                    .map(str::to_owned)
            };

            // 1. 实参（寄存器 0..input_ports.len()）
            let arguments = chunk
                .debug
                .input_ports
                .iter()
                .enumerate()
                .map(|(i, port): (usize, &DebugPortMeta)| {
                    let val = self
                        .value_stack
                        .get(frame.base + i)
                        .map(|v| v.to_value_cloned())
                        .unwrap_or(Value::None);
                    (port.name.clone(), Some(port.id), port.ty.clone(), val)
                })
                .collect();

            // 2. 图局部变量（寄存器 local_base..local_base + locals.len()）
            let local_base = frame.base + chunk.local_base as usize;
            let locals = chunk
                .debug
                .locals
                .iter()
                .enumerate()
                .map(|(i, meta): (usize, &DebugLocalMeta)| {
                    let val = self
                        .value_stack
                        .get(local_base + i)
                        .map(|v| v.to_value_cloned())
                        .unwrap_or(Value::None);
                    (meta.id, meta.name.clone(), meta.ty.clone(), val)
                })
                .collect();

            // 3. 声明输出（活跃帧通常尚未返回，标记为 None；若已在挂起或完成前存在则读）
            let outputs = chunk
                .debug
                .output_ports
                .iter()
                .map(|port| (port.name.clone(), Some(port.id), port.ty.clone(), None))
                .collect();

            // 4. 当前节点的临时引脚值（与 read_debug_pin 共用统一有效性判定，避免 Snapshot 与 Watch 矛盾）
            let mut temporaries = Vec::new();
            if let Some(nid) = node_id.as_deref() {
                for binding in chunk.debug.pins_for_node(nid) {
                    if !binding.input && binding.effect_slot == u16::MAX {
                        continue;
                    }
                    if let (Some(pub_val), DebugPinState::Cached) =
                        self.resolve_debug_binding(frame, chunk, fid, nid, binding, pause)
                    {
                        let name = if binding.input {
                            binding.pin.clone()
                        } else {
                            format!("output.{}", binding.pin)
                        };
                        temporaries.push((name, pub_val.value_type(), pub_val));
                    }
                }
            }

            out.push(FastDebugFrameData {
                frame: fid,
                graph: chunk.graph_id,
                entry: chunk.entry_key,
                node_id,
                local_epoch: frame.local_epoch,
                arguments,
                locals,
                outputs,
                temporaries,
            });
        }
        out
    }

    /// 供 `debug_watch` 从指定 `FastVm` 帧中直接读取引脚实时值（零求值、零副作用）。
    pub(crate) fn read_debug_pin(
        &self,
        frame_id: FrameId,
        graph_id: GraphId,
        node_id: &str,
        pin: &str,
        input: bool,
        pause: Option<&DebugPause>,
    ) -> Result<(Option<Value>, DebugPinState), String> {
        let frame = self
            .frames
            .iter()
            .find(|f| f.id.get() == Some(&frame_id))
            .ok_or("debug frame is stale or foreign")?;
        let chunk = self.module.chunk(frame.chunk_idx);
        if chunk.graph_id != graph_id {
            return Err("debug pin has a foreign program or frame context".into());
        }
        let program = self.prepared.program();
        let Some(graph) = program.graphs.get(&graph_id) else {
            return Ok((None, DebugPinState::Unavailable));
        };
        let Some(node) = graph.nodes.get(node_id) else {
            return Ok((None, DebugPinState::Unavailable));
        };

        // 入口 `Input` 节点直接从帧参数槽位读取，但须先校验请求的输出引脚合法，拒绝不存在的引脚名。
        if !input && let NodeKind::Input { name, .. } = &node.kind {
            let valid_pin = pin == "out"
                || pin == "value"
                || pin == *name
                || node.output_types.contains_key(pin);
            if !valid_pin {
                return Ok((None, DebugPinState::Unavailable));
            }
            if let Some(slot) = {
                let parsed_id = name.parse::<blueprint_definition::PortId>().ok();
                chunk
                    .debug
                    .input_ports
                    .iter()
                    .position(|p| parsed_id == Some(p.id) || p.name == *name)
            } && let Some(v) = self.value_stack.get(frame.base + slot)
            {
                return Ok((Some(v.to_value_cloned()), DebugPinState::Cached));
            }
        }

        let Some(binding) = chunk.debug.find_pin(node_id, pin, input) else {
            return Ok((None, DebugPinState::NotEvaluated));
        };

        Ok(self.resolve_debug_binding(frame, chunk, frame_id, node_id, binding, pause))
    }

    /// 供 `collect_debug_frames`（Snapshot）与 `read_debug_pin`（Watch）共用的统一引脚有效性解析：
    /// - Effect 输出严格检查就绪位与暂停阶段；
    /// - 非 Effect 寄存器已开启写入追踪时检查 `reg_written`；
    /// - 动态中途附加调试且帧未开启写入追踪时，仅信任必然已初始化的参数槽与局部变量槽，
    ///   其余未追踪临时寄存器统一返回 `NotEvaluated`，绝不将未求值/复用残留误报为 `Cached`。
    fn resolve_debug_binding(
        &self,
        frame: &VmFrame,
        chunk: &CompiledChunk,
        frame_id: FrameId,
        node_id: &str,
        binding: &DebugPinBinding,
        pause: Option<&DebugPause>,
    ) -> (Option<Value>, DebugPinState) {
        if !binding.input && binding.effect_slot != u16::MAX {
            let blocked_by_pause = pause.is_some_and(|p| {
                p.cursor.frame == frame_id
                    && p.cursor.runtime_node == node_id
                    && matches!(
                        p.cursor.phase,
                        DebugPhase::BeforeNode | DebugPhase::BeforeEffect
                    )
            });
            if !frame.is_effect_ready(binding.effect_slot) || blocked_by_pause {
                return (None, DebugPinState::NotEvaluated);
            }
        } else if frame.reg_written_tracked {
            if !frame.reg_written.is_ready(binding.reg) {
                return (None, DebugPinState::NotEvaluated);
            }
        } else {
            let reg = binding.reg as usize;
            let in_params = reg < chunk.inputs.len();
            let local_start = chunk.local_base as usize;
            let local_end = local_start + chunk.local_defaults.len();
            let in_locals = reg >= local_start && reg < local_end;
            if !in_params && !in_locals {
                return (None, DebugPinState::NotEvaluated);
            }
        }

        let Some(vm_val) = self.value_stack.get(frame.base + binding.reg as usize) else {
            return (None, DebugPinState::NotEvaluated);
        };
        (Some(vm_val.to_value_cloned()), DebugPinState::Cached)
    }

    /// 供 `debug_failure_snapshot` 读取故障发生时各活跃帧对应源码节点的引脚快照（与普通快照调用点定位口径一致）。
    pub(crate) fn fault_frame_graphs(&self) -> Vec<(FrameId, GraphId, Option<String>)> {
        self.frames
            .iter()
            .rev()
            .map(|frame| {
                let chunk = self.module.chunk(frame.chunk_idx);
                let fid = frame.ensure_frame_id();
                let node = chunk
                    .node_at_pc(frame.pc.saturating_sub(1))
                    .or_else(|| chunk.node_at_pc(frame.pc))
                    .map(str::to_owned);
                (fid, chunk.graph_id, node)
            })
            .collect()
    }
}
