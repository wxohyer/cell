//! M2 字节码编译器扩展：覆盖有状态流控、Delay/Timeline、受控集合、宿主操作、事件、公开接口与外部函数库。

use super::chunk::*;
use super::compiler::{Bail, ChunkCompiler, ExecEntryKind, LibPatchTarget};
use super::opcode::*;
use crate::{FlowControl, HostOperationKind, Node, NodeKind, ValueType};
use blueprint_definition::{FunctionPurity, LibraryErrorMode, PortId};
use std::collections::{HashMap, HashSet, VecDeque};

impl<'a> ChunkCompiler<'a> {
    /// 编译有状态流控节点（`DoN`/`DoOnce`/`FlipFlop`/`Gate`/`MultiGate`）。
    pub(super) fn compile_stateful_flow_node(
        &mut self,
        node: &Node,
        flow: &FlowControl,
        kind: ExecEntryKind,
        worklist: &mut VecDeque<(String, ExecEntryKind)>,
        queued: &mut HashSet<(String, ExecEntryKind)>,
    ) -> Result<(), Bail> {
        let start_pc = self.cur_pc()?;
        let charge_idx = self.emit(Instr::charge_block(1));
        let mut cache = HashMap::new();
        let mut active = HashSet::new();
        let mut state_dep = false;

        let mut arg_regs = Vec::new();
        if kind.needs_data() {
            for (pin, ty) in flow.data_inputs() {
                let (r, rty) =
                    self.emit_pin_input(node, pin, ty, &mut cache, &mut active, &mut state_dep)?;
                let casted = self.emit_cast_if_needed(r, &rty, ty)?;
                arg_regs.push(casted);
            }
        }
        let weight = 1u16.saturating_add(cache.len().min(u16::MAX as usize) as u16);
        self.code[charge_idx].a = weight;
        let end_pc = self.cur_pc()?;
        if state_dep && end_pc > start_pc {
            self.demand_regions.push(DemandRegion { start_pc, end_pc });
        }

        let mut enqueue = |pin: &str| -> Option<(String, ExecEntryKind)> {
            let target_node = node.execution_outputs.get(pin)?;
            let target_kind = ExecEntryKind::from_pin(node.execution_input_pins.get(pin));
            let target = (target_node.clone(), target_kind);
            if queued.insert(target.clone()) {
                worklist.push_back(target.clone());
            }
            Some(target)
        };

        let output_targets: Vec<Option<(String, ExecEntryKind)>> = match flow {
            FlowControl::DoN | FlowControl::Gate => vec![enqueue("exit")],
            FlowControl::DoOnce => vec![enqueue("completed")],
            FlowControl::FlipFlop => vec![enqueue("a"), enqueue("b")],
            FlowControl::MultiGate { outputs } => outputs.iter().map(|r| enqueue(r)).collect(),
            _ => return Err(Bail::unsupported("compiler_m2")),
        };

        let out_reg = match flow {
            FlowControl::DoN => self
                .effect_out_regs
                .get(&(node.id.clone(), "counter".into()))
                .map(|(r, _)| *r),
            FlowControl::FlipFlop => self
                .effect_out_regs
                .get(&(node.id.clone(), "is_a".into()))
                .map(|(r, _)| *r),
            _ => None,
        };

        let flow_state_slot = self.required_flow_slot(&node.id)?;
        let effect_slot = self.required_effect_slot(&node.id)?;
        let desc_idx = u16::try_from(self.stateful_flows.len()).map_err(|_| Bail::overflow("m2_table_u16"))?;
        self.stateful_flows.push(StatefulFlowDesc {
            node_id: node.id.clone(),
            flow: flow.clone(),
            flow_state_slot,
            effect_slot,
            out_reg,
            arg_regs: arg_regs.into_boxed_slice(),
            output_pcs: vec![0; output_targets.len()].into_boxed_slice(),
            fallthrough_pc: 0,
        });
        self.pending_stateful_patches
            .push((desc_idx as usize, output_targets));
        let slot = self.effect_slots.get(&node.id).copied().unwrap_or(u16::MAX);
        self.record_debug_point(&node.id, crate::DebugPhase::BeforeEffect, slot)?;
        self.emit(Instr::new(
            Opcode::StatefulFlow,
            kind.as_u8(),
            desc_idx,
            0,
            0,
        ));
        self.record_debug_point(&node.id, crate::DebugPhase::AfterEffect, slot)?;
        Ok(())
    }

    /// 编译 `Delay` 节点。
    pub(super) fn compile_delay_node(
        &mut self,
        node: &Node,
        worklist: &mut VecDeque<(String, ExecEntryKind)>,
        queued: &mut HashSet<(String, ExecEntryKind)>,
    ) -> Result<(), Bail> {
        self.emit(Instr::new(Opcode::CheckSyncAsync, 0, 0, 0, 0));
        let (dur_r, dur_ty) = self.emit_effect_input(node, "duration", &ValueType::Float, 1)?;
        let dur_f = self.emit_cast_if_needed(dur_r, &dur_ty, &ValueType::Float)?;
        let completed_target = node.execution_outputs.get("completed").map(|target_node| {
            let target_kind = ExecEntryKind::from_pin(node.execution_input_pins.get("completed"));
            let target = (target_node.clone(), target_kind);
            if queued.insert(target.clone()) {
                worklist.push_back(target.clone());
            }
            target
        });
        let desc_idx = u16::try_from(self.delays.len()).map_err(|_| Bail::overflow("m2_table_u16"))?;
        self.delays.push(DelayDesc {
            node_id: node.id.clone(),
            effect_slot: self.required_effect_slot(&node.id)?,
            completed_pc: 0,
        });
        self.pending_delay_patches
            .push((desc_idx as usize, completed_target));
        let slot = self.effect_slots.get(&node.id).copied().unwrap_or(u16::MAX);
        self.record_debug_point(&node.id, crate::DebugPhase::BeforeEffect, slot)?;
        self.emit(Instr::ab(Opcode::Delay, dur_f, desc_idx));
        self.record_debug_point(&node.id, crate::DebugPhase::AfterEffect, slot)?;
        Ok(())
    }

