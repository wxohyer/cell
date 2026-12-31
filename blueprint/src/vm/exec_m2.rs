//! M2 高速字节码 VM 扩展执行器：
//! 覆盖有状态流控、Delay/DelayedPath、Timeline、受控集合、ForEach、宿主操作、事件、
//! 公开接口、外部函数库（含同步直调 Wasm 与 CaptureBusiness）及统一挂起恢复（`resume`）。

use super::chunk::*;
use super::compiler::ExecEntryKind;
use super::exec_fast::{
    FastVm, PendingSuspend, VmCont, VmDelayRoute, VmDelayedPath, VmFrame, VmTimelineStep,
    cast_value_in,
};
use super::value::VmVal;
use crate::invocation::helpers::{
    canonical_borrowed_inputs, canonical_owned_arguments, clone_payload_bytes,
    library_named_values, reserve_canonical_cost, validate_parameters, validate_public_value,
};
use crate::program::*;
use crate::run_support::{
    MAX_RECORDS, check_bytes_lengths, check_value_size, checked_duration, private_rows_bytes,
    value_bytes,
};
use crate::{
    CompiledLibraryCall, FlowControl, FlowNodeState, LibraryCallError, LibraryCallErrorKind,
    TypedArrayValue, TypedEnumValue, TypedStructValue, Value, ValueType,
};
use blueprint_definition::{
    LibraryErrorMode, PortId, TimelineTrackKind, sample_float_keys,
};
use std::cmp::Reverse;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::Duration;

/// 60 Hz 精确三拍步长（3 拍合计严格 50 ms），与旧执行器完全一致。
const TIMELINE_STEPS: [Duration; 3] = [
    Duration::from_nanos(16_666_667),
    Duration::from_nanos(16_666_666),
    Duration::from_nanos(16_666_667),
];
const TIMELINE_EPS: f64 = 1e-9;

/// M2 复杂指令执行后的控制流指令。
pub(super) enum M2Flow {
    /// 顺序进入下一条指令。
    Continue,
    /// 跳转到指定绝对 PC。
    Jump(usize),
    /// 结束当前分支并弹出续体/延迟路径。
    EndBranch,
    /// 挂起或让出切片，立即退出 `run_loop`。
    SuspendOrYield,
    /// 压入了新调用帧（`CallTask` / `ForEach` 体），需刷新 `frame_idx`/`chunk_idx`/`base`/`pc`。
    FramePushed,
}

impl FastVm {
    /// 校验同步生命周期 / 同步公开调用模式是否禁止当前异步操作。
    pub(super) fn check_sync_async_allowed(&self, is_public_call: bool) -> Result<(), String> {
        if self.synchronous {
            return Err("synchronous lifecycle forbids yielding, waiting or task calls".into());
        }
        if self.public_synchronous && !is_public_call {
            return Err(
                "public synchronous invocation forbids yielding, waiting or task calls".into(),
            );
        }
        Ok(())
    }

    /// 校验纯上下文与同步执行对外部库/宿主节点的约束。
    fn check_not_pure(&self, frame_idx: usize) -> Result<(), String> {
        if self.frames[frame_idx].is_pure_context {
            return Err(
                "pure function cannot produce external effects, suspend or call impure code".into(),
            );
        }
        Ok(())
    }

    /// 生成单调递增的 `EffectCallId`（延迟分配 `FrameId`，避免纯函数产生 UUID 开销）。
    pub(super) fn next_effect_call_id(
        &mut self,
        frame_idx: usize,
        node_id: &str,
    ) -> Result<EffectCallId, String> {
        let frame = &mut self.frames[frame_idx];
        frame.ordinal = frame
            .ordinal
            .checked_add(1)
            .ok_or("execution ordinal overflow")?;
        let fid = frame.ensure_frame_id();
        let call = EffectCallId {
            invocation: self.scope.invocation,
            frame: fid,
            node: node_id.to_owned(),
            ordinal: frame.ordinal,
        };
        if self.debug_tracking {
            self.last_effect_call = Some(call.clone());
        }
        Ok(call)
    }

    /// 规范化拥有所有权的复合值列表（`Array`/`Struct`/`Enum`）。
    pub(super) fn canonical_owned_values(
        &self,
        expected: &[ValueType],
        values: Vec<Value>,
    ) -> Result<Vec<Value>, String> {
        let table = &self.prepared.program().types;
        let mut limits = crate::CanonicalLimits {
            value: crate::ValueVisitLimits {
                bytes: self.limits.value_bytes,
                ..Default::default()
            },
            ..Default::default()
        };
        let cost = crate::estimate_canonical_cost(
            table,
            expected.iter().zip(values.iter()),
            limits,
            false,
        )?;
        reserve_canonical_cost(&self.budget, cost, values.iter().map(value_bytes).sum(), 0)?;
        limits.copy_bytes = cost.copy_bytes;
        limits.temporary_bytes = cost.temporary_bytes;
        let candidate = crate::prepare_canonical_owned(table, expected, values, limits)
            .map_err(|e| e.message)?;
        candidate.materialize().map_err(|e| e.message)
    }

    pub(super) fn record_library_error(
        &mut self,
        call: &CompiledLibraryCall,
        error: LibraryCallError,
    ) -> String {
        if self.last_source.is_none() {
            self.populate_fault_source();
        }
        let error = error.attributed(call, self.last_source.clone());
        let message = error.to_string();
        self.library_error = Some(error);
        message
    }

    fn capture_budget_result<T>(
        &mut self,
        call: &CompiledLibraryCall,
        result: Result<T, String>,
    ) -> Result<T, String> {
        result.map_err(|message| {
            self.record_library_error(
                call,
                LibraryCallError::new(
                    LibraryCallErrorKind::Budget,
                    "cell.library.capture_budget",
                    message,
                ),
            )
        })
    }

    /// 执行受控复合常量规范化加载（`LoadTypedConst`）。
    pub(super) fn exec_load_typed_const(
        &mut self,
        chunk: &CompiledChunk,
        base: usize,
        dst: u16,
        const_idx: u16,
        ty_idx: u16,
    ) -> Result<(), String> {
        let raw = chunk.consts[const_idx as usize].to_value_cloned();
        let ty = &chunk.types[ty_idx as usize];
        let mut canon = self.canonical_owned_values(std::slice::from_ref(ty), vec![raw])?;
        let val = canon.pop().ok_or("canonical const missing")?;
        validate_vm_public_value(&val, self.limits.value_bytes)?;
        self.value_stack[base + dst as usize] = VmVal::from_value(val);
        Ok(())
    }

    /// 执行有状态流控节点（`DoN`/`DoOnce`/`FlipFlop`/`Gate`/`MultiGate`）。
    pub(super) fn exec_stateful_flow(
        &mut self,
        host: &mut dyn Host,
        frame_idx: usize,
        chunk_idx: u16,
        base: usize,
        desc_idx: u16,
        entry_flags: u8,
    ) -> Result<M2Flow, String> {
        self.check_not_pure(frame_idx)?;
        let module = self.module.clone();
        let chunk = module.chunk(chunk_idx);
        let desc = &chunk.stateful_flows[desc_idx as usize];
        let entry_kind = ExecEntryKind::from_u8(entry_flags);
        let graph_id = chunk.graph_id;

        self.frames[frame_idx].ordinal = self.frames[frame_idx]
            .ordinal
            .checked_add(1)
            .ok_or("execution ordinal overflow")?;
        let ordinal = self.frames[frame_idx].ordinal;

        // 优先从宿主读取持久化实例流控状态；独立宿主回退到帧内私有状态槽（先预检预算再扩容）。
        let mut host_state = host.flow_state(&self.scope, graph_id, &desc.node_id)?;
        let state: &mut FlowNodeState = if let Some(s) = host_state.as_deref_mut() {
            s
        } else {
            ensure_frame_flow_state_slot(
                &mut self.frames,
                frame_idx,
                desc.flow_state_slot as usize,
                &self.budget,
            )?
        };

        let mut target_pc = desc.fallthrough_pc;
        let mut out_val: Option<VmVal> = None;

        match &desc.flow {
            FlowControl::DoN => {
                let pass = if entry_kind == ExecEntryKind::Reset {
                    state.count = 0;
                    false
                } else {
                    let limit = self.value_stack[base + desc.arg_regs[0] as usize]
                        .as_i64()
                        .ok_or("missing integer flow input n")?;
                    if state.count < limit {
                        state.count += 1;
                        true
                    } else {
                        false
                    }
                };
                out_val = Some(VmVal::Int(state.count));
                if pass {
                    target_pc = desc.output_pcs[0];
                }
            }
            FlowControl::DoOnce => {
                if entry_kind == ExecEntryKind::Reset {
                    state.flag = Some(false);
                } else {
                    let start_closed = matches!(
                        self.value_stack[base + desc.arg_regs[0] as usize],
                        VmVal::Bool(true)
                    );
                    let closed = state.flag.replace(true).unwrap_or(start_closed);
                    if !closed {
                        target_pc = desc.output_pcs[0];
                    }
                }
            }
            FlowControl::FlipFlop => {
                let a = !state.flag.unwrap_or(false);
                state.flag = Some(a);
                out_val = Some(VmVal::Bool(a));
                target_pc = if a {
                    desc.output_pcs[0]
                } else {
                    desc.output_pcs[1]
                };
            }
            FlowControl::Gate => {
                let start_closed = if entry_kind.needs_data() {
                    matches!(
                        self.value_stack[base + desc.arg_regs[0] as usize],
                        VmVal::Bool(true)
                    )
                } else {
                    true
                };
                let closed = state.flag.get_or_insert(start_closed);
                match entry_kind {
                    ExecEntryKind::Open => *closed = false,
                    ExecEntryKind::Close => *closed = true,
                    ExecEntryKind::Toggle => *closed = !*closed,
                    _ => {}
                }
                if entry_kind == ExecEntryKind::Main && !*closed {
                    target_pc = desc.output_pcs[0];
                }
            }
            FlowControl::MultiGate { outputs } => {
                if entry_kind == ExecEntryKind::Reset {
                    *state = FlowNodeState::default();
                } else if !outputs.is_empty() {
                    let is_random = matches!(
                        self.value_stack[base + desc.arg_regs[0] as usize],
                        VmVal::Bool(true)
                    );
                    let looping = matches!(
                        self.value_stack[base + desc.arg_regs[1] as usize],
                        VmVal::Bool(true)
                    );
                    let start_index = self.value_stack[base + desc.arg_regs[2] as usize]
                        .as_i64()
                        .ok_or("missing integer flow input start_index")?;
                    let mut seed = DefaultHasher::new();
                    (self.scope.invocation, ordinal, &desc.node_id).hash(&mut seed);
                    if let Some(chosen) = select_multi_gate(
                        state,
                        outputs.len(),
                        start_index,
                        is_random,
                        looping,
                        seed.finish(),
                    ) {
                        target_pc = desc.output_pcs[chosen];
                    }
                }
            }
            _ => return Err("unexpected non-stateful flow in StatefulFlow".into()),
        }
        drop(host_state);

        if let (Some(reg), Some(val)) = (desc.out_reg, out_val) {
            self.value_stack[base + reg as usize] = val;
        }
        self.frames[frame_idx].mark_effect_ready(desc.effect_slot);
        Ok(M2Flow::Jump(target_pc as usize))
    }

    /// 执行 `Delay` 节点（支持零时长直通、多支路延迟队列与直接挂起）。
    pub(super) fn exec_delay(
        &mut self,
        host: &mut dyn Host,
        frame_idx: usize,
        chunk_idx: u16,
        base: usize,
        dur_reg: u16,
        desc_idx: u16,
    ) -> Result<M2Flow, String> {
        self.check_not_pure(frame_idx)?;
        self.check_sync_async_allowed(false)?;
        if self.frames[frame_idx].is_function {
            return Err("function cannot suspend on Delay".into());
        }
        let raw = self.value_stack[base + dur_reg as usize]
            .as_f64()
            .ok_or("Delay expects numeric duration")?;
        let duration = checked_duration(raw)?;
        let module = self.module.clone();
        let desc = &module.chunk(chunk_idx).delays[desc_idx as usize];

        if duration.is_zero() {
            self.frames[frame_idx].mark_effect_ready(desc.effect_slot);
            return Ok(M2Flow::Jump(desc.completed_pc as usize));
        }

        let cont_base = self.frames[frame_idx].cont_base;
        let has_other_paths =
            self.cont_stack.len() > cont_base || !self.frames[frame_idx].delayed_paths.is_empty();

        // 先校验 ordinal 溢出、deadline 溢出与预算预留，全部成功后再提交 effect ready、ordinal 与延迟路径。
        let next_ordinal = self.frames[frame_idx]
            .ordinal
            .checked_add(1)
            .ok_or("execution ordinal overflow")?;

        if has_other_paths {
            let now = host
                .active_time()
                .unwrap_or(self.frames[frame_idx].delay_clock);
            let deadline = now
                .checked_add(duration)
                .ok_or("flow delay time overflow")?;
            self.budget.retain(desc.node_id.len() + 64)?;
            self.frames[frame_idx].ordinal = next_ordinal;
            self.frames[frame_idx].mark_effect_ready(desc.effect_slot);
            self.frames[frame_idx]
                .delayed_paths
                .push(Reverse(VmDelayedPath {
                    deadline,
                    ordinal: next_ordinal,
                    node_id: desc.node_id.clone(),
                    route: VmDelayRoute::Completed(desc.completed_pc),
                }));
            return Ok(M2Flow::EndBranch);
        }

        self.frames[frame_idx].ordinal = next_ordinal;
        self.frames[frame_idx].mark_effect_ready(desc.effect_slot);
        self.frames[frame_idx].pc = desc.completed_pc;
        self.pending_suspend = Some(PendingSuspend::Delay {
            node_id: desc.node_id.clone(),
            next_pc: desc.completed_pc,
            is_timeline: false,
        });
        self.state = InvocationState::Suspended(Suspension::Delay(duration));
        Ok(M2Flow::SuspendOrYield)
    }