    /// 编译 `Timeline` 节点的所有控制入口（Play/PlayFromStart/Stop/Reverse/ReverseFromEnd/SetNewTime）。
    pub(super) fn compile_timeline_node(
        &mut self,
        node: &Node,
        def: &std::sync::Arc<blueprint_definition::TimelineDefinition>,
        kind: ExecEntryKind,
        worklist: &mut VecDeque<(String, ExecEntryKind)>,
        queued: &mut HashSet<(String, ExecEntryKind)>,
    ) -> Result<(), Bail> {
        self.emit(Instr::new(Opcode::CheckSyncAsync, 0, 0, 0, 0));
        let new_time_reg = if kind == ExecEntryKind::SetNewTime {
            let (r, ty) = self.emit_effect_input(node, "new_time", &ValueType::Float, 1)?;
            self.emit_cast_if_needed(r, &ty, &ValueType::Float)?
        } else {
            self.emit(Instr::charge_block(1));
            0
        };

        let mut enqueue = |pin: &str| -> Option<(String, ExecEntryKind)> {
            let target_node = node.execution_outputs.get(pin)?;
            let target_kind = ExecEntryKind::from_pin(node.execution_input_pins.get(pin));
            let target = (target_node.clone(), target_kind);
            if queued.insert(target.clone()) {
                worklist.push_back(target.clone());
            }
            Some(target)
        };

        let update_target = enqueue("update");
        let finished_target = enqueue("finished");

        let mut track_regs = Vec::new();
        let mut event_pairs: Vec<(String, Option<(String, ExecEntryKind)>)> = Vec::new();
        for (track_idx, track) in def.tracks.iter().enumerate() {
            match &track.kind {
                blueprint_definition::TimelineTrackKind::Event { .. } => {
                    event_pairs.push((track.id.clone(), enqueue(&track.id)));
                }
                _ => {
                    if let Some(&(reg, _)) = self
                        .effect_out_regs
                        .get(&(node.id.clone(), track.id.clone()))
                    {
                        track_regs.push((track_idx, reg));
                    }
                }
            }
        }
        // 按事件引脚名排序，使运行期可 O(log E) 二分查找，消除 O(E²) 线性扫描。
        event_pairs.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        let (event_pins, event_targets): (Vec<_>, Vec<_>) = event_pairs.into_iter().unzip();

        let direction_reg = self
            .effect_out_regs
            .get(&(node.id.clone(), "direction".into()))
            .map(|(r, _)| *r);

        let desc_idx = u16::try_from(self.timelines.len()).map_err(|_| Bail::overflow("m2_table_u16"))?;
        self.timelines.push(TimelineDesc {
            node_id: node.id.clone(),
            def: def.clone(),
            flow_state_slot: self.required_flow_slot(&node.id)?,
            effect_slot: self.required_effect_slot(&node.id)?,
            direction_reg,
            track_regs: track_regs.into_boxed_slice(),
            event_pcs: event_pins
                .into_iter()
                .map(|p| (p, 0u32))
                .collect::<Vec<_>>()
                .into_boxed_slice(),
            update_pc: 0,
            finished_pc: 0,
            fallthrough_pc: 0,
        });
        self.pending_timeline_patches.push((
            desc_idx as usize,
            update_target,
            finished_target,
            event_targets,
        ));
        let slot = self.effect_slots.get(&node.id).copied().unwrap_or(u16::MAX);
        self.record_debug_point(&node.id, crate::DebugPhase::BeforeEffect, slot)?;
        self.emit(Instr::new(
            Opcode::TimelineOp,
            kind.as_u8(),
            desc_idx,
            new_time_reg,
            0,
        ));
        self.record_debug_point(&node.id, crate::DebugPhase::AfterEffect, slot)?;
        Ok(())
    }

    /// 编译执行流或纯数据位置的 `HostQuery`/`HostCommand`/`HostTask`。
    pub(super) fn compile_host_op(
        &mut self,
        node: &Node,
        operation: crate::HostOperation,
        kind: HostOperationKind,
        inputs: &std::collections::BTreeMap<String, ValueType>,
        outputs: &std::collections::BTreeMap<String, ValueType>,
        cache: &mut HashMap<(String, String), (u16, ValueType)>,
        active: &mut HashSet<String>,
        state_dep: &mut bool,
        next_target: Option<(String, ExecEntryKind)>,
        as_exec: bool,
    ) -> Result<(Vec<(String, u16, ValueType)>, u32), Bail> {
        let mut compiled_inputs = Vec::with_capacity(inputs.len());
        for (pin, ty) in inputs {
            let (r, rty) = self.emit_pin_input(node, pin, ty, cache, active, state_dep)?;
            let casted = self.emit_cast_if_needed(r, &rty, ty)?;
            compiled_inputs.push((pin.clone(), casted, ty.clone()));
        }

        let mut compiled_outputs = Vec::with_capacity(outputs.len());
        let mut out_pairs = Vec::with_capacity(outputs.len());
        for (pin, ty) in outputs {
            let dst = if let Some(&(eff_reg, _)) =
                self.effect_out_regs.get(&(node.id.clone(), pin.clone()))
            {
                eff_reg
            } else {
                self.alloc_temp()?
            };
            compiled_outputs.push((pin.clone(), dst, ty.clone()));
            out_pairs.push((pin.clone(), dst, ty.clone()));
        }

        let effect_slot = self.effect_slots.get(&node.id).copied().unwrap_or(u16::MAX);
        let desc_idx = u16::try_from(self.host_ops.len()).map_err(|_| Bail::overflow("m2_table_u16"))?;
        self.host_ops.push(HostOpDesc {
            node_id: node.id.clone(),
            operation,
            kind,
            inputs: compiled_inputs.into_boxed_slice(),
            outputs: compiled_outputs.into_boxed_slice(),
            effect_slot,
            next_pc: 0,
        });
        if as_exec {
            self.pending_host_op_patches
                .push((desc_idx as usize, next_target));
        }
        if !as_exec {
            // 纯求值阶段的 HostQuery 前插入单独步数检查，确保小切片下能在多次查询间让出并受 epoch 回滚保护。
            self.emit(Instr::charge_block(1));
        }
        self.record_pc_node(&node.id)?;
        // `flags = 1` 表示按执行节点方式跳转至 `next_pc`；`flags = 0` 表示纯求值顺序落到下条指令。
        let slot = self.effect_slots.get(&node.id).copied().unwrap_or(u16::MAX);
        if as_exec {
            self.record_debug_point(&node.id, crate::DebugPhase::BeforeEffect, slot)?;
        }
        let commit_pc = self.cur_pc()?;
        self.emit(Instr::new(
            Opcode::HostOp,
            u8::from(as_exec),
            desc_idx,
            0,
            0,
        ));
        if as_exec {
            self.record_debug_point(&node.id, crate::DebugPhase::AfterEffect, slot)?;
        }
        *state_dep = true;
        Ok((out_pairs, commit_pc))
    }

    /// 编译 `EmitEvent` / `WaitEvent`。
    pub(super) fn compile_event_node(
        &mut self,
        node: &Node,
        worklist: &mut VecDeque<(String, ExecEntryKind)>,
        queued: &mut HashSet<(String, ExecEntryKind)>,
        flat_owner: Option<&str>,
    ) -> Result<(), Bail> {
        if matches!(node.kind, NodeKind::WaitEvent { .. }) {
            self.emit(Instr::new(Opcode::CheckSyncAsync, 0, 0, 0, 0));
        }
        let start_pc = self.cur_pc()?;
        let charge_idx = self.emit(Instr::charge_block(1));
        let mut cache = HashMap::new();
        let mut active = HashSet::new();
        let mut state_dep = false;

        let target_reg = if node.inputs.contains_key("target") {
            let (r, _) = self.emit_pin_input(
                node,
                "target",
                &ValueType::Handle,
                &mut cache,
                &mut active,
                &mut state_dep,
            )?;
            Some(r)
        } else {
            None
        };

        let mut enqueue = |pin: &str| -> Option<(String, ExecEntryKind)> {
            let target_node = node.execution_outputs.get(pin)?;
            let target_kind = ExecEntryKind::from_pin(node.execution_input_pins.get(pin));
            let target = (target_node.clone(), target_kind);
            if queued.insert(target.clone()) {
                worklist.push_back(target.clone());
            }
            Some(target)
        };

        match &node.kind {
            NodeKind::EmitEvent { event, inputs } => {
                let mut compiled_inputs = Vec::with_capacity(inputs.len());
                for (pin, ty) in inputs {
                    let (r, rty) = self.emit_pin_input(
                        node,
                        pin,
                        ty,
                        &mut cache,
                        &mut active,
                        &mut state_dep,
                    )?;
                    let casted = self.emit_cast_if_needed(r, &rty, ty)?;
                    compiled_inputs.push((pin.clone(), casted, ty.clone()));
                }
                let weight = 1u16.saturating_add(cache.len().min(u16::MAX as usize) as u16);
                self.code[charge_idx].a = weight;
                let end_pc = self.cur_pc()?;
                if state_dep && end_pc > start_pc {
                    self.demand_regions.push(DemandRegion { start_pc, end_pc });
                }

                let desc_idx = u16::try_from(self.events.len()).map_err(|_| Bail::overflow("m2_table_u16"))?;
                self.events.push(EventDesc {
                    node_id: node.id.clone(),
                    event: *event,
                    target_reg,
                    inputs: compiled_inputs.into_boxed_slice(),
                    outputs: Box::new([]),
                    effect_slot: self.required_effect_slot(&node.id)?,
                    next_pc: 0,
                });
                let slot = self.effect_slots.get(&node.id).copied().unwrap_or(u16::MAX);
                self.record_debug_point(&node.id, crate::DebugPhase::BeforeEffect, slot)?;
                self.emit(Instr::ab(Opcode::EmitEvent, desc_idx, 0));
                self.record_debug_point(&node.id, crate::DebugPhase::AfterEffect, slot)?;
                let next = enqueue("then");
                self.emit_branch_or_end(next, flat_owner)?;
            }
            NodeKind::WaitEvent { event, outputs } => {
                let weight = 1u16.saturating_add(cache.len().min(u16::MAX as usize) as u16);
                self.code[charge_idx].a = weight;
                let end_pc = self.cur_pc()?;
                if state_dep && end_pc > start_pc {
                    self.demand_regions.push(DemandRegion { start_pc, end_pc });
                }
                let mut compiled_outputs = Vec::with_capacity(outputs.len());
                for (pin, ty) in outputs {
                    let dst = if let Some(&(eff_reg, _)) =
                        self.effect_out_regs.get(&(node.id.clone(), pin.clone()))
                    {
                        eff_reg
                    } else {
                        self.alloc_temp()?
                    };
                    compiled_outputs.push((pin.clone(), dst, ty.clone()));
                }
                let completed_target = enqueue("completed");
                let desc_idx = u16::try_from(self.events.len()).map_err(|_| Bail::overflow("m2_table_u16"))?;
                self.events.push(EventDesc {
                    node_id: node.id.clone(),
                    event: *event,
                    target_reg,
                    inputs: Box::new([]),
                    outputs: compiled_outputs.into_boxed_slice(),
                    effect_slot: self.required_effect_slot(&node.id)?,
                    next_pc: 0,
                });
                self.pending_event_patches
                    .push((desc_idx as usize, completed_target));
                let slot = self.effect_slots.get(&node.id).copied().unwrap_or(u16::MAX);
                self.record_debug_point(&node.id, crate::DebugPhase::BeforeEffect, slot)?;
                self.emit(Instr::ab(Opcode::WaitEvent, desc_idx, 0));
                self.record_debug_point(&node.id, crate::DebugPhase::AfterEffect, slot)?;
            }
            _ => return Err(Bail::unsupported("compiler_m2")),
        }
        Ok(())
    }