    /// 执行 `Timeline` 控制入口指令。
    pub(super) fn exec_timeline_op(
        &mut self,
        host: &mut dyn Host,
        frame_idx: usize,
        chunk_idx: u16,
        base: usize,
        desc_idx: u16,
        entry_flags: u8,
        new_time_reg: u16,
    ) -> Result<M2Flow, String> {
        self.check_not_pure(frame_idx)?;
        self.check_sync_async_allowed(false)?;
        if self.frames[frame_idx].is_function {
            return Err("function cannot suspend on Timeline".into());
        }
        let module = self.module.clone();
        let chunk = module.chunk(chunk_idx);
        let desc = &chunk.timelines[desc_idx as usize];
        let entry_kind = ExecEntryKind::from_u8(entry_flags);
        let length = desc.def.effective_length();
        if !length.is_finite() || length < 0.0 {
            return Err("timeline length must be finite and non-negative".into());
        }
        let graph_id = chunk.graph_id;

        let new_time_raw = if entry_kind == ExecEntryKind::SetNewTime {
            let v = self.value_stack[base + new_time_reg as usize]
                .as_f64()
                .ok_or("Timeline New Time requires a finite number")?;
            if !v.is_finite() {
                return Err("Timeline New Time requires a finite number".into());
            }
            v
        } else {
            0.0
        };

        let sample_at = host
            .active_time()
            .unwrap_or(self.frames[frame_idx].delay_clock);
        let mut host_state = host.flow_state(&self.scope, graph_id, &desc.node_id)?;
        let state: &mut FlowNodeState = if let Some(s) = host_state.as_deref_mut() {
            s
        } else {
            ensure_frame_flow_state_slot(
                &mut self.frames,
                frame_idx,
                desc.flow_state_slot as usize,
                &self.budget,
            )?
        };

        // 两阶段事务准备：先只读计算目标时间、采样有限性与续体预算，全部通过后再原子提交持久状态与寄存器。
        let (sample_t, forward, next_pc, state_update, crossed_pins, needed_bytes) =
            match entry_kind {
                ExecEntryKind::Stop => {
                    let t = state.timeline_time().clamp(0.0, length);
                    let next_gen = state.timeline_generation.wrapping_add(1);
                    (
                        t,
                        state.timeline_forward,
                        desc.fallthrough_pc,
                        Some((None, None, Some(false), Some(next_gen))),
                        Vec::new(),
                        0usize,
                    )
                }
                ExecEntryKind::SetNewTime => {
                    let t = new_time_raw.clamp(0.0, length);
                    (
                        t,
                        state.timeline_forward,
                        desc.update_pc,
                        Some((Some(t), None, None, None)),
                        Vec::new(),
                        0usize,
                    )
                }
                ExecEntryKind::Play
                | ExecEntryKind::Main
                | ExecEntryKind::PlayFromStart
                | ExecEntryKind::Reverse
                | ExecEntryKind::ReverseFromEnd => {
                    let forward = matches!(
                        entry_kind,
                        ExecEntryKind::Play | ExecEntryKind::Main | ExecEntryKind::PlayFromStart
                    );
                    let t = match entry_kind {
                        ExecEntryKind::PlayFromStart => 0.0,
                        ExecEntryKind::ReverseFromEnd => length,
                        _ => state.timeline_time().clamp(0.0, length),
                    };
                    let crossed = desc.def.crossed_events(t, t, forward, true);
                    let needed_conts = 1usize.saturating_add(crossed.len());
                    let needed_bytes = self
                        .cont_stack
                        .len()
                        .saturating_add(needed_conts)
                        .saturating_mul(std::mem::size_of::<VmCont>());
                    let next_gen = state.timeline_generation.wrapping_add(1);
                    (
                        t,
                        forward,
                        desc.update_pc,
                        Some((Some(t), Some(forward), Some(true), Some(next_gen))),
                        crossed,
                        needed_bytes,
                    )
                }
                _ => {
                    let t = state.timeline_time().clamp(0.0, length);
                    (
                        t,
                        state.timeline_forward,
                        desc.fallthrough_pc,
                        None,
                        Vec::new(),
                        0usize,
                    )
                }
            };

        // 1. 先执行无副作用轨道采样校验（任意轨道非有限/异常时直接报错，不脏改任何持久状态）。
        let staged_samples = prepare_timeline_samples(desc, sample_t)?;
        // 2. 再预留续体高水位预算（预算不足时同样零状态污染）。
        if needed_bytes > self.cont_charged_bytes {
            let delta = needed_bytes - self.cont_charged_bytes;
            self.budget.retain(delta)?;
            self.cont_charged_bytes = needed_bytes;
        }
        // 3. 全部可失败校验通过，原子提交持久 FlowNodeState、寄存器与续体。
        let mut push_wait = None;
        if let Some((new_t, new_fwd, new_playing, new_gen)) = state_update {
            if let Some(t) = new_t {
                state.set_timeline_time(t);
            }
            if let Some(fwd) = new_fwd {
                state.timeline_forward = fwd;
            }
            if let Some(playing) = new_playing {
                state.timeline_playing = playing;
            }
            if let Some(gen_id) = new_gen {
                state.timeline_generation = gen_id;
                if new_playing == Some(true) {
                    push_wait = Some(gen_id);
                }
            }
        }
        drop(host_state);

        self.commit_timeline_samples(desc, base, forward, staged_samples);
        self.frames[frame_idx].mark_effect_ready(desc.effect_slot);

        if let Some(generation) = push_wait {
            self.push_cont_checked(VmCont::TimelineWait {
                desc_idx,
                generation,
                sample_at,
                phase: 0,
            })?;
            // 逆序压入事件轨道触发 PC（按排序后的 event_pcs 二分查找），使 Update 完成后按正序逐一触发事件引脚。
            for pin in crossed_pins.iter().rev() {
                if let Ok(idx) = desc
                    .event_pcs
                    .binary_search_by(|(p, _)| p.as_str().cmp(pin.as_str()))
                {
                    self.push_cont_checked(VmCont::Jump(desc.event_pcs[idx].1))?;
                }
            }
        }
        Ok(M2Flow::Jump(next_pc as usize))
    }

    /// 推进 `TimelineWait` 续体（判断结束、循环回绕或挂入 60Hz 定时延迟队列）。
    pub(super) fn advance_timeline_wait(
        &mut self,
        host: &mut dyn Host,
        frame_idx: usize,
        chunk_idx: u16,
        desc_idx: u16,
        generation: u64,
        sample_at: Duration,
        phase: usize,
    ) -> Result<Option<usize>, String> {
        let module = self.module.clone();
        let chunk = module.chunk(chunk_idx);
        let desc = &chunk.timelines[desc_idx as usize];
        let length = desc.def.effective_length();
        if !length.is_finite() || length < 0.0 {
            return Err("timeline length must be finite and non-negative".into());
        }
        let graph_id = chunk.graph_id;

        let mut host_state = host.flow_state(&self.scope, graph_id, &desc.node_id)?;
        let state: &mut FlowNodeState = if let Some(s) = host_state.as_deref_mut() {
            s
        } else {
            ensure_frame_flow_state_slot(
                &mut self.frames,
                frame_idx,
                desc.flow_state_slot as usize,
                &self.budget,
            )?
        };

        if !state.timeline_playing || state.timeline_generation != generation {
            return Ok(None);
        }
        let forward = state.timeline_forward;
        let current = state.timeline_time().clamp(0.0, length);
        let at_end = if forward {
            current >= length - TIMELINE_EPS
        } else {
            current <= TIMELINE_EPS
        };

        if at_end && (!desc.def.looping || length <= TIMELINE_EPS) {
            state.timeline_playing = false;
            return Ok(Some(desc.finished_pc as usize));
        }
        drop(host_state);

        if at_end {
            self.push_cont_checked(VmCont::TimelineAdvance {
                desc_idx,
                generation,
                sample_at,
                step: None,
            })?;
            return Ok(None);
        }

        let remaining = if forward { length - current } else { current };
        let interval = TIMELINE_STEPS[phase];
        let step = VmTimelineStep {
            duration: Duration::from_secs_f64(remaining.min(interval.as_secs_f64())),
            next_phase: (phase + 1) % TIMELINE_STEPS.len(),
        };
        let deadline = sample_at
            .checked_add(step.duration)
            .ok_or("flow delay time overflow")?;
        let next_ordinal = self.frames[frame_idx]
            .ordinal
            .checked_add(1)
            .ok_or("execution ordinal overflow")?;
        // 先完成 retained 预留，成功后再推进 ordinal 与入队，防止预算不足时留下脏 ordinal。
        self.budget.retain(desc.node_id.len() + 64)?;
        self.frames[frame_idx].ordinal = next_ordinal;
        self.frames[frame_idx]
            .delayed_paths
            .push(Reverse(VmDelayedPath {
                deadline,
                ordinal: next_ordinal,
                node_id: desc.node_id.clone(),
                route: VmDelayRoute::Timeline {
                    desc_idx,
                    generation,
                    step,
                },
            }));
        Ok(None)
    }

    /// 推进 `TimelineAdvance` 续体（推进时间轴、写入新采样值、触发事件与下一次 Update）。
    pub(super) fn advance_timeline_step(
        &mut self,
        host: &mut dyn Host,
        frame_idx: usize,
        chunk_idx: u16,
        base: usize,
        desc_idx: u16,
        generation: u64,
        sample_at: Duration,
        step: Option<VmTimelineStep>,
    ) -> Result<Option<usize>, String> {
        let module = self.module.clone();
        let chunk = module.chunk(chunk_idx);
        let desc = &chunk.timelines[desc_idx as usize];
        let length = desc.def.effective_length();
        if !length.is_finite() || length < 0.0 {
            return Err("timeline length must be finite and non-negative".into());
        }
        let graph_id = chunk.graph_id;

        let next_ordinal = self.frames[frame_idx]
            .ordinal
            .checked_add(1)
            .ok_or("execution ordinal overflow")?;
        let mut host_state = host.flow_state(&self.scope, graph_id, &desc.node_id)?;
        let state: &mut FlowNodeState = if let Some(s) = host_state.as_deref_mut() {
            s
        } else {
            ensure_frame_flow_state_slot(
                &mut self.frames,
                frame_idx,
                desc.flow_state_slot as usize,
                &self.budget,
            )?
        };

        if !state.timeline_playing || state.timeline_generation != generation {
            return Ok(None);
        }
        let forward = state.timeline_forward;
        let (prev, next_time) = if let Some(st) = step {
            let prev = state.timeline_time().clamp(0.0, length);
            let position =
                Duration::try_from_secs_f64(prev).map_err(|_| "invalid Timeline position")?;
            let next_time = if forward {
                let candidate = position.saturating_add(st.duration).as_secs_f64();
                if length - candidate <= TIMELINE_EPS {
                    length
                } else {
                    candidate
                }
            } else {
                let candidate = position.saturating_sub(st.duration).as_secs_f64();
                if candidate <= TIMELINE_EPS {
                    0.0
                } else {
                    candidate
                }
            };
            // 防护极大时间（如 2^49 秒）下 f64 精度不足导致单拍推进被舍入回 prev 的逻辑活锁。
            if !st.duration.is_zero() && next_time == prev {
                return Err("Timeline position cannot advance at extreme time precision".into());
            }
            (prev, next_time)
        } else {
            let wrapped = if forward { 0.0 } else { length };
            (wrapped, wrapped)
        };
        let crossed = desc
            .def
            .crossed_events(prev, next_time, forward, step.is_none());
        let needed_conts = 1usize.saturating_add(crossed.len());
        let needed_bytes = self
            .cont_stack
            .len()
            .saturating_add(needed_conts)
            .saturating_mul(std::mem::size_of::<VmCont>());
        // 两阶段提交：先完成无副作用采样与预算预留，全部通过后再提交时间状态、ordinal 与寄存器。
        let staged_samples = prepare_timeline_samples(desc, next_time)?;
        if needed_bytes > self.cont_charged_bytes {
            let delta = needed_bytes - self.cont_charged_bytes;
            self.budget.retain(delta)?;
            self.cont_charged_bytes = needed_bytes;
        }
        state.set_timeline_time(next_time);
        drop(host_state);

        self.frames[frame_idx].ordinal = next_ordinal;
        self.commit_timeline_samples(desc, base, forward, staged_samples);
        self.frames[frame_idx].mark_effect_ready(desc.effect_slot);

        self.push_cont_checked(VmCont::TimelineWait {
            desc_idx,
            generation,
            sample_at,
            phase: step.map_or(0, |s| s.next_phase),
        })?;
        for pin in crossed.iter().rev() {
            if let Ok(idx) = desc
                .event_pcs
                .binary_search_by(|(p, _)| p.as_str().cmp(pin.as_str()))
            {
                self.push_cont_checked(VmCont::Jump(desc.event_pcs[idx].1))?;
            }
        }
        Ok(Some(desc.update_pc as usize))
    }



    /// 弹出当前帧最早到期的延迟路径；若尚未到期则挂起 `Suspension::Delay`。
    pub(super) fn pop_delayed_path(
        &mut self,
        host: &mut dyn Host,
        frame_idx: usize,
        chunk_idx: u16,
    ) -> Result<Option<M2Flow>, String> {
        let Some(Reverse(path)) = self.frames[frame_idx].delayed_paths.pop() else {
            return Ok(None);
        };
        let is_timeline = matches!(path.route, VmDelayRoute::Timeline { .. });
        let next_pc = match path.route {
            VmDelayRoute::Completed(pc) => pc,
            VmDelayRoute::Timeline {
                desc_idx,
                generation,
                step,
            } => {
                let module = self.module.clone();
                let chunk = module.chunk(chunk_idx);
                let desc = &chunk.timelines[desc_idx as usize];
                let graph_id = chunk.graph_id;
                let alive = {
                    let host_state = host.flow_state(&self.scope, graph_id, &desc.node_id)?;
                    if let Some(s) = host_state.as_deref() {
                        s.timeline_playing && s.timeline_generation == generation
                    } else {
                        let slot = desc.flow_state_slot as usize;
                        self.frames[frame_idx]
                            .flow_states
                            .get(slot)
                            .and_then(|s| s.as_ref())
                            .is_some_and(|s| {
                                s.timeline_playing && s.timeline_generation == generation
                            })
                    }
                };
                if !alive {
                    return Ok(Some(M2Flow::EndBranch));
                }
                self.push_cont_checked(VmCont::TimelineAdvance {
                    desc_idx,
                    generation,
                    sample_at: path.deadline,
                    step: Some(step),
                })?;
                desc.fallthrough_pc
            }
        };

        let now = host
            .active_time()
            .unwrap_or(self.frames[frame_idx].delay_clock);
        let duration = path.deadline.saturating_sub(now);
        self.frames[frame_idx].delay_clock = path.deadline;

        if duration.is_zero() {
            return Ok(Some(M2Flow::Jump(next_pc as usize)));
        }

        self.frames[frame_idx].pc = next_pc;
        self.pending_suspend = Some(PendingSuspend::Delay {
            node_id: path.node_id,
            next_pc,
            is_timeline,
        });
        self.state = InvocationState::Suspended(Suspension::Delay(duration));
        Ok(Some(M2Flow::SuspendOrYield))
    }

    fn commit_timeline_samples(
        &mut self,
        desc: &TimelineDesc,
        base: usize,
        forward: bool,
        staged: Vec<(u16, VmVal)>,
    ) {
        if let Some(reg) = desc.direction_reg {
            self.value_stack[base + reg as usize] = VmVal::from_value(Value::Name(
                if forward { "Forward" } else { "Backward" }.into(),
            ));
        }
        for (reg, val) in staged {
            self.value_stack[base + reg as usize] = val;
        }
    }

    /// 执行 `HostQuery` / `HostCommand` / `HostTask`。
    pub(super) fn exec_host_op(
        &mut self,
        host: &mut dyn Host,
        frame_idx: usize,
        chunk_idx: u16,
        base: usize,
        desc_idx: u16,
        as_exec: bool,
    ) -> Result<M2Flow, String> {
        let module = self.module.clone();
        let chunk = module.chunk(chunk_idx);
        let desc = &chunk.host_ops[desc_idx as usize];
        self.set_node_source(chunk.graph_id, &desc.node_id);
        // HostQuery 为只读查询，纯函数上下文完全允许；仅 HostCommand / HostTask 禁止在纯上下文执行。
        if desc.kind != HostOperationKind::Query {
            self.check_not_pure(frame_idx)?;
        }
        if desc.kind == HostOperationKind::Task {
            self.check_sync_async_allowed(false)?;
            if self.frames[frame_idx].is_function {
                return Err("function cannot suspend on HostTask".into());
            }
        }

        let spec = host
            .operation_spec(desc.operation)
            .ok_or("host operation is not registered")?;
        if spec.kind != desc.kind || !self.prepared.accepts_host_spec(&spec) {
            return Err(
                "host operation is not declared with the frozen version and call mode".into(),
            );
        }
        let graph = self
            .prepared
            .program()
            .graphs
            .get(&chunk.graph_id)
            .ok_or("compiled graph missing")?;
        if !self
            .prepared
            .accepts_node_host_spec(graph, &desc.node_id, &spec)
        {
            return Err("compiled host node signature differs from the catalog".into());
        }
        if desc.inputs.len() != spec.inputs.len() {
            return Err("host input set differs from frozen schema".into());
        }

        // 按 spec.inputs 顺序构造规范化实参。
        let mut raw_pairs: Vec<(&ValueType, Value)> = Vec::with_capacity(spec.inputs.len());
        for port in &spec.inputs {
            let (_, reg, _) = desc
                .inputs
                .iter()
                .find(|(n, _, _)| n == &port.name)
                .ok_or("host input missing declared field")?;
            raw_pairs.push((
                &port.ty,
                self.value_stack[base + *reg as usize].to_value_cloned(),
            ));
        }
        let canon = canonical_borrowed_inputs(
            &self.prepared.program().types,
            raw_pairs.iter().map(|(ty, v)| (*ty, v)),
            &self.budget,
            self.limits.value_bytes,
        )?;
        let args: HostValues = spec
            .inputs
            .iter()
            .map(|p| p.name.clone())
            .zip(canon)
            .collect();
        validate_parameters(&args, &spec.inputs, self.limits.value_bytes).map_err(|err| {
            self.set_node_source(chunk.graph_id, &desc.node_id);
            self.format_host_param_error(err, desc.operation, &desc.node_id, "arguments")
        })?;

        let call = self.next_effect_call_id(frame_idx, &desc.node_id)?;

        if desc.kind == HostOperationKind::Task {
            host.invocation_retained_bytes(&self.scope, self.retained_bytes());
            let ticket = host.begin_task(&self.scope, &call, desc.operation, args)?;
            if ticket.instance != self.scope.instance {
                return Err("host task returned a foreign generation or owner".into());
            }
            self.frames[frame_idx].pc = desc.next_pc;
            self.pending_suspend = Some(PendingSuspend::HostTask {
                node_id: desc.node_id.clone(),
                operation: desc.operation,
                ticket,
                desc_idx,
                expected_outputs: spec.outputs,
            });
            self.state = InvocationState::Suspended(Suspension::HostTask { ticket });
            return Ok(M2Flow::SuspendOrYield);
        }

        let values = if desc.kind == HostOperationKind::Query {
            host.query(&self.scope, &call, desc.operation, args)?
        } else {
            let v = host.command(&self.scope, &call, desc.operation, args)?;
            self.host_epoch = Some(host.state_epoch(&self.scope));
            v
        };
        validate_parameters(&values, &spec.outputs, self.limits.value_bytes).map_err(|err| {
            self.set_node_source(chunk.graph_id, &desc.node_id);
            self.format_host_param_error(err, desc.operation, &desc.node_id, "result")
        })?;

        let values = self.canonicalize_host_outputs(values, &desc.outputs)?;
        for (pin, reg, ty) in desc.outputs.iter() {
            let raw = values
                .get(pin)
                .ok_or("host result missing declared output")?;
            validate_vm_public_value(raw, self.limits.value_bytes)?;
            self.budget
                .retain(value_bytes(raw).saturating_add(desc.node_id.len()))?;
            let vm_val = cast_value_in(raw, ty, self.limits.value_bytes)?;
            self.value_stack[base + *reg as usize] = vm_val;
        }
        if desc.effect_slot != u16::MAX {
            self.frames[frame_idx].mark_effect_ready(desc.effect_slot);
        }

        if as_exec {
            if desc.kind == HostOperationKind::Command && host.safe_point_required() {
                self.frames[frame_idx].pc = desc.next_pc;
                self.state = InvocationState::Yielded;
                return Ok(M2Flow::SuspendOrYield);
            }
            Ok(M2Flow::Jump(desc.next_pc as usize))
        } else {
            Ok(M2Flow::Continue)
        }
    }

    fn canonicalize_host_outputs(
        &self,
        values: HostValues,
        outputs: &[(String, u16, ValueType)],
    ) -> Result<HostValues, String> {
        if !values
            .values()
            .any(|v| matches!(v, Value::Array(_) | Value::Struct(_) | Value::Enum(_)))
        {
            return Ok(values);
        }
        self.budget
            .retain(private_rows_bytes::<(String, ValueType, Value)>(
                values.len(),
                values.keys().map(String::len).sum(),
            )?)?;
        let keys: Vec<String> = values.keys().cloned().collect();
        let expected: Vec<ValueType> = keys
            .iter()
            .map(|k| {
                outputs
                    .iter()
                    .find(|(p, _, _)| p == k)
                    .map(|(_, _, ty)| ty.clone())
                    .unwrap_or_else(|| values[k].value_type())
            })
            .collect();
        let owned = self.canonical_owned_values(&expected, values.into_values().collect())?;
        Ok(keys.into_iter().zip(owned).collect())
    }

    /// 执行 `EmitEvent` / `WaitEvent`。
    pub(super) fn exec_event_op(
        &mut self,
        host: &mut dyn Host,
        frame_idx: usize,
        chunk_idx: u16,
        base: usize,
        desc_idx: u16,
        is_wait: bool,
    ) -> Result<M2Flow, String> {
        self.check_not_pure(frame_idx)?;
        let module = self.module.clone();
        let desc = &module.chunk(chunk_idx).events[desc_idx as usize];
        let program = self.prepared.program();

        let target = match desc.target_reg {
            None => self.scope.instance,
            Some(r) => match self.value_stack[base + r as usize].to_value_cloned() {
                Value::Handle(RuntimeHandle::Instance(inst)) => inst,
                _ => return Err("event target must be a typed live instance handle".into()),
            },
        };

        if is_wait {
            self.check_sync_async_allowed(false)?;
            if self.frames[frame_idx].is_function {
                return Err("function cannot suspend on WaitEvent".into());
            }
            if !program.event_schemas.contains_key(&desc.event) {
                return Err("wait event is undeclared".into());
            }
            if target != self.scope.instance && !program.public_events.contains(&desc.event) {
                return Err("cross-instance wait requires a public event interface".into());
            }
            self.frames[frame_idx].pc = desc.next_pc;
            self.pending_suspend = Some(PendingSuspend::WaitEvent {
                node_id: desc.node_id.clone(),
                event: desc.event,
                target,
                desc_idx,
            });
            self.state = InvocationState::Suspended(Suspension::WaitEvent {
                event: desc.event,
                target,
            });
            return Ok(M2Flow::SuspendOrYield);
        }

        let schema = program
            .event_schemas
            .get(&desc.event)
            .ok_or("emitted event is undeclared")?;
        let mut raw_pairs: Vec<(&ValueType, Value)> = Vec::with_capacity(schema.len());
        for port in schema {
            let port_str = port.id.to_string();
            let (_, reg, _) = desc
                .inputs
                .iter()
                .find(|(pin, _, _)| *pin == port_str)
                .or_else(|| desc.inputs.iter().find(|(pin, _, _)| *pin == port.name))
                .ok_or("emitted event argument missing")?;
            raw_pairs.push((
                &port.ty,
                self.value_stack[base + *reg as usize].to_value_cloned(),
            ));
        }
        let canon = canonical_borrowed_inputs(
            &program.types,
            raw_pairs.iter().map(|(ty, v)| (*ty, v)),
            &self.budget,
            self.limits.value_bytes,
        )?;
        let args: NamedValues = schema.iter().map(|p| p.id).zip(canon).collect();
        if target != self.scope.instance && !program.public_events.contains(&desc.event) {
            return Err("cross-instance emit requires a public event interface".into());
        }
        let call = self.next_effect_call_id(frame_idx, &desc.node_id)?;
        host.emit_event(&self.scope, &call, desc.event, target, args)?;
        self.host_epoch = Some(host.state_epoch(&self.scope));
        self.frames[frame_idx].mark_effect_ready(desc.effect_slot);
        Ok(M2Flow::Continue)
    }