    /// 编译 `CallTask`。
    pub(super) fn compile_call_task_node(
        &mut self,
        node: &Node,
        export: blueprint_definition::ExportId,
        worklist: &mut VecDeque<(String, ExecEntryKind)>,
        queued: &mut HashSet<(String, ExecEntryKind)>,
        flat_owner: Option<&str>,
    ) -> Result<(), Bail> {
        self.emit(Instr::new(Opcode::CheckSyncAsync, 0, 0, 0, 0));
        let start_pc = self.cur_pc()?;
        let charge_idx = self.emit(Instr::charge_block(1));
        let mut cache = HashMap::new();
        let mut active = HashSet::new();
        let mut state_dep = false;

        let callee_key = crate::EntryKey::Task(export);
        let callee_chunk = *self.entry_index.get(&callee_key).ok_or(Bail::unsupported("compiler_m2"))?;
        let callee_entry = self
            .program
            .entries
            .get(&callee_key)
            .ok_or(Bail::unsupported("compiler_m2"))?;

        let mut arg_regs = Vec::with_capacity(callee_entry.inputs.len());
        let mut arg_types = Vec::with_capacity(callee_entry.inputs.len());
        for port in &callee_entry.inputs {
            let port_key = port.id.to_string();
            let pin = if node.inputs.contains_key(&port_key) {
                port_key.as_str()
            } else {
                port.name.as_str()
            };
            let (r, ty) =
                self.emit_pin_input(node, pin, &port.ty, &mut cache, &mut active, &mut state_dep)?;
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

        let weight = 1u16.saturating_add(cache.len().min(u16::MAX as usize) as u16);
        self.code[charge_idx].a = weight;
        let end_pc = self.cur_pc()?;
        if state_dep && end_pc > start_pc {
            self.demand_regions.push(DemandRegion { start_pc, end_pc });
        }

        let desc_idx = u16::try_from(self.fn_calls.len()).map_err(|_| Bail::overflow("m2_table_u16"))?;
        self.fn_calls.push(FnCallDesc {
            callee_chunk,
            pure_call: false,
            arg_regs: arg_regs.into_boxed_slice(),
            arg_types: arg_types.into_boxed_slice(),
            dst_regs: dst_regs.into_boxed_slice(),
        });
        let slot = self.effect_slots.get(&node.id).copied().unwrap_or(u16::MAX);
        self.record_debug_point(&node.id, crate::DebugPhase::BeforeEffect, slot)?;
        self.emit(Instr::ab(Opcode::CallTask, desc_idx, 0));
        if let Some(&slot) = self.effect_slots.get(&node.id) {
            self.emit(Instr::ab(Opcode::MarkEffectReady, slot, 0));
        }
        self.record_debug_point(&node.id, crate::DebugPhase::AfterEffect, slot)?;

        let next_pin = if node.execution_outputs.contains_key("completed") {
            "completed"
        } else {
            "then"
        };
        let next = node.execution_outputs.get(next_pin).map(|target_node| {
            let target_kind = ExecEntryKind::from_pin(node.execution_input_pins.get(next_pin));
            let target = (target_node.clone(), target_kind);
            if queued.insert(target.clone()) {
                worklist.push_back(target.clone());
            }
            target
        });
        if next.is_none() && flat_owner.is_none() && self.try_emit_implicit_return(&out_pairs)? {
            return Ok(());
        }
        self.emit_branch_or_end(next, flat_owner)?;
        Ok(())
    }

    /// 编译 `ConsoleLog` 与 `PrintString`。
    pub(super) fn compile_message_node(
        &mut self,
        node: &Node,
        worklist: &mut VecDeque<(String, ExecEntryKind)>,
        queued: &mut HashSet<(String, ExecEntryKind)>,
        flat_owner: Option<&str>,
    ) -> Result<(), Bail> {
        let start_pc = self.cur_pc()?;
        let charge_idx = self.emit(Instr::charge_block(1));
        let mut cache = HashMap::new();
        let mut active = HashSet::new();
        let mut state_dep = false;

        let kind = match &node.kind {
            NodeKind::ConsoleLog { prefix } => {
                let (in_reg, _) = self.emit_pin_input(
                    node,
                    "in",
                    &ValueType::Any,
                    &mut cache,
                    &mut active,
                    &mut state_dep,
                )?;
                MessageKindDesc::ConsoleLog {
                    prefix: prefix.clone(),
                    in_reg,
                }
            }
            NodeKind::PrintString => {
                let (in_reg, _) = self.emit_pin_input(
                    node,
                    "in",
                    &ValueType::Any,
                    &mut cache,
                    &mut active,
                    &mut state_dep,
                )?;
                let (print_to_screen_reg, _) = self.emit_pin_input(
                    node,
                    "print_to_screen",
                    &ValueType::Bool,
                    &mut cache,
                    &mut active,
                    &mut state_dep,
                )?;
                let (print_to_log_reg, _) = self.emit_pin_input(
                    node,
                    "print_to_log",
                    &ValueType::Bool,
                    &mut cache,
                    &mut active,
                    &mut state_dep,
                )?;
                let (text_color_reg, _) = self.emit_pin_input(
                    node,
                    "text_color",
                    &ValueType::Color,
                    &mut cache,
                    &mut active,
                    &mut state_dep,
                )?;
                let (duration_reg, _) = self.emit_pin_input(
                    node,
                    "duration",
                    &ValueType::Float,
                    &mut cache,
                    &mut active,
                    &mut state_dep,
                )?;
                let (key_reg, _) = self.emit_pin_input(
                    node,
                    "key",
                    &ValueType::Name,
                    &mut cache,
                    &mut active,
                    &mut state_dep,
                )?;
                MessageKindDesc::PrintString {
                    in_reg,
                    print_to_screen_reg,
                    print_to_log_reg,
                    text_color_reg,
                    duration_reg,
                    key_reg,
                }
            }
            _ => return Err(Bail::unsupported("compiler_m2")),
        };

        // 计入所有已连接数据引脚（含上游 Effect 输出读取），保持与逻辑节点一致的步数权重。
        let weight =
            1u16.saturating_add(cache.len().max(node.inputs.len()).min(u16::MAX as usize) as u16);
        self.code[charge_idx].a = weight;
        let end_pc = self.cur_pc()?;
        if state_dep && end_pc > start_pc {
            self.demand_regions.push(DemandRegion { start_pc, end_pc });
        }

        let eff_reg = self
            .effect_out_regs
            .get(&(node.id.clone(), "out".into()))
            .map(|(r, _)| *r);
        let desc_idx = u16::try_from(self.messages.len()).map_err(|_| Bail::overflow("m2_table_u16"))?;
        self.messages.push(MessageDesc {
            node_id: node.id.clone(),
            kind,
            eff_reg,
            effect_slot: self.required_effect_slot(&node.id)?,
        });
        self.record_pc_node(&node.id)?;
        let slot = self.effect_slots.get(&node.id).copied().unwrap_or(u16::MAX);
        self.record_debug_point(&node.id, crate::DebugPhase::BeforeEffect, slot)?;
        self.emit(Instr::ab(Opcode::EmitMessage, desc_idx, 0));
        self.record_debug_point(&node.id, crate::DebugPhase::AfterEffect, slot)?;

        let next_pin = if node.execution_outputs.contains_key("completed") {
            "completed"
        } else {
            "then"
        };
        let next = node.execution_outputs.get(next_pin).map(|target_node| {
            let target_kind = ExecEntryKind::from_pin(node.execution_input_pins.get(next_pin));
            let target = (target_node.clone(), target_kind);
            if queued.insert(target.clone()) {
                worklist.push_back(target.clone());
            }
            target
        });
        if next.is_none()
            && flat_owner.is_none()
            && let Some(r) = eff_reg
            && self.try_emit_implicit_return(&[("out".into(), r, ValueType::Any)])?
        {
            return Ok(());
        }
        self.emit_branch_or_end(next, flat_owner)?;
        Ok(())
    }

    /// 编译受控集合纯算子（`ArrayMake`/`ArrayGet`/`ArraySet`/`StructMake`/`StructGet`/`StructSet`/`EnumConst`/`EnumIs`）。
    pub(super) fn compile_collection_pure_node(
        &mut self,
        node: &Node,
        cache: &mut HashMap<(String, String), (u16, ValueType)>,
        active: &mut HashSet<String>,
        state_dep: &mut bool,
    ) -> Result<(u16, ValueType), Bail> {
        let (kind, out_ty) = match &node.kind {
            NodeKind::ArrayMake { ty, element, count } => {
                if *count > 256 {
                    let err = self.intern_trap("array make bound exceeded".into())?;
                    self.emit(Instr::ab(Opcode::Trap, err, 0));
                    let dummy = self.alloc_temp()?;
                    return Ok((dummy, ValueType::Typed(ty.clone())));
                }
                let mut item_regs = Vec::with_capacity(*count as usize);
                for i in 0..*count {
                    let (r, rty) = self.emit_pin_input(
                        node,
                        &format!("item{i}"),
                        element,
                        cache,
                        active,
                        state_dep,
                    )?;
                    let casted = self.emit_cast_if_needed(r, &rty, element)?;
                    item_regs.push(casted);
                }
                (
                    CollectionOpKind::ArrayMake {
                        ty: ty.clone(),
                        item_regs: item_regs.into_boxed_slice(),
                    },
                    ValueType::Typed(ty.clone()),
                )
            }
            NodeKind::ArrayGet { ty, element } => {
                let (ar, _) = self.emit_pin_input(
                    node,
                    "array",
                    &ValueType::Typed(ty.clone()),
                    cache,
                    active,
                    state_dep,
                )?;
                let (ir, ity) =
                    self.emit_pin_input(node, "index", &ValueType::Int, cache, active, state_dep)?;
                let idx_r = self.emit_cast_if_needed(ir, &ity, &ValueType::Int)?;
                (
                    CollectionOpKind::ArrayGet {
                        ty: ty.clone(),
                        array_reg: ar,
                        index_reg: idx_r,
                    },
                    element.clone(),
                )
            }
            NodeKind::ArraySet { ty, element } => {
                let (ar, _) = self.emit_pin_input(
                    node,
                    "array",
                    &ValueType::Typed(ty.clone()),
                    cache,
                    active,
                    state_dep,
                )?;
                let (ir, ity) =
                    self.emit_pin_input(node, "index", &ValueType::Int, cache, active, state_dep)?;
                let idx_r = self.emit_cast_if_needed(ir, &ity, &ValueType::Int)?;
                let (vr, vty) =
                    self.emit_pin_input(node, "value", element, cache, active, state_dep)?;
                let val_r = self.emit_cast_if_needed(vr, &vty, element)?;
                (
                    CollectionOpKind::ArraySet {
                        ty: ty.clone(),
                        array_reg: ar,
                        index_reg: idx_r,
                        value_reg: val_r,
                    },
                    ValueType::Typed(ty.clone()),
                )
            }
            NodeKind::StructMake { ty, fields } => {
                let mut field_regs = Vec::with_capacity(fields.len());
                for (field_id, field_ty) in fields {
                    let (r, rty) = self.emit_pin_input(
                        node,
                        &field_id.to_string(),
                        field_ty,
                        cache,
                        active,
                        state_dep,
                    )?;
                    let casted = self.emit_cast_if_needed(r, &rty, field_ty)?;
                    field_regs.push((*field_id, casted));
                }
                (
                    CollectionOpKind::StructMake {
                        ty: ty.clone(),
                        field_regs: field_regs.into_boxed_slice(),
                    },
                    ValueType::Typed(ty.clone()),
                )
            }
            NodeKind::StructGet {
                ty,
                field,
                field_type,
            } => {
                let (sr, _) = self.emit_pin_input(
                    node,
                    "struct",
                    &ValueType::Typed(ty.clone()),
                    cache,
                    active,
                    state_dep,
                )?;
                (
                    CollectionOpKind::StructGet {
                        ty: ty.clone(),
                        struct_reg: sr,
                        field: *field,
                    },
                    field_type.clone(),
                )
            }
            NodeKind::StructSet {
                ty,
                field,
                field_type,
            } => {
                let (sr, _) = self.emit_pin_input(
                    node,
                    "struct",
                    &ValueType::Typed(ty.clone()),
                    cache,
                    active,
                    state_dep,
                )?;
                let (vr, vty) =
                    self.emit_pin_input(node, "value", field_type, cache, active, state_dep)?;
                let val_r = self.emit_cast_if_needed(vr, &vty, field_type)?;
                (
                    CollectionOpKind::StructSet {
                        ty: ty.clone(),
                        struct_reg: sr,
                        field: *field,
                        value_reg: val_r,
                    },
                    ValueType::Typed(ty.clone()),
                )
            }
            NodeKind::EnumConst { ty, variant } => (
                CollectionOpKind::EnumConst {
                    ty: ty.clone(),
                    variant: *variant,
                },
                ValueType::Typed(ty.clone()),
            ),
            NodeKind::EnumIs { ty, variant } => {
                let (ir, _) = self.emit_pin_input(
                    node,
                    "in",
                    &ValueType::Typed(ty.clone()),
                    cache,
                    active,
                    state_dep,
                )?;
                (
                    CollectionOpKind::EnumIs {
                        ty: ty.clone(),
                        variant: *variant,
                        in_reg: ir,
                    },
                    ValueType::Bool,
                )
            }
            _ => return Err(Bail::unsupported("compiler_m2")),
        };

        let desc_idx = u16::try_from(self.collections.len()).map_err(|_| Bail::overflow("m2_table_u16"))?;
        self.collections.push(CollectionDesc {
            node_id: node.id.clone(),
            kind,
        });
        let dst = self.alloc_temp()?;
        self.emit(Instr::ab(Opcode::CollectionOp, dst, desc_idx));
        Ok((dst, out_ty))
    }

    /// 编译 `ForEach` 节点。
    pub(super) fn compile_foreach_node(
        &mut self,
        node: &Node,
        ty: &crate::TypeKey,
        body: crate::EntryKey,
        worklist: &mut VecDeque<(String, ExecEntryKind)>,
        queued: &mut HashSet<(String, ExecEntryKind)>,
    ) -> Result<(), Bail> {
        if matches!(body, crate::EntryKey::Task(_)) {
            self.emit(Instr::new(Opcode::CheckSyncAsync, 0, 0, 0, 0));
        }
        let body_chunk = *self.entry_index.get(&body).ok_or(Bail::unsupported("compiler_m2"))?;
        let (arr_reg, _) =
            self.emit_effect_input(node, "array", &ValueType::Typed(ty.clone()), 1)?;
        let completed_target = node.execution_outputs.get("completed").map(|target_node| {
            let target_kind = ExecEntryKind::from_pin(node.execution_input_pins.get("completed"));
            let target = (target_node.clone(), target_kind);
            if queued.insert(target.clone()) {
                worklist.push_back(target.clone());
            }
            target
        });
        let count_reg = self
            .effect_out_regs
            .get(&(node.id.clone(), "count".into()))
            .map(|(r, _)| *r);
        let desc_idx = u16::try_from(self.for_eaches.len()).map_err(|_| Bail::overflow("m2_table_u16"))?;
        self.for_eaches.push(ForEachDesc {
            node_id: node.id.clone(),
            ty: ty.clone(),
            body_entry: body,
            body_chunk,
            body_is_task: matches!(body, crate::EntryKey::Task(_)),
            array_reg: arr_reg,
            count_reg,
            effect_slot: self.required_effect_slot(&node.id)?,
            completed_pc: 0,
        });
        self.pending_foreach_patches
            .push((desc_idx as usize, completed_target));
        let slot = self.effect_slots.get(&node.id).copied().unwrap_or(u16::MAX);
        self.record_debug_point(&node.id, crate::DebugPhase::BeforeEffect, slot)?;
        self.emit(Instr::ab(Opcode::ForEachEnter, desc_idx, 0));
        self.record_debug_point(&node.id, crate::DebugPhase::AfterEffect, slot)?;
        Ok(())
    }

    /// 编译 `SubscribePublicSignal` 与 `PublicCall`。
    pub(super) fn compile_public_exec_node(
        &mut self,
        node: &Node,
        worklist: &mut VecDeque<(String, ExecEntryKind)>,
        queued: &mut HashSet<(String, ExecEntryKind)>,
        flat_owner: Option<&str>,
    ) -> Result<(), Bail> {
        let is_public_call = matches!(node.kind, NodeKind::PublicCall { .. });
        self.emit(Instr::new(
            Opcode::CheckSyncAsync,
            u8::from(is_public_call),
            0,
            0,
            0,
        ));
        let start_pc = self.cur_pc()?;
        let charge_idx = self.emit(Instr::charge_block(1));
        let mut cache = HashMap::new();
        let mut active = HashSet::new();
        let mut state_dep = false;

        let mut enqueue = |pin: &str| -> Option<(String, ExecEntryKind)> {
            let target_node = node.execution_outputs.get(pin)?;
            let target_kind = ExecEntryKind::from_pin(node.execution_input_pins.get(pin));
            let target = (target_node.clone(), target_kind);
            if queued.insert(target.clone()) {
                worklist.push_back(target.clone());
            }
            Some(target)
        };

        match &node.kind {
            NodeKind::SubscribePublicSignal { import, event } => {
                let (target_reg, _) = self.emit_pin_input(
                    node,
                    "target",
                    &ValueType::Handle,
                    &mut cache,
                    &mut active,
                    &mut state_dep,
                )?;
                let weight = 1u16.saturating_add(cache.len().min(u16::MAX as usize) as u16);
                self.code[charge_idx].a = weight;
                let end_pc = self.cur_pc()?;
                if state_dep && end_pc > start_pc {
                    self.demand_regions.push(DemandRegion { start_pc, end_pc });
                }
                let desc_idx = u16::try_from(self.public_subs.len()).map_err(|_| Bail::overflow("m2_table_u16"))?;
                self.public_subs.push(PublicSubDesc {
                    node_id: node.id.clone(),
                    import: *import,
                    event: *event,
                    target_reg,
                    effect_slot: self.required_effect_slot(&node.id)?,
                });
                let slot = self.effect_slots.get(&node.id).copied().unwrap_or(u16::MAX);
                self.record_debug_point(&node.id, crate::DebugPhase::BeforeEffect, slot)?;
                self.emit(Instr::ab(Opcode::PublicSubscribe, desc_idx, 0));
                self.record_debug_point(&node.id, crate::DebugPhase::AfterEffect, slot)?;
                let next = enqueue("then");
                self.emit_branch_or_end(next, flat_owner)?;
            }
            NodeKind::PublicCall {
                import,
                inputs,
                outputs,
            } => {
                let (target_reg, _) = self.emit_pin_input(
                    node,
                    "target",
                    &ValueType::Handle,
                    &mut cache,
                    &mut active,
                    &mut state_dep,
                )?;
                let mut args = Vec::new();
                for (pin, ty) in inputs {
                    if pin == "target" {
                        continue;
                    }
                    let (r, rty) = self.emit_pin_input(
                        node,
                        pin,
                        ty,
                        &mut cache,
                        &mut active,
                        &mut state_dep,
                    )?;
                    let casted = self.emit_cast_if_needed(r, &rty, ty)?;
                    args.push((pin.clone(), pin.parse::<PortId>().ok(), casted, ty.clone()));
                }
                let weight = 1u16.saturating_add(cache.len().min(u16::MAX as usize) as u16);
                self.code[charge_idx].a = weight;
                let end_pc = self.cur_pc()?;
                if state_dep && end_pc > start_pc {
                    self.demand_regions.push(DemandRegion { start_pc, end_pc });
                }
                let mut compiled_outputs = Vec::with_capacity(outputs.len());
                for (pin, ty) in outputs {
                    let dst = if let Some(&(eff_reg, _)) =
                        self.effect_out_regs.get(&(node.id.clone(), pin.clone()))
                    {
                        eff_reg
                    } else {
                        self.alloc_temp()?
                    };
                    compiled_outputs.push((pin.clone(), dst, ty.clone()));
                }
                let completed_target = enqueue("completed");
                let desc_idx =
                    u16::try_from(self.public_calls.len()).map_err(|_| Bail::overflow("m2_table_u16"))?;
                self.public_calls.push(PublicCallDesc {
                    node_id: node.id.clone(),
                    import: *import,
                    target_reg,
                    args: args.into_boxed_slice(),
                    outputs: compiled_outputs.into_boxed_slice(),
                    effect_slot: self.required_effect_slot(&node.id)?,
                    completed_pc: 0,
                });
                self.pending_public_call_patches
                    .push((desc_idx as usize, completed_target));
                let slot = self.effect_slots.get(&node.id).copied().unwrap_or(u16::MAX);
                self.record_debug_point(&node.id, crate::DebugPhase::BeforeEffect, slot)?;
                self.emit(Instr::ab(Opcode::PublicCall, desc_idx, 0));
                self.record_debug_point(&node.id, crate::DebugPhase::AfterEffect, slot)?;
            }
            _ => return Err(Bail::unsupported("compiler_m2")),
        }
        Ok(())
    }

    /// 编译 `LibraryFunction` / `LibraryTask`（同时支持执行流与纯数据调用）。
    #[allow(clippy::too_many_arguments)]
    pub(super) fn compile_library_call(
        &mut self,
        node: &Node,
        call: &std::sync::Arc<crate::CompiledLibraryCall>,
        cache: &mut HashMap<(String, String), (u16, ValueType)>,
        active: &mut HashSet<String>,
        state_dep: &mut bool,
        then_target: Option<(String, ExecEntryKind)>,
        failed_target: Option<(String, ExecEntryKind)>,
        as_exec: bool,
    ) -> Result<(Vec<(String, u16, ValueType)>, u32), Bail> {
        let public_target_reg = if call.public_context_import().is_some() {
            let (r, _) = self.emit_pin_input(
                node,
                blueprint_definition::LIBRARY_PUBLIC_TARGET_PIN,
                &ValueType::Handle,
                cache,
                active,
                state_dep,
            )?;
            Some(r)
        } else {
            None
        };

        let mut input_pins: Vec<(&String, &ValueType)> = node
            .input_types
            .iter()
            .filter(|(k, _)| {
                !(public_target_reg.is_some()
                    && k.as_str() == blueprint_definition::LIBRARY_PUBLIC_TARGET_PIN)
            })
            .collect();
        input_pins.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));