    /// 执行 `ConsoleLog` / `PrintString` 并原子发布消息。
    pub(super) fn exec_emit_message(
        &mut self,
        host: &mut dyn Host,
        frame_idx: usize,
        chunk_idx: u16,
        base: usize,
        desc_idx: u16,
    ) -> Result<(), String> {
        self.check_not_pure(frame_idx)?;
        let module = self.module.clone();
        let chunk = module.chunk(chunk_idx);
        let desc = &chunk.messages[desc_idx as usize];
        self.set_node_source(chunk.graph_id, &desc.node_id);
        let call = self.next_effect_call_id(frame_idx, &desc.node_id)?;
        let source = self
            .prepared
            .source_location(chunk.graph_id, &desc.node_id)
            .cloned()
            .unwrap_or(SourceLocation {
                owner: self.prepared.program().owner,
                graph: chunk.graph_id,
                node: None,
                pin: None,
                port: None,
            });

        let mut messages = Vec::new();
        let passthrough: VmVal;

        match &desc.kind {
            MessageKindDesc::ConsoleLog { prefix, in_reg } => {
                let raw_vm = &self.value_stack[base + *in_reg as usize];
                check_value_size(
                    raw_vm
                        .byte_size()
                        .saturating_add(prefix.as_ref().map_or(0, String::len)),
                )?;
                let text = match prefix {
                    Some(p) => format!("{p}{}", raw_vm.to_string_lossy()),
                    None => raw_vm.to_string_lossy(),
                };
                self.budget.retain(text.len())?;
                messages.push(RuntimeMessage {
                    scope: self.scope,
                    call: call.clone(),
                    source,
                    channel: RuntimeMessageChannel::Console,
                    text,
                    color: [1.0; 4],
                    duration: Duration::ZERO,
                    key: None,
                });
                passthrough = raw_vm.clone();
            }
            MessageKindDesc::PrintString {
                in_reg,
                print_to_screen_reg,
                print_to_log_reg,
                text_color_reg,
                duration_reg,
                key_reg,
            } => {
                let raw_vm = &self.value_stack[base + *in_reg as usize];
                check_value_size(raw_vm.byte_size())?;
                let message = raw_vm.to_string_lossy();
                let print_to_screen = self.value_stack[base + *print_to_screen_reg as usize]
                    .as_bool()
                    .unwrap_or(false);
                let print_to_log = self.value_stack[base + *print_to_log_reg as usize]
                    .as_bool()
                    .unwrap_or(false);
                let Value::Color(color) =
                    self.value_stack[base + *text_color_reg as usize].to_value_cloned()
                else {
                    return Err(format!(
                        "Print String expects color on {}.text_color",
                        desc.node_id
                    ));
                };
                let dur_raw = self.value_stack[base + *duration_reg as usize]
                    .as_f64()
                    .ok_or_else(|| {
                        format!("Print String expects number on {}.duration", desc.node_id)
                    })?;
                let duration = checked_duration(dur_raw)?;
                let key = match self.value_stack[base + *key_reg as usize].to_value_cloned() {
                    Value::Name(k) | Value::Str(k) if !k.is_empty() => Some(k),
                    Value::Name(_) | Value::Str(_) => None,
                    _ => return Err(format!("Print String expects name on {}.key", desc.node_id)),
                };
                // 按实际开启的输出通道数量及屏幕通道 key 长度精准计费，避免双关通道虚扣或漏算长 key。
                let active_channels = usize::from(print_to_screen) + usize::from(print_to_log);
                let screen_key_bytes = if print_to_screen {
                    key.as_ref().map_or(0, String::len)
                } else {
                    0
                };
                let retain_bytes = message
                    .len()
                    .saturating_mul(active_channels)
                    .saturating_add(screen_key_bytes);
                if retain_bytes > 0 {
                    self.budget.retain(retain_bytes)?;
                }
                if print_to_screen {
                    messages.push(RuntimeMessage {
                        scope: self.scope,
                        call: call.clone(),
                        source: source.clone(),
                        channel: RuntimeMessageChannel::Screen,
                        text: message.clone(),
                        color,
                        duration,
                        key,
                    });
                }
                if print_to_log {
                    messages.push(RuntimeMessage {
                        scope: self.scope,
                        call: call.clone(),
                        source,
                        channel: RuntimeMessageChannel::Console,
                        text: message,
                        color: [1.0; 4],
                        duration: Duration::ZERO,
                        key: None,
                    });
                }
                passthrough = raw_vm.clone();
            }
        }

        if !messages.is_empty() {
            let count = messages.len();
            if count > 2 || self.emitted_messages.saturating_add(count) > MAX_RECORDS {
                return Err("runtime message count budget exhausted".into());
            }
            for msg in &messages {
                msg.validate()?;
            }
            host.invocation_retained_bytes(&self.scope, self.retained_bytes());
            host.publish_messages(&self.scope, &call, messages)?;
            self.emitted_messages += count;
        }
        if let Some(reg) = desc.eff_reg {
            self.value_stack[base + reg as usize] = passthrough;
        }
        self.frames[frame_idx].mark_effect_ready(desc.effect_slot);
        Ok(())
    }

    /// 执行受控集合纯算子（`Array*`/`Struct*`/`Enum*`）。
    pub(super) fn exec_collection_op(
        &mut self,
        chunk_idx: u16,
        base: usize,
        dst: u16,
        desc_idx: u16,
        remaining: &mut u32,
    ) -> Result<(), String> {
        let module = self.module.clone();
        let desc = &module.chunk(chunk_idx).collections[desc_idx as usize];
        let table = &self.prepared.program().types;

        let mut charge = |cost: crate::ValueVisitCost,
                          constructor: Option<&crate::TypeKey>|
         -> Result<(), String> {
            let steps = u32::try_from(cost.nodes)
                .map_err(|_| "execution step budget exhausted".to_owned())?;
            if *remaining >= steps {
                *remaining -= steps;
            } else {
                let extra = steps - *remaining;
                let total_pending = (self.step_debt as usize)
                    .saturating_add(self.executed_step_debt as usize)
                    .saturating_add(extra as usize);
                if total_pending > self.budget.remaining_steps() {
                    return Err("execution step budget exhausted".into());
                }
                *remaining = 0;
                self.step_debt = self.step_debt.saturating_add(extra);
            }
            let scratch = if constructor.is_some_and(|key| crate::type_requires_numeric(table, key))
            {
                cost.nodes
                    .checked_mul(crate::canonical_recipe_scratch_bytes())
                    .and_then(|n| n.checked_add(cost.bytes))
                    .and_then(|n| n.checked_add(256))
                    .filter(|n| *n <= 16 * 1024 * 1024)
                    .ok_or("numeric constructor scratch budget exceeded")?
            } else {
                0
            };
            self.budget.retain(
                cost.bytes
                    .checked_add(scratch)
                    .ok_or("numeric constructor capacity overflow")?
                    .checked_add(desc.node_id.len())
                    .ok_or("collection copy budget overflow")?,
            )
        };
        let cost_of = |value: &Value| crate::visit_value(value, Default::default(), |_| Ok(()));
        let reserve_refs = |count: usize, fields: bool| -> Result<(), String> {
            if count > if fields { 256 } else { 4096 } {
                return Err("collection snapshot bound exceeded".into());
            }
            self.budget.retain(if fields {
                private_rows_bytes::<(blueprint_definition::FieldId, &Value)>(count, 0)?
            } else {
                private_rows_bytes::<&Value>(count, 0)?
            })
        };

        let result_val: Value = match &desc.kind {
            CollectionOpKind::ArrayMake { ty, item_regs } => {
                if item_regs.len() > 256 {
                    return Err("array make bound exceeded".into());
                }
                crate::validate_type_table(table)?;
                let Some(crate::CompiledTypeDeclaration::Array { max_items, .. }) = table.get(ty)
                else {
                    return Err("array type/bound is invalid".into());
                };
                if item_regs.len() > *max_items as usize || item_regs.len() > 4096 {
                    return Err("array type/bound is invalid".into());
                }
                // 先以零克隆借用方式计算与 `TypedArrayValue::preflight` 等价的访问成本并完成收费，
                // 杜绝预算不足时提前触发大字符串/复合值的堆克隆。
                let preflight_cost = preflight_vm_children(
                    item_regs
                        .iter()
                        .map(|&r| self.value_stack[base + r as usize].visit_cost()),
                    std::mem::size_of::<Value>() + std::mem::size_of::<crate::TypeKey>(),
                )?;
                reserve_refs(item_regs.len(), false)?;
                charge(preflight_cost, Some(ty))?;
                #[cfg(test)]
                crate::controlled_value::record_composite_copy_attempt();
                let mut owned_raw = Vec::with_capacity(item_regs.len());
                for &r in item_regs.iter() {
                    owned_raw.push(self.value_stack[base + r as usize].to_value_cloned());
                }
                Value::Array(TypedArrayValue::new(table, ty.clone(), owned_raw)?)
            }
            CollectionOpKind::ArrayGet {
                ty,
                array_reg,
                index_reg,
            } => {
                let VmVal::Array(array) = &self.value_stack[base + *array_reg as usize] else {
                    return Err("typed array expected".into());
                };
                if array.ty() != ty {
                    return Err("array exact type differs".into());
                }
                let idx = usize::try_from(
                    self.value_stack[base + *index_reg as usize]
                        .as_i64()
                        .ok_or("array index must be integer")?,
                )
                .map_err(|_| "array index must be nonnegative")?;
                let item_ref = array.items().get(idx).ok_or("array index out of bounds")?;
                // 先对借用引用计费，通过后再克隆，避免超预算前白白复制大元素。
                charge(cost_of(item_ref)?, None)?;
                item_ref.clone()
            }
            CollectionOpKind::ArraySet {
                ty,
                array_reg,
                index_reg,
                value_reg,
            } => {
                let VmVal::Array(array) = &self.value_stack[base + *array_reg as usize] else {
                    return Err("typed array expected".into());
                };
                let array = array.clone();
                if array.ty() != ty {
                    return Err("array exact type differs".into());
                }
                let idx = usize::try_from(
                    self.value_stack[base + *index_reg as usize]
                        .as_i64()
                        .ok_or("array index must be integer")?,
                )
                .map_err(|_| "array index must be nonnegative")?;
                if idx >= array.items().len() {
                    return Err("array index out of bounds".into());
                }
                crate::validate_type_table(table)?;
                let repl_cost = self.value_stack[base + *value_reg as usize].visit_cost();
                let preflight_cost = preflight_vm_children(
                    array.items().iter().enumerate().map(|(i, item)| {
                        if i == idx {
                            repl_cost
                        } else {
                            value_visit_cost_borrowed(item)
                        }
                    }),
                    std::mem::size_of::<Value>() + std::mem::size_of::<crate::TypeKey>(),
                )?;
                reserve_refs(array.items().len(), false)?;
                charge(preflight_cost, Some(ty))?;
                let replacement = self.value_stack[base + *value_reg as usize].to_value_cloned();
                Value::Array(array.with_item(table, idx, replacement)?)
            }
            CollectionOpKind::StructMake { ty, field_regs } => {
                crate::validate_type_table(table)?;
                let Some(crate::CompiledTypeDeclaration::Struct { fields: declared }) =
                    table.get(ty)
                else {
                    return Err("struct fields must match declaration exactly".into());
                };
                if field_regs.len() != declared.len() || field_regs.len() > 256 {
                    return Err("struct fields must match declaration exactly".into());
                }
                for ((fid, _), (expected_id, _)) in field_regs.iter().zip(declared.iter()) {
                    if fid != expected_id {
                        return Err("struct fields must match declaration exactly".into());
                    }
                }
                let preflight_cost = preflight_vm_children(
                    field_regs
                        .iter()
                        .map(|&(_, r)| self.value_stack[base + r as usize].visit_cost()),
                    std::mem::size_of::<Value>()
                        + std::mem::size_of::<crate::TypeKey>()
                        + field_regs.len()
                            * (std::mem::size_of::<blueprint_definition::FieldId>() + 32),
                )?;
                reserve_refs(field_regs.len(), true)?;
                charge(preflight_cost, Some(ty))?;
                #[cfg(test)]
                crate::controlled_value::record_composite_copy_attempt();
                let mut owned_pairs = Vec::with_capacity(field_regs.len());
                for &(fid, r) in field_regs.iter() {
                    owned_pairs.push((fid, self.value_stack[base + r as usize].to_value_cloned()));
                }
                Value::Struct(TypedStructValue::new(
                    table,
                    ty.clone(),
                    owned_pairs.into_iter().collect(),
                )?)
            }
            CollectionOpKind::StructGet {
                ty,
                struct_reg,
                field,
            } => {
                let VmVal::Struct(value) = &self.value_stack[base + *struct_reg as usize] else {
                    return Err("typed struct expected".into());
                };
                if value.ty() != ty {
                    return Err("struct exact type differs".into());
                }
                let item_ref = value.fields().get(field).ok_or("struct field undeclared")?;
                charge(cost_of(item_ref)?, None)?;
                item_ref.clone()
            }
            CollectionOpKind::StructSet {
                ty,
                struct_reg,
                field,
                value_reg,
            } => {
                let VmVal::Struct(value) = &self.value_stack[base + *struct_reg as usize] else {
                    return Err("typed struct expected".into());
                };
                let value = value.clone();
                if value.ty() != ty {
                    return Err("struct exact type differs".into());
                }
                if !value.fields().contains_key(field) {
                    return Err("struct field undeclared".into());
                }
                crate::validate_type_table(table)?;
                let repl_cost = self.value_stack[base + *value_reg as usize].visit_cost();
                let preflight_cost = preflight_vm_children(
                    value.fields().iter().map(|(id, item)| {
                        if id == field {
                            repl_cost
                        } else {
                            value_visit_cost_borrowed(item)
                        }
                    }),
                    std::mem::size_of::<Value>()
                        + std::mem::size_of::<crate::TypeKey>()
                        + value.fields().len()
                            * (std::mem::size_of::<blueprint_definition::FieldId>() + 32),
                )?;
                reserve_refs(value.fields().len(), true)?;
                charge(preflight_cost, Some(ty))?;
                let replacement = self.value_stack[base + *value_reg as usize].to_value_cloned();
                Value::Struct(value.with_field(table, *field, replacement)?)
            }
            CollectionOpKind::EnumConst { ty, variant } => {
                crate::validate_type_table(table)?;
                if !matches!(table.get(ty), Some(crate::CompiledTypeDeclaration::Enum { variants }) if variants.contains_key(variant))
                {
                    return Err("typed value shape/variant differs from declaration".into());
                }
                charge(
                    crate::ValueVisitCost {
                        bytes: std::mem::size_of::<Value>()
                            + std::mem::size_of::<crate::TypeKey>()
                            + std::mem::size_of::<blueprint_definition::VariantId>(),
                        nodes: 1,
                        depth: 1,
                        logical_bytes: 0,
                    },
                    None,
                )?;
                Value::Enum(TypedEnumValue::new(table, ty.clone(), *variant)?)
            }
            CollectionOpKind::EnumIs {
                ty,
                variant,
                in_reg,
            } => {
                let VmVal::Enum(value) = &self.value_stack[base + *in_reg as usize] else {
                    return Err("typed enum expected".into());
                };
                if value.ty() != ty {
                    return Err("enum exact type differs".into());
                }
                let res = Value::Bool(value.variant() == *variant);
                charge(cost_of(&res)?, None)?;
                res
            }
        };

        validate_vm_public_value(&result_val, self.limits.value_bytes)?;
        self.value_stack[base + dst as usize] = VmVal::from_value(result_val);
        Ok(())
    }

    /// 进入 `ForEach` 集合遍历。
    pub(super) fn exec_foreach_enter(
        &mut self,
        frame_idx: usize,
        chunk_idx: u16,
        base: usize,
        desc_idx: u16,
        remaining: &mut u32,
    ) -> Result<M2Flow, String> {
        let module = self.module.clone();
        let desc = &module.chunk(chunk_idx).for_eaches[desc_idx as usize];
        if self.frames[frame_idx].is_function && desc.body_is_task {
            return Err("function cannot iterate a suspending task body".into());
        }
        if desc.body_is_task {
            self.check_sync_async_allowed(false)?;
        }
        let VmVal::Array(array) = &self.value_stack[base + desc.array_reg as usize] else {
            return Err("ForEach expects typed array".into());
        };
        let array = array.clone();
        if array.ty() != &desc.ty {
            return Err("ForEach array exact type differs".into());
        }
        self.budget.retain(array.cost().bytes)?;

        if array.items().is_empty() {
            if let Some(reg) = desc.count_reg {
                self.value_stack[base + reg as usize] = VmVal::Int(0);
                if self.frames[frame_idx].reg_written_tracked {
                    self.frames[frame_idx].reg_written.mark_ready(reg);
                }
            }
            self.frames[frame_idx].mark_effect_ready(desc.effect_slot);
            return Ok(M2Flow::Jump(desc.completed_pc as usize));
        }

        // 严守当前切片边界：余额为 0 时回退至 ForEachEnter 指令 PC 并立即让出，禁止借全局预算突破切片。
        if *remaining == 0 {
            self.frames[frame_idx].pc = self.frames[frame_idx].pc.saturating_sub(1);
            self.state = InvocationState::Yielded;
            return Ok(M2Flow::SuspendOrYield);
        }

        // 先在修改父帧 PC 与续体栈之前完成调用深度、体入口与子帧预检，消除建帧失败导致的半提交状态。
        if self.frames.len() >= self.limits.depth {
            return Err("ForEach call depth exhausted".into());
        }
        let _ = self.prepared.entry_directory(desc.body_entry)?;

        let item0 = array.items()[0].clone();
        // 先压入子帧（若预算/参数校验失败，父帧 PC、续体与切片余量均未被污染）。
        let saved_parent_pc = self.frames[frame_idx].pc;
        let parent_resume_pc = self.module.chunk(chunk_idx).code.len() as u32;
        let saved_cont_len = self.cont_stack.len();
        self.push_cont_checked(VmCont::ForEach {
            array,
            body_entry: desc.body_entry,
            body_chunk: desc.body_chunk,
            next_index: 1,
            count_reg: desc.count_reg,
            effect_slot: desc.effect_slot,
            completed_pc: desc.completed_pc,
        })?;
        self.frames[frame_idx].pc = parent_resume_pc;
        if let Err(err) =
            self.push_foreach_body_frame(frame_idx, desc.body_entry, desc.body_chunk, item0, 0)
        {
            self.cont_stack.truncate(saved_cont_len);
            self.frames[frame_idx].pc = saved_parent_pc;
            return Err(err);
        }
        *remaining -= 1;
        Ok(M2Flow::FramePushed)
    }

    /// 压入单个 `ForEach` 迭代体调用帧（直接将 `item`/`index` 写入连续寄存器，零 HashMap；
    /// 任何校验失败时回滚已扩容的 `value_stack`，保证无半提交脏栈）。
    pub(super) fn push_foreach_body_frame(
        &mut self,
        parent_idx: usize,
        body_entry: EntryKey,
        body_chunk: u16,
        item: Value,
        ordinal: usize,
    ) -> Result<(), String> {
        if self.frames.len() >= self.limits.depth {
            return Err("ForEach call depth exhausted".into());
        }
        let entry = self.prepared.entry_directory(body_entry)?.entry.clone();
        self.budget.retain(private_rows_bytes::<(PortId, Value)>(
            entry.inputs.len(),
            0,
        )?)?;

        let callee = self.module.chunk(body_chunk);
        self.budget.retain(callee.frame_retained_bytes)?;

        // 先完成全部端口校验、输入值准备与 retained 计费，再扩容 `value_stack`，避免中途失败留下孤儿寄存器槽。
        let mut prepared_inputs = Vec::with_capacity(entry.inputs.len());
        let mut total_input_bytes = 0usize;
        for port in &entry.inputs {
            let (val, charge_bytes) = match port.name.as_str() {
                "item" => (VmVal::from_value(item.clone()), value_bytes(&item)),
                "index" => (VmVal::Int(ordinal as i64), std::mem::size_of::<i64>()),
                _ => return Err("ForEach body needs item/index ports".into()),
            };
            total_input_bytes = total_input_bytes.saturating_add(charge_bytes);
            prepared_inputs.push(val);
        }
        self.budget.retain(total_input_bytes)?;

        let new_base = self.value_stack.len();
        let new_reg_count = callee.reg_count as usize;
        self.value_stack
            .resize(new_base + new_reg_count, VmVal::None);
        for (slot, vm_val) in prepared_inputs.into_iter().enumerate() {
            self.value_stack[new_base + slot] = vm_val;
        }
        let local_base = new_base + callee.local_base as usize;
        for (i, default_val) in callee.local_defaults.iter().enumerate() {
            self.value_stack[local_base + i] = default_val.clone();
        }

        let mut body_written = EffectBitset::default();
        let track_written = self.debug_tracking;
        if track_written {
            for slot in 0..entry.inputs.len() {
                body_written.mark_ready(slot as u16);
            }
            for i in 0..callee.local_defaults.len() {
                body_written.mark_ready(callee.local_base + i as u16);
            }
        }

        let parent_is_fn = self.frames[parent_idx].is_function;
        let parent_pure = self.frames[parent_idx].is_pure_context;
        let cont_base = self.cont_stack.len();
        self.frames.push(VmFrame {
            id: std::sync::OnceLock::new(),
            chunk_idx: body_chunk,
            base: new_base,
            pc: 0,
            cont_base,
            ordinal: 0,
            debug_ordinal: 0,
            local_epoch: 0,
            trace_visit: None,
            debug_point_cursor: None,
            effect_bits: EffectBitset::default(),
            reg_written: body_written,
            reg_written_tracked: track_written,
            flow_states: Vec::new(),
            delayed_paths: std::collections::BinaryHeap::new(),
            delay_clock: Duration::ZERO,
            is_function: callee.is_function || parent_is_fn,
            is_pure_context: callee.pure_context || parent_pure,
            is_pure_call: false,
            is_foreach_body: true,
            caller_call_desc: None,
        });
        Ok(())
    }

    /// 执行 `GetPublicProperty`。
    pub(super) fn exec_public_get_prop(
        &mut self,
        host: &mut dyn Host,
        frame_idx: usize,
        chunk_idx: u16,
        base: usize,
        dst: u16,
        desc_idx: u16,
    ) -> Result<(), String> {
        let module = self.module.clone();
        let desc = &module.chunk(chunk_idx).public_props[desc_idx as usize];
        let target = extract_public_target(&self.value_stack[base + desc.target_reg as usize])?;
        let call = self.next_effect_call_id(frame_idx, &desc.node_id)?;
        let value = host.get_public_property(&self.scope, &call, desc.import, target)?;
        validate_public_value(&value)?;
        let value = if matches!(value, Value::Array(_) | Value::Struct(_) | Value::Enum(_)) {
            self.canonical_owned_values(std::slice::from_ref(&desc.ty), vec![value])?
                .pop()
                .ok_or("canonicalized public property value missing")?
        } else {
            value
        };
        let vm_val = cast_value_in(&value, &desc.ty, self.limits.value_bytes)?;
        self.value_stack[base + dst as usize] = vm_val;
        Ok(())
    }

    /// 执行 `SubscribePublicSignal`。
    pub(super) fn exec_public_subscribe(
        &mut self,
        host: &mut dyn Host,
        frame_idx: usize,
        chunk_idx: u16,
        base: usize,
        desc_idx: u16,
    ) -> Result<(), String> {
        self.check_not_pure(frame_idx)?;
        self.check_sync_async_allowed(false)?;
        if self.frames[frame_idx].is_function {
            return Err("synchronous function cannot subscribe across owners".into());
        }
        let module = self.module.clone();
        let desc = &module.chunk(chunk_idx).public_subs[desc_idx as usize];
        let target = extract_public_target(&self.value_stack[base + desc.target_reg as usize])?;
        let call = self.next_effect_call_id(frame_idx, &desc.node_id)?;
        host.subscribe_public_signal(&self.scope, &call, desc.import, target, desc.event)?;
        self.host_epoch = Some(host.state_epoch(&self.scope));
        self.frames[frame_idx].mark_effect_ready(desc.effect_slot);
        Ok(())
    }