        let mut args = Vec::with_capacity(input_pins.len());
        for (pin, ty) in input_pins {
            let (r, rty) = self.emit_pin_input(node, pin, ty, cache, active, state_dep)?;
            let casted = self.emit_cast_if_needed(r, &rty, ty)?;
            args.push((pin.clone(), pin.parse::<PortId>().ok(), casted, ty.clone()));
        }

        let mut outputs = Vec::new();
        let mut out_pairs = Vec::new();
        for (pin, ty) in call.output_types() {
            let dst = if let Some(&(eff_reg, _)) =
                self.effect_out_regs.get(&(node.id.clone(), pin.clone()))
            {
                eff_reg
            } else {
                self.alloc_temp()?
            };
            outputs.push((pin.clone(), dst, ty.clone()));
            out_pairs.push((pin, dst, ty));
        }

        let mut error_outputs = Vec::new();
        if call.error_mode() == LibraryErrorMode::CaptureBusiness {
            for (pin, _) in call.error_output_types() {
                if let Some(&(eff_reg, _)) =
                    self.effect_out_regs.get(&(node.id.clone(), pin.clone()))
                {
                    error_outputs.push((pin, eff_reg));
                }
            }
        }

        let effect_slot = self.effect_slots.get(&node.id).copied().unwrap_or(u16::MAX);
        let desc_idx = u16::try_from(self.lib_calls.len()).map_err(|_| Bail::overflow("m2_table_u16"))?;
        self.lib_calls.push(LibraryCallDesc {
            node_id: node.id.clone(),
            call: call.clone(),
            public_target_reg,
            args: args.into_boxed_slice(),
            outputs: outputs.into_boxed_slice(),
            error_outputs: error_outputs.into_boxed_slice(),
            effect_slot,
            then_pc: 0,
            failed_pc: 0,
        });
        if as_exec {
            let then_patch = match then_target {
                Some(t) => LibPatchTarget::Label(t),
                None => LibPatchTarget::Unconnected,
            };
            let failed_patch = match failed_target {
                Some(t) => LibPatchTarget::Label(t),
                None => LibPatchTarget::Unconnected,
            };
            self.pending_lib_call_patches
                .push((desc_idx as usize, then_patch, failed_patch));
        }
        if !as_exec {
            // 纯求值阶段的 LibraryFunction 前插入单独步数检查，确保小切片下能在两次库查询间让出并触发 epoch 重算。
            self.emit(Instr::charge_block(1));
        }
        self.record_pc_node(&node.id)?;
        let slot = self.effect_slots.get(&node.id).copied().unwrap_or(u16::MAX);
        if as_exec {
            self.record_debug_point(&node.id, crate::DebugPhase::BeforeEffect, slot)?;
        }
        let commit_pc = self.cur_pc()?;
        self.emit(Instr::new(
            Opcode::LibraryCall,
            u8::from(as_exec),
            desc_idx,
            0,
            0,
        ));
        if as_exec {
            self.record_debug_point(&node.id, crate::DebugPhase::AfterEffect, slot)?;
        }
        *state_dep = true;
        Ok((out_pairs, commit_pc))
    }

    /// 辅助：仅当整张图没有显式 `Return` 节点且无循环/序列续体时，才为末端执行节点发出隐式返回指令；
    /// 否则必须走 `EndBranch` 弹出续体栈，避免循环体内的 `SetLocal`/`SetVariable` 提前结束函数。
    /// 采用两阶段事务性匹配：先确认所有声明输出均匹配后再发射转换与返回指令，失败时零指令残留。
    pub(super) fn try_emit_implicit_return(
        &mut self,
        node_outputs: &[(String, u16, ValueType)],
    ) -> Result<bool, Bail> {
        if self.entry.outputs.is_empty() || self.has_explicit_return_or_cont {
            return Ok(false);
        }
        let mut matched: Vec<(u16, ValueType, ValueType)> =
            Vec::with_capacity(self.entry.outputs.len());
        for port in &self.entry.outputs {
            let port_key = port.id.to_string();
            // 严格优先精确 PortId 匹配，其次按端口名匹配，避免名称靠前遮蔽精确 ID。
            let found = node_outputs
                .iter()
                .find(|(pin, _, _)| *pin == port_key)
                .or_else(|| node_outputs.iter().find(|(pin, _, _)| *pin == port.name))
                .or_else(|| {
                    (self.entry.outputs.len() == 1)
                        .then(|| node_outputs.first())
                        .flatten()
                });
            if let Some((_, reg, ty)) = found {
                matched.push((*reg, ty.clone(), port.ty.clone()));
            } else {
                return Ok(false);
            }
        }
        let mut implicit_regs = Vec::with_capacity(matched.len());
        for (reg, src_ty, dst_ty) in matched {
            let casted = self.emit_cast_if_needed(reg, &src_ty, &dst_ty)?;
            implicit_regs.push(casted);
        }
        let ret_count = u16::try_from(implicit_regs.len()).map_err(|_| Bail::overflow("m2_table_u16"))?;
        let ret_base = self.alloc_temp_block(ret_count)?;
        for (i, reg) in implicit_regs.into_iter().enumerate() {
            self.emit(Instr::ab(Opcode::Move, ret_base + i as u16, reg));
        }
        self.emit(Instr::ab(Opcode::Return, ret_base, ret_count));
        Ok(true)
    }

    /// 检查纯函数上下文是否禁止当前节点（含 M2 的 `ForEach` 与 `CaptureBusiness` 外部库调用）。
    pub(super) fn node_forbidden_in_pure(&self, node: &Node) -> bool {
        node.kind.has_external_effect()
            || node.kind.can_suspend()
            || matches!(&node.kind, NodeKind::LibraryFunction { call }
                if call.error_mode() == LibraryErrorMode::CaptureBusiness)
            || matches!(
                node.kind,
                NodeKind::CallFunction {
                    purity: FunctionPurity::Impure,
                    ..
                }
            )
            || matches!(
                node.kind,
                NodeKind::ForEach {
                    body: crate::EntryKey::Task(_),
                    ..
                }
            )
            || matches!(
                node.kind,
                NodeKind::ForEach {
                    body: crate::EntryKey::Function(id),
                    ..
                } if self.program.function_purity(id) != FunctionPurity::Pure
            )
    }
}