    /// 执行 `PublicCall`。
    pub(super) fn exec_public_call(
        &mut self,
        host: &mut dyn Host,
        frame_idx: usize,
        chunk_idx: u16,
        base: usize,
        desc_idx: u16,
    ) -> Result<M2Flow, String> {
        self.check_not_pure(frame_idx)?;
        self.check_sync_async_allowed(true)?;
        let module = self.module.clone();
        let desc = &module.chunk(chunk_idx).public_calls[desc_idx as usize];
        let target = extract_public_target(&self.value_stack[base + desc.target_reg as usize])?;
        let synchronous = host.public_call_is_synchronous(&self.scope, desc.import, target)?;
        if (self.frames[frame_idx].is_function || self.public_synchronous) && !synchronous {
            return Err(
                "function/public synchronous invocation cannot call a suspending public interface"
                    .into(),
            );
        }

        let mut raw_pairs: Vec<(PortId, &ValueType, Value)> = Vec::with_capacity(desc.args.len());
        for (_, port_id, reg, ty) in desc.args.iter() {
            let pid = port_id.ok_or("public port must have stable PortId")?;
            let val = self.value_stack[base + *reg as usize].to_value_cloned();
            validate_public_value(&val)?;
            raw_pairs.push((pid, ty, val));
        }
        let canon = canonical_borrowed_inputs(
            &self.prepared.program().types,
            raw_pairs.iter().map(|(_, ty, v)| (*ty, v)),
            &self.budget,
            self.limits.value_bytes,
        )?;
        let args: NamedValues = raw_pairs
            .iter()
            .map(|(pid, _, _)| *pid)
            .zip(canon)
            .collect();

        let call = self.next_effect_call_id(frame_idx, &desc.node_id)?;
        host.invocation_retained_bytes(&self.scope, self.retained_bytes());
        let ticket = if synchronous {
            host.begin_synchronous_public_call(&self.scope, &call, desc.import, target, args)?
        } else {
            host.begin_public_call(&self.scope, &call, desc.import, target, args)?
        };
        if ticket.instance != self.scope.instance {
            return Err("public call returned a foreign caller ticket".into());
        }

        let expected_outputs = desc
            .outputs
            .iter()
            .map(|(name, _, ty)| HostParameter {
                name: name.clone(),
                ty: ty.clone(),
                object_kind: None,
            })
            .collect();
        self.frames[frame_idx].pc = desc.completed_pc;
        self.pending_suspend = Some(PendingSuspend::PublicCall {
            node_id: desc.node_id.clone(),
            ticket,
            desc_idx,
            expected_outputs,
        });
        self.state = InvocationState::Suspended(Suspension::HostTask { ticket });
        Ok(M2Flow::SuspendOrYield)
    }

    /// 执行外部函数库调用（`LibraryFunction` 含同步 Wasm 直调与 `CaptureBusiness`，以及 `LibraryTask`）。
    #[allow(clippy::too_many_arguments)]
    pub(super) fn exec_library_call(
        &mut self,
        host: &mut dyn Host,
        frame_idx: usize,
        chunk_idx: u16,
        base: usize,
        desc_idx: u16,
        as_exec: bool,
        remaining: &mut u32,
    ) -> Result<M2Flow, String> {
        self.library_error = None;
        let module = self.module.clone();
        let chunk = module.chunk(chunk_idx);
        let desc = &chunk.lib_calls[desc_idx as usize];
        let binding = &desc.call;
        self.set_node_source(chunk.graph_id, &desc.node_id);
        // 每次重新进入外部函数库节点前清除旧输出就绪位，避免等待或失败期间读到上次结果。
        if desc.effect_slot != u16::MAX {
            self.frames[frame_idx].unmark_effect_ready(desc.effect_slot);
        }

        if self.frames[frame_idx].is_pure_context
            && (binding.is_task()
                || binding.is_write()
                || binding.error_mode() == LibraryErrorMode::CaptureBusiness)
        {
            return Err(
                "pure function cannot produce external effects, suspend or call impure code".into(),
            );
        }
        if binding.is_task() {
            self.check_sync_async_allowed(false)?;
            if self.frames[frame_idx].is_function {
                return Err(self.record_library_error(
                    binding,
                    LibraryCallError::new(
                        LibraryCallErrorKind::Protocol,
                        "cell.library.wait_in_function",
                        "function cannot suspend on LibraryTask",
                    ),
                ));
            }
        }

        let public_target = if let Some(reg) = desc.public_target_reg {
            match extract_public_target(&self.value_stack[base + reg as usize]) {
                Ok(t) => Some(t),
                Err(_) => {
                    return Err(self.record_library_error(
                        binding,
                        LibraryCallError::new(
                            LibraryCallErrorKind::Input,
                            "cell.library.public_target",
                            "public_target requires an actual Owner or Instance handle",
                        ),
                    ));
                }
            }
        } else {
            None
        };

        if desc.args.len() != binding.inputs().len() {
            return Err("library input set differs from frozen ports".into());
        }
        let program = self.prepared.program().clone();
        let program_types = &program.types;
        let mut business_inputs: Vec<(PortId, &ValueType, Value)> =
            Vec::with_capacity(desc.args.len());
        for (_, port_id, reg, _) in desc.args.iter() {
            let id = port_id.ok_or("library input requires stable PortId")?;
            let ty = binding
                .input_value_type(&id)
                .ok_or("library input has unknown port")?;
            let val = self.value_stack[base + *reg as usize].to_value_cloned();
            business_inputs.push((id, ty, val));
        }
        for (id, _, value) in &business_inputs {
            binding
                .validate_input_ref_in(program_types, *id, value, self.limits.value_bytes)
                .map_err(|e| self.record_library_error(binding, e))?;
        }
        binding
            .preflight_parameter_projection(program_types, Default::default())
            .map_err(|e| self.record_library_error(binding, e))?;
        self.budget.retain(binding.parameter_bytes()).map_err(|m| {
            self.record_library_error(
                binding,
                LibraryCallError::new(
                    LibraryCallErrorKind::Budget,
                    "cell.library.parameter_budget",
                    m,
                ),
            )
        })?;
        let canon = canonical_borrowed_inputs(
            program_types,
            business_inputs.iter().map(|(_, ty, v)| (*ty, v)),
            &self.budget,
            self.limits.value_bytes,
        )?;
        let args: NamedValues = business_inputs
            .iter()
            .map(|(id, _, _)| *id)
            .zip(canon)
            .collect();
        let args = binding
            .validate_inputs_in(program_types, args, self.limits.value_bytes)
            .map_err(|e| self.record_library_error(binding, e))?;
        for value in args.values() {
            self.budget.process_value(value)?;
            self.budget.retain(value_bytes(value)).map_err(|m| {
                self.record_library_error(
                    binding,
                    LibraryCallError::new(
                        LibraryCallErrorKind::Budget,
                        "cell.library.input_budget",
                        m,
                    ),
                )
            })?;
        }

        let call = self.next_effect_call_id(frame_idx, &desc.node_id)?;

        if binding.is_task() {
            host.invocation_retained_bytes(&self.scope, self.retained_bytes());
            let ticket = match public_target {
                Some(target) => {
                    host.begin_library_public_task(&self.scope, &call, binding, target, args)
                }
                None => host.begin_library_task(&self.scope, &call, binding, args),
            }
            .map_err(|e| self.record_library_error(binding, e))?;
            if ticket.instance != self.scope.instance {
                host.cancel_task(&self.scope, ticket);
                return Err(self.record_library_error(
                    binding,
                    LibraryCallError::new(
                        LibraryCallErrorKind::Protocol,
                        "cell.library.ticket",
                        "library task returned a foreign instance",
                    ),
                ));
            }
            let expected_outputs = binding
                .outputs()
                .keys()
                .map(|id| {
                    let key = id.to_string();
                    HostParameter {
                        ty: binding.output_types()[&key].clone(),
                        name: key,
                        object_kind: None,
                    }
                })
                .collect();
            self.frames[frame_idx].pc = desc.then_pc;
            self.suspended_library = Some(binding.clone());
            self.pending_suspend = Some(PendingSuspend::LibraryTask {
                node_id: desc.node_id.clone(),
                ticket,
                desc_idx,
                call: binding.clone(),
                expected_outputs,
            });
            self.state = InvocationState::Suspended(Suspension::HostTask { ticket });
            return Ok(M2Flow::SuspendOrYield);
        }

        let diagnostic_credit = binding.sync_error_capture_bytes();
        if diagnostic_credit != 0 {
            self.capture_budget_result(binding, self.budget.retain(diagnostic_credit))?;
        }

        let outputs = if binding.is_sync_number_wasm() {
            let input = match args.values().next() {
                Some(Value::Float(v)) if args.len() == 1 => *v,
                _ => {
                    return Err(self.record_library_error(
                        binding,
                        LibraryCallError::new(
                            LibraryCallErrorKind::Input,
                            "cell.library.sync_input",
                            "direct Number input is absent",
                        ),
                    ));
                }
            };
            // 进入同步 Wasm 前把当前切片剩余步数归还给 RunBudget，与沙箱共享精确余额！
            let saved_remaining = *remaining;
            self.budget.refund_steps(saved_remaining);
            *remaining = 0;

            let meter =
                crate::LibrarySyncMeter::new_with_slice(self.budget.clone(), saved_remaining)
                    .map_err(|e| self.record_library_error(binding, e))?;
            let raw_res =
                host.library_sync_number(&self.scope, &call, binding, input, meter.clone());
            let used_by_wasm = meter.slice_steps_used();
            let result = match raw_res {
                Ok(v) => {
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        meter.complete().map(|_| v)
                    }
                    #[cfg(target_arch = "wasm32")]
                    {
                        meter.complete_after_sdk("ok").map(|_| v)
                    }
                }
                Err(error) => {
                    let res = if error.kind == LibraryCallErrorKind::Business {
                        #[cfg(not(target_arch = "wasm32"))]
                        {
                            meter.complete().and_then(|_| Err(error))
                        }
                        #[cfg(target_arch = "wasm32")]
                        {
                            meter
                                .complete_after_sdk("declared_business")
                                .and_then(|_| Err(error))
                        }
                    } else {
                        Err(meter.failure().unwrap_or(error))
                    };
                    meter.close();
                    res
                }
            };

            // 重新租借剩余切片步数（若 Wasm 用光预算则保持 0）。
            let left_in_slice = saved_remaining.saturating_sub(used_by_wasm);
            if left_in_slice > 0
                && let Ok(re_leased) = self.budget.lease_steps(left_in_slice)
            {
                *remaining = re_leased;
            }

            result.and_then(|value| {
                if !value.is_finite() {
                    return Err(LibraryCallError::new(
                        LibraryCallErrorKind::Output,
                        "cell.library.sync_output",
                        "direct Number result must be finite",
                    ));
                }
                Ok([(
                    binding
                        .outputs()
                        .keys()
                        .next()
                        .expect("validated sync output")
                        .to_owned(),
                    Value::Float(if value == 0.0 { 0.0 } else { value }),
                )]
                .into_iter()
                .collect())
            })
        } else {
            match public_target {
                Some(target) => {
                    host.library_public_function(&self.scope, &call, binding, target, args)
                }
                None => host.library_function(&self.scope, &call, binding, args),
            }
        };

        let mut target_pc = desc.then_pc;
        match outputs {
            Ok(outputs) => {
                let outputs = binding
                    .validate_outputs_in(program_types, outputs, self.limits.value_bytes)
                    .map_err(|e| self.record_library_error(binding, e))?;
                for value in outputs.values() {
                    self.budget.process_value(value)?;
                    self.budget
                        .retain(value_bytes(value).saturating_add(desc.node_id.len()))
                        .map_err(|m| {
                            self.record_library_error(
                                binding,
                                LibraryCallError::new(
                                    LibraryCallErrorKind::Budget,
                                    "cell.library.output_budget",
                                    m,
                                ),
                            )
                        })?;
                }
                let by_pin: HostValues = outputs
                    .into_iter()
                    .map(|(id, v)| (id.to_string(), v))
                    .collect();
                let by_pin = self.canonicalize_host_outputs(by_pin, &desc.outputs)?;
                let mut staged_writes = Vec::with_capacity(desc.outputs.len());
                for (pin, reg, ty) in desc.outputs.iter() {
                    if let Some(val) = by_pin.get(pin) {
                        let vm_val = cast_value_in(val, ty, self.limits.value_bytes)?;
                        staged_writes.push((*reg, vm_val));
                    }
                }
                // 正常返回时清空非活动的业务错误输出寄存器，避免循环中暴露历史错误输出。
                for &(_, err_reg) in desc.error_outputs.iter() {
                    self.value_stack[base + err_reg as usize] = VmVal::None;
                    if self.frames[frame_idx].reg_written_tracked {
                        self.frames[frame_idx].reg_written.unmark_ready(err_reg);
                    }
                }
                for (reg, vm_val) in staged_writes {
                    self.value_stack[base + reg as usize] = vm_val;
                    if self.frames[frame_idx].reg_written_tracked {
                        self.frames[frame_idx].reg_written.mark_ready(reg);
                    }
                }
            }
            Err(error) => {
                if diagnostic_credit == 0 {
                    return Err(self.record_library_error(binding, error));
                }
                self.populate_fault_source();
                let error = error.attributed(binding, self.last_source.clone());
                if error.kind != LibraryCallErrorKind::Business {
                    return Err(self.record_library_error(binding, error));
                }
                if error.field.is_some()
                    || !binding.spec().errors.iter().any(|declared| {
                        declared.code == error.code && declared.description == error.message
                    })
                {
                    return Err(self.record_library_error(
                        binding,
                        LibraryCallError::new(
                            LibraryCallErrorKind::Protocol,
                            "cell.library.sync_error_catalog",
                            "synchronous business error differs from the frozen catalogue",
                        ),
                    ));
                }
                if binding.error_mode() != LibraryErrorMode::CaptureBusiness {
                    return Err(self.record_library_error(binding, error));
                }
                if error.code.len() > self.limits.value_bytes
                    || error.message.len() > self.limits.value_bytes
                {
                    return self.capture_budget_result(
                        binding,
                        Err("captured business error exceeds single-value budget".into()),
                    );
                }
                // 业务错误分支清空非活动的正常输出寄存器，避免循环中暴露上轮成功结果。
                for &(_, out_reg, _) in desc.outputs.iter() {
                    self.value_stack[base + out_reg as usize] = VmVal::None;
                    if self.frames[frame_idx].reg_written_tracked {
                        self.frames[frame_idx].reg_written.unmark_ready(out_reg);
                    }
                }
                let err_map = [
                    ("code", error.code),
                    ("message", error.message),
                    ("field", String::new()),
                ];
                for (key, text) in err_map {
                    let pin = blueprint_definition::library_error_port_id(key)
                        .expect("reserved error key")
                        .to_string();
                    if let Some((_, reg)) = desc.error_outputs.iter().find(|(p, _)| p == &pin) {
                        self.value_stack[base + *reg as usize] = VmVal::str(text);
                        if self.frames[frame_idx].reg_written_tracked {
                            self.frames[frame_idx].reg_written.mark_ready(*reg);
                        }
                    }
                }
                target_pc = desc.failed_pc;
            }
        }

        if desc.effect_slot != u16::MAX {
            self.frames[frame_idx].mark_effect_ready(desc.effect_slot);
        }
        if binding.is_write() {
            self.host_epoch = Some(host.state_epoch(&self.scope));
        }
        if as_exec {
            if binding.is_write() && host.safe_point_required() {
                self.frames[frame_idx].pc = target_pc;
                self.state = InvocationState::Yielded;
                return Ok(M2Flow::SuspendOrYield);
            }
            Ok(M2Flow::Jump(target_pc as usize))
        } else {
            Ok(M2Flow::Continue)
        }
    }

    /// 按明确节点 ID 刷新 `last_source`（用于挂起恢复或宿主参数报错的精准归因）。
    pub(super) fn set_node_source(
        &mut self,
        graph_id: blueprint_definition::GraphId,
        node_id: &str,
    ) {
        self.last_source = self.prepared.source_location(graph_id, node_id).cloned();
    }

    /// 格式化宿主对象类别诊断信息，与旧执行器 `host_parameter_error` 逐字对齐。
    fn format_host_param_error(
        &self,
        error: String,
        operation: HostOperation,
        node_id: &str,
        direction: &str,
    ) -> String {
        if !error.starts_with("host object handle has the wrong declared category") {
            return error;
        }
        let mut message = format!(
            "{error}; operation={}; direction={direction}; runtime_node={node_id}",
            operation.identifier(),
        );
        if let Some(author_node) = self.last_source.as_ref().and_then(|s| s.node) {
            message.push_str(&format!("; author_node={author_node}"));
        }
        message
    }

    /// 挂起恢复入口（对应 `ProgramInvocation::resume`）。校验失败时严格保持原挂起态不丢失。
    pub(crate) fn resume(&mut self, payload: ResumePayload) -> Result<(), String> {
        let Some(pending) = self.pending_suspend.take() else {
            return Err("resume does not match the suspended invocation and generation".into());
        };
        let frame_idx = match self.frames.len().checked_sub(1) {
            Some(i) => i,
            None => {
                self.pending_suspend = Some(pending);
                return Err("suspended frame is missing".into());
            }
        };
        let chunk_idx = self.frames[frame_idx].chunk_idx;
        let base = self.frames[frame_idx].base;
        let module = self.module.clone();
        let chunk = module.chunk(chunk_idx);
        let graph_id = chunk.graph_id;

        // 预先定位挂起节点源码，确保后续校验或归因报错均携带准确 SourceLocation。
        self.set_node_source(graph_id, pending.node_id());

        let result: Result<(), String> = match (&pending, payload) {
            (
                PendingSuspend::Delay {
                    next_pc,
                    is_timeline,
                    ..
                },
                ResumePayload::DelayElapsed,
            ) => {
                self.frames[frame_idx].pc = *next_pc;
                // 普通 Delay 恢复完成计费 1 步（Timeline 已在 TimelineAdvance 扣步）。
                if !*is_timeline {
                    self.step_debt = self.step_debt.saturating_add(1);
                }
                self.host_epoch = None;
                self.state = InvocationState::Ready;
                Ok(())
            }
            (
                PendingSuspend::WaitEvent {
                    event,
                    target,
                    desc_idx,
                    ..
                },
                ResumePayload::Event {
                    event: actual,
                    target: scope,
                    values,
                },
            ) if *event == actual && *target == scope => (|| {
                let schema = self
                    .prepared
                    .program()
                    .event_schemas
                    .get(event)
                    .ok_or("wait event signature is missing")?;
                // 使用集合 O(N) 校验未声明端口，消除 O(N²) 扫描。
                let declared_ids: std::collections::HashSet<PortId> =
                    schema.iter().map(|port| port.id).collect();
                if values.keys().any(|id| !declared_ids.contains(id)) {
                    return Err("event resume contains an undeclared port".into());
                }
                let values = canonical_owned_arguments(
                    &self.prepared.program().types,
                    schema,
                    values,
                    &self.budget,
                    self.limits.value_bytes,
                )?;
                // 阶段 1（Prepare）：完整校验、分离 PortId/名称命名空间、暂存全部目标写集与预算。
                let mut by_id: std::collections::HashMap<String, &Value> =
                    std::collections::HashMap::with_capacity(schema.len());
                let mut by_name: std::collections::HashMap<&str, &Value> =
                    std::collections::HashMap::with_capacity(schema.len());
                let mut total_val_bytes = 0usize;
                for port in schema {
                    let v = values
                        .get(&port.id)
                        .ok_or("event resume is missing a declared port")?;
                    validate_vm_public_value(v, self.limits.value_bytes)?;
                    total_val_bytes = total_val_bytes
                        .checked_add(value_bytes(v))
                        .ok_or("event value reservation overflow")?;
                    by_id.insert(port.id.to_string(), v);
                    by_name.entry(port.name.as_str()).or_insert(v);
                }
                let desc = &chunk.events[*desc_idx as usize];
                let mut staged_writes = Vec::with_capacity(desc.outputs.len());
                for (pin, reg, ty) in desc.outputs.iter() {
                    let raw = by_id
                        .get(pin)
                        .copied()
                        .or_else(|| by_name.get(pin.as_str()).copied())
                        .ok_or("resume result is missing a declared output")?;
                    let vm_val = cast_value_in(raw, ty, self.limits.value_bytes)?;
                    staged_writes.push((*reg, vm_val));
                }
                let alias_copy = values.values().try_fold(0usize, |sum, value| {
                    sum.checked_add(
                        clone_payload_bytes(value)
                            .checked_mul(2)
                            .ok_or("event alias copy overflow")?,
                    )
                    .ok_or("event alias copy overflow")
                })?;
                let total_retain = alias_copy
                    .checked_add(private_rows_bytes::<(String, Value)>(
                        schema.len() * 2,
                        schema.iter().map(|p| p.name.len() + 64).sum(),
                    )?)
                    .and_then(|b| b.checked_add(total_val_bytes))
                    .ok_or("event alias reservation overflow")?;
                for port in schema {
                    if let Some(v) = values.get(&port.id) {
                        self.budget.process_value(v)?;
                    }
                }
                self.budget.retain(total_retain)?;

                // 阶段 2（Commit）：无失败地原子写入寄存器、就绪位与 PC。
                let frame = &mut self.frames[frame_idx];
                for (reg, vm_val) in staged_writes {
                    self.value_stack[base + reg as usize] = vm_val;
                    if frame.reg_written_tracked {
                        frame.reg_written.mark_ready(reg);
                    }
                }
                frame.mark_effect_ready(desc.effect_slot);
                frame.pc = desc.next_pc;
                self.host_epoch = None;
                self.state = InvocationState::Ready;
                Ok(())
            })(),
            (
                PendingSuspend::HostTask {
                    node_id,
                    operation,
                    ticket,
                    desc_idx,
                    expected_outputs,
                },
                ResumePayload::HostTask {
                    ticket: actual,
                    result,
                },
            ) if *ticket == actual => (|| {
                let values = result?;
                validate_parameters(&values, expected_outputs, self.limits.value_bytes).map_err(
                    |err| self.format_host_param_error(err, *operation, node_id, "result"),
                )?;
                let desc = &chunk.host_ops[*desc_idx as usize];
                let values = self.canonicalize_host_outputs(values, &desc.outputs)?;
                let mut total_retain = 0usize;
                for value in values.values() {
                    validate_vm_public_value(value, self.limits.value_bytes)?;
                    total_retain = total_retain
                        .checked_add(value_bytes(value))
                        .ok_or("host task output budget overflow")?;
                }
                let mut staged_writes = Vec::with_capacity(desc.outputs.len());
                for (pin, reg, ty) in desc.outputs.iter() {
                    let raw = values
                        .get(pin)
                        .ok_or("resume result is missing a declared output")?;
                    let vm_val = cast_value_in(raw, ty, self.limits.value_bytes)?;
                    staged_writes.push((*reg, vm_val));
                }
                for value in values.values() {
                    self.budget.process_value(value)?;
                }
                self.budget.retain(total_retain)?;

                let frame = &mut self.frames[frame_idx];
                for (reg, vm_val) in staged_writes {
                    self.value_stack[base + reg as usize] = vm_val;
                    if frame.reg_written_tracked {
                        frame.reg_written.mark_ready(reg);
                    }
                }
                frame.mark_effect_ready(desc.effect_slot);
                frame.pc = desc.next_pc;
                self.host_epoch = None;
                self.state = InvocationState::Ready;
                Ok(())
            })(),
            (
                PendingSuspend::PublicCall {
                    ticket,
                    desc_idx,
                    expected_outputs,
                    ..
                },
                ResumePayload::HostTask {
                    ticket: actual,
                    result,
                },
            ) if *ticket == actual => (|| {
                let values = result?;
                for v in values.values() {
                    validate_public_value(v)?;
                }
                validate_parameters(&values, expected_outputs, self.limits.value_bytes)?;
                let desc = &chunk.public_calls[*desc_idx as usize];
                let values = self.canonicalize_host_outputs(values, &desc.outputs)?;
                let mut total_retain = 0usize;
                for value in values.values() {
                    validate_vm_public_value(value, self.limits.value_bytes)?;
                    total_retain = total_retain
                        .checked_add(value_bytes(value))
                        .ok_or("public call output budget overflow")?;
                }
                let mut staged_writes = Vec::with_capacity(desc.outputs.len());
                for (pin, reg, ty) in desc.outputs.iter() {
                    let raw = values
                        .get(pin)
                        .ok_or("resume result is missing a declared output")?;
                    let vm_val = cast_value_in(raw, ty, self.limits.value_bytes)?;
                    staged_writes.push((*reg, vm_val));
                }
                for value in values.values() {
                    self.budget.process_value(value)?;
                }
                self.budget.retain(total_retain)?;

                let frame = &mut self.frames[frame_idx];
                for (reg, vm_val) in staged_writes {
                    self.value_stack[base + reg as usize] = vm_val;
                    if frame.reg_written_tracked {
                        frame.reg_written.mark_ready(reg);
                    }
                }
                frame.mark_effect_ready(desc.effect_slot);
                frame.pc = desc.completed_pc;
                self.host_epoch = None;
                self.state = InvocationState::Ready;
                Ok(())
            })(),
            (
                PendingSuspend::LibraryTask {
                    ticket,
                    desc_idx,
                    call,
                    expected_outputs,
                    ..
                },
                ResumePayload::LibraryTask {
                    ticket: actual,
                    result,
                },
            ) if *ticket == actual => {
                let call = call.clone();
                let desc = &chunk.lib_calls[*desc_idx as usize];
                let res = match result {
                    Ok(values) => (|| {
                        let rows_bytes =
                            private_rows_bytes::<(PortId, Value)>(values.len(), 0)?;
                        let named = library_named_values(values)
                            .map_err(|e| self.record_library_error(&call, e))?;
                        let checked = call
                            .validate_outputs_in(
                                &self.prepared.program().types,
                                named,
                                self.limits.value_bytes,
                            )
                            .map_err(|e| self.record_library_error(&call, e))?;
                        let by_pin: HostValues = checked
                            .into_iter()
                            .map(|(id, v)| (id.to_string(), v))
                            .collect();
                        validate_parameters(&by_pin, expected_outputs, self.limits.value_bytes)?;
                        let by_pin = self.canonicalize_host_outputs(by_pin, &desc.outputs)?;
                        let mut total_retain = rows_bytes;
                        for value in by_pin.values() {
                            validate_vm_public_value(value, self.limits.value_bytes)?;
                            total_retain = total_retain
                                .checked_add(value_bytes(value))
                                .ok_or("library task output budget overflow")?;
                        }
                        let mut staged_writes = Vec::with_capacity(desc.outputs.len());
                        for (pin, reg, ty) in desc.outputs.iter() {
                            let raw = by_pin
                                .get(pin)
                                .ok_or("resume result is missing a declared output")?;
                            let vm_val = cast_value_in(raw, ty, self.limits.value_bytes)?;
                            staged_writes.push((*reg, vm_val));
                        }
                        for value in by_pin.values() {
                            self.budget.process_value(value)?;
                        }
                        self.budget.retain(total_retain)?;

                        // 阶段 2（Commit）：清空非活动错误输出并原子提交正常输出。
                        let frame = &mut self.frames[frame_idx];
                        for &(_, err_reg) in desc.error_outputs.iter() {
                            self.value_stack[base + err_reg as usize] = VmVal::None;
                            if frame.reg_written_tracked {
                                frame.reg_written.unmark_ready(err_reg);
                            }
                        }
                        for (reg, vm_val) in staged_writes {
                            self.value_stack[base + reg as usize] = vm_val;
                            if frame.reg_written_tracked {
                                frame.reg_written.mark_ready(reg);
                            }
                        }
                        frame.mark_effect_ready(desc.effect_slot);
                        frame.pc = desc.then_pc;
                        Ok(())
                    })(),
                    Err(error) => (|| {
                        let error = error.attributed(&call, self.last_source.clone());
                        if call.error_mode() != LibraryErrorMode::CaptureBusiness
                            || error.kind != LibraryCallErrorKind::Business
                        {
                            self.capture_budget_result(
                                &call,
                                self.budget.retain(call.error_attribution_bytes()),
                            )?;
                            return Err(self.record_library_error(&call, error));
                        }
                        let text_len = error.code.len()
                            + error.message.len()
                            + error.field.as_ref().map_or(0, String::len);
                        if error.code.len() > self.limits.value_bytes
                            || error.message.len() > self.limits.value_bytes
                            || error
                                .field
                                .as_ref()
                                .is_some_and(|s| s.len() > self.limits.value_bytes)
                        {
                            return self.capture_budget_result(
                                &call,
                                Err("captured business error exceeds single-value budget".into()),
                            );
                        }
                        let resv = private_rows_bytes::<(String, Value)>(3, 3 * 64 + text_len)
                            .and_then(|b| {
                                b.checked_add(private_rows_bytes::<(String, ValueType)>(3, 3 * 64)?)
                                    .ok_or_else(|| "captured business error overflow".into())
                            })
                            .and_then(|b| {
                                b.checked_add(call.error_attribution_bytes())
                                    .ok_or_else(|| "captured business error overflow".into())
                            })
                            .and_then(|b| self.budget.retain(b));
                        self.capture_budget_result(&call, resv)?;

                        // 阶段 2（Commit）：清空非活动正常输出并原子提交错误输出。
                        let frame = &mut self.frames[frame_idx];
                        for &(_, out_reg, _) in desc.outputs.iter() {
                            self.value_stack[base + out_reg as usize] = VmVal::None;
                            if frame.reg_written_tracked {
                                frame.reg_written.unmark_ready(out_reg);
                            }
                        }
                        for (key, text) in [
                            ("code", error.code),
                            ("message", error.message),
                            ("field", error.field.unwrap_or_default()),
                        ] {
                            let pin = blueprint_definition::library_error_port_id(key)
                                .expect("reserved error key")
                                .to_string();
                            if let Some((_, reg)) =
                                desc.error_outputs.iter().find(|(p, _)| p == &pin)
                            {
                                self.value_stack[base + *reg as usize] = VmVal::str(text);
                                if frame.reg_written_tracked {
                                    frame.reg_written.mark_ready(*reg);
                                }
                            }
                        }
                        frame.mark_effect_ready(desc.effect_slot);
                        frame.pc = desc.failed_pc;
                        Ok(())
                    })(),
                };
                if res.is_ok() {
                    self.suspended_library = None;
                    self.host_epoch = None;
                    self.state = InvocationState::Ready;
                }
                res
            }
            _ => Err("resume does not match the suspended invocation and generation".into()),
        };

        if result.is_err() {
            // 任何校验失败均保持原有挂起上下文，确保后续重试或调试检视仍有效。
            self.pending_suspend = Some(pending);
        }
        result
    }
}

/// 统一帧私有流控状态槽访问（独立函数以允许同时借用 `budget`/`cont_stack`）：先按扩容槽位增量与状态大小向统一预算预留，再执行 `resize`。
fn ensure_frame_flow_state_slot<'a>(
    frames: &'a mut [VmFrame],
    frame_idx: usize,
    slot: usize,
    budget: &crate::run_support::RunBudget,
) -> Result<&'a mut FlowNodeState, String> {
    let cur_len = frames[frame_idx].flow_states.len();
    let slot_delta = (slot + 1).saturating_sub(cur_len);
    let needs_init = cur_len <= slot || frames[frame_idx].flow_states[slot].is_none();
    let mut reserve_bytes = slot_delta
        .checked_mul(std::mem::size_of::<Option<FlowNodeState>>())
        .ok_or("flow state slot reservation overflow")?;
    if needs_init {
        reserve_bytes = reserve_bytes
            .checked_add(std::mem::size_of::<FlowNodeState>() + 64)
            .ok_or("flow state slot reservation overflow")?;
    }
    if reserve_bytes > 0 {
        budget.retain(reserve_bytes)?;
    }
    let frame = &mut frames[frame_idx];
    if frame.flow_states.len() <= slot {
        frame.flow_states.resize(slot + 1, None);
    }
    Ok(frame.flow_states[slot].get_or_insert_with(FlowNodeState::default))
}

fn validate_vm_public_value(value: &Value, limit: usize) -> Result<(), String> {
    check_bytes_lengths(value)?;
    if value_bytes(value) > limit {
        return Err("execution value size budget exhausted".into());
    }
    match value {
        Value::Float(v) if !v.is_finite() => Err("runtime number is not finite".into()),
        Value::Color(v) if v.iter().any(|x| !x.is_finite()) => {
            Err("runtime color is not finite".into())
        }
        Value::Vector(v) if v.iter().any(|x| !x.is_finite()) => {
            Err("runtime vector is not finite".into())
        }
        _ => Ok(()),
    }
}

fn extract_public_target(val: &VmVal) -> Result<RuntimeHandle, String> {
    match val.to_value_cloned() {
        Value::Handle(h @ (RuntimeHandle::Owner(_) | RuntimeHandle::Instance(_))) => Ok(h),
        _ => Err("public target must be a typed Owner/Instance handle".into()),
    }
}

/// 无副作用预采样全部绑定轨道并校验有限性；全部成功后再提交至持久状态与寄存器。
fn prepare_timeline_samples(desc: &TimelineDesc, time: f64) -> Result<Vec<(u16, VmVal)>, String> {
    let mut staged = Vec::with_capacity(desc.track_regs.len());
    for &(track_idx, reg) in desc.track_regs.iter() {
        let val = sample_timeline_track(&desc.def.tracks[track_idx], time)?;
        staged.push((reg, val));
    }
    Ok(staged)
}

/// 零克隆借用版 `ValueVisitCost` 计算，与 `controlled_value::preflight_children` 完全一致。
fn value_visit_cost_borrowed(value: &Value) -> crate::ValueVisitCost {
    match value {
        Value::Array(a) => a.cost(),
        Value::Struct(s) => s.cost(),
        Value::Enum(e) => e.cost(),
        Value::Str(s) | Value::Text(s) | Value::Name(s) | Value::Object(s) => {
            crate::ValueVisitCost {
                bytes: std::mem::size_of::<Value>().saturating_add(s.len()),
                logical_bytes: 0,
                nodes: 1,
                depth: 1,
            }
        }
        Value::Bytes(b) => crate::ValueVisitCost {
            bytes: std::mem::size_of::<Value>(),
            logical_bytes: b.len(),
            nodes: 1,
            depth: 1,
        },
        _ => crate::ValueVisitCost {
            bytes: std::mem::size_of::<Value>(),
            logical_bytes: 0,
            nodes: 1,
            depth: 1,
        },
    }
}

/// 零克隆预检受控集合子项总成本（与 `controlled_value::preflight_children` 字节级等价）。
fn preflight_vm_children(
    children: impl Iterator<Item = crate::ValueVisitCost>,
    root_bytes: usize,
) -> Result<crate::ValueVisitCost, String> {
    let limits = crate::ValueVisitLimits::default();
    let mut cost = crate::ValueVisitCost {
        bytes: root_bytes,
        nodes: 1,
        depth: 1,
        logical_bytes: 0,
    };
    for child in children {
        cost.logical_bytes = cost
            .logical_bytes
            .checked_add(child.logical_bytes)
            .filter(|n| *n <= 16 * 1024 * 1024)
            .ok_or("composite Bytes logical budget exceeded")?;
        cost.bytes = cost
            .bytes
            .checked_add(child.bytes)
            .ok_or("composite bytes overflow")?;
        cost.nodes = cost
            .nodes
            .checked_add(child.nodes)
            .ok_or("composite nodes overflow")?;
        cost.depth = cost.depth.max(
            child
                .depth
                .checked_add(1)
                .ok_or("composite depth overflow")?,
        );
        if cost.bytes > limits.bytes || cost.nodes > limits.nodes || cost.depth > limits.depth {
            return Err("composite construction budget exceeded".into());
        }
    }
    Ok(cost)
}

fn sample_timeline_track(
    track: &blueprint_definition::TimelineTrack,
    time: f64,
) -> Result<VmVal, String> {
    match &track.kind {
        TimelineTrackKind::Float { keys } => {
            let v = sample_float_keys(keys, time);
            if !v.is_finite() {
                return Err("timeline float track sample is not finite".into());
            }
            Ok(VmVal::Float(v))
        }
        TimelineTrackKind::Vector { x, y, z } => {
            let v = [
                sample_float_keys(x, time),
                sample_float_keys(y, time),
                sample_float_keys(z, time),
            ];
            if v.iter().any(|c| !c.is_finite()) {
                return Err("timeline vector track sample is not finite".into());
            }
            Ok(VmVal::vector(v))
        }
        TimelineTrackKind::Color { r, g, b, a } => {
            let c = [
                sample_float_keys(r, time) as f32,
                sample_float_keys(g, time) as f32,
                sample_float_keys(b, time) as f32,
                sample_float_keys(a, time) as f32,
            ];
            if c.iter().any(|x| !x.is_finite()) {
                return Err("timeline color track sample is not finite".into());
            }
            Ok(VmVal::from_value(Value::Color(c)))
        }
        TimelineTrackKind::Event { .. } => Ok(VmVal::None),
    }
}

fn select_multi_gate(
    state: &mut FlowNodeState,
    output_len: usize,
    start: i64,
    random: bool,
    looping: bool,
    seed: u64,
) -> Option<usize> {
    if output_len == 0 {
        return None;
    }
    if state.count as usize >= output_len {
        if !looping {
            return None;
        }
        *state = FlowNodeState::default();
    }
    let free = |index: usize| state.used[index / 64] & (1 << (index % 64)) == 0;
    let start = usize::try_from(start).ok().filter(|i| *i < output_len);
    let next = if state.count == 0 && start.is_some() {
        start
    } else if random {
        let remaining = output_len - state.count as usize;
        (0..output_len)
            .filter(|&i| free(i))
            .nth((seed % remaining as u64) as usize)
    } else {
        (0..output_len)
            .map(|delta| (state.cursor + delta) % output_len)
            .find(|&i| free(i))
    }?;
    state.used[next / 64] |= 1 << (next % 64);
    state.cursor = (next + 1) % output_len;
    state.count += 1;
    Some(next)
}
