//! 主入口与控制入口共用同一执行器。后续分支保存在调用帧，按深度优先顺序逐步推进。
use super::*;
use crate::{FlowControl, FlowNodeState};
use std::{
    cmp::Reverse,
    hash::{DefaultHasher, Hash, Hasher},
    time::Duration,
};

/// 60 Hz 的三个采样间隔恰好占 50 ms。逐次向上取整会让第 3 个样本错过 50 ms 的宿主帧。
const TIMELINE_STEPS: [Duration; 3] = [
    Duration::from_nanos(16_666_667),
    Duration::from_nanos(16_666_666),
    Duration::from_nanos(16_666_667),
];
const TIMELINE_EPS: f64 = 1e-9;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FlowInput {
    Main,
    Reset,
    Open,
    Close,
    Toggle,
    Break,
    Play,
    PlayFromStart,
    Stop,
    Reverse,
    ReverseFromEnd,
    SetNewTime,
}

impl FlowInput {
    fn from_pin(pin: Option<&String>) -> Self {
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

    pub(super) fn needs_data(self) -> bool {
        matches!(self, Self::Main | Self::Toggle | Self::SetNewTime)
    }
}

pub(super) enum Continuation {
    Sequence { node: Arc<Node>, next: usize },
    For {
        node: Arc<Node>,
        index: i64,
        last: i64,
        broken: bool,
    },
    While { node: Arc<Node> },
    /// Timeline 在一次 Update 分支结束后继续触发跨越的事件轨道引脚。
    TimelineEvents {
        node: Arc<Node>,
        pins: Vec<String>,
        next: usize,
    },
    /// Timeline 在当前步 Update 与事件完成后判断是否结束、循环或挂起等待下一步。
    TimelineWait {
        node: Arc<Node>,
        node_idx: usize,
        generation: u64,
        sample_at: Duration,
        phase: usize,
    },
    /// Timeline 恢复 Delay 后推进时间，或在循环边界立即采样新一轮的起点。
    TimelineAdvance {
        node: Arc<Node>,
        node_idx: usize,
        generation: u64,
        sample_at: Duration,
        step: Option<TimelineStep>,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct TimelineStep {
    duration: Duration,
    next_phase: usize,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum DelayRoute {
    Completed,
    Timeline {
        node_idx: usize,
        generation: u64,
        step: TimelineStep,
    },
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct DelayedPath {
    deadline: Duration,
    ordinal: u64,
    node: NodeId,
    route: DelayRoute,
}

impl Frame {
    pub(super) fn route(&mut self, source: &Node, pin: &str) {
        self.next = source.execution_outputs.get(pin).cloned();
        self.flow_input = FlowInput::from_pin(source.execution_input_pins.get(pin));
    }

    fn continue_with(&mut self, item: Continuation, budget: &RunBudget) -> Result<(), String> {
        if let Continuation::TimelineEvents { pins, .. } = &item {
            budget.retain(crate::run_support::private_rows_bytes::<String>(
                pins.len(),
                pins.iter().map(String::len).sum(),
            )?)?;
        }
        Self::reserve_push(&mut self.continuations, budget)?;
        self.continuations.push(item);
        Ok(())
    }

    fn queue_delay(
        &mut self,
        node: &Node,
        ordinal: u64,
        start: Duration,
        duration: Duration,
        route: DelayRoute,
        budget: &RunBudget,
    ) -> Result<(), String> {
        let deadline = start
            .checked_add(duration)
            .ok_or("flow delay time overflow")?;
        budget.retain(node.id.len())?;
        if self.delayed_paths.len() == self.delayed_paths.capacity() {
            let growth = Self::reserve_growth::<DelayedPath>(self.delayed_paths.len(), budget)?;
            self.delayed_paths
                .try_reserve_exact(growth)
                .map_err(|_| "delay queue allocation failed")?;
        }
        self.delayed_paths.push(Reverse(DelayedPath {
            deadline,
            ordinal,
            node: node.id.clone(),
            route,
        }));
        Ok(())
    }
}

impl Evaluation {
    fn flow_int(&self, pin: &str) -> Result<i64, String> {
        self.inputs.get(pin).and_then(Value::as_i64)
            .ok_or_else(|| format!("missing integer flow input {pin}"))
    }

    fn flow_flag(&self, pin: &str) -> bool {
        matches!(self.inputs.get(pin), Some(Value::Bool(true)))
    }
}

impl ProgramInvocation {
    pub(super) fn route_flow<'a>(
        &mut self,
        flow: &'a FlowControl,
        eval: &Evaluation,
        host: &mut dyn Host,
        values: &mut HostValues,
    ) -> Result<&'a str, String> {
        let frame = self.frames.last_mut().ok_or("missing flow frame")?;
        let input = frame.flow_input;
        let node = &eval.node;
        let next = match flow {
            FlowControl::SwitchOnInt { start_index, cases, .. } => {
                eval.flow_int("selection")?
                    .checked_sub(*start_index)
                    .and_then(|i| usize::try_from(i).ok())
                    .and_then(|i| cases.get(i))
                    .map_or("default", String::as_str)
            }
            FlowControl::SwitchOnString { case_sensitive, cases, .. } => {
                let Some(Value::Str(selection)) = eval.inputs.get("selection") else {
                    return Err("missing string switch selection".into());
                };
                // 未开启区分大小写时按小写折叠匹配，与 UE 5.5 的 Switch on String 一致。
                let folded = (!*case_sensitive).then(|| selection.to_lowercase());
                cases
                    .iter()
                    .find(|(_, name)| match &folded {
                        Some(target) => name.to_lowercase() == *target,
                        None => name == selection,
                    })
                    .map_or("default", |(role, _)| role.as_str())
            }
            FlowControl::Sequence { outputs } => {
                if outputs.len() > 1 {
                    frame.continue_with(
                        Continuation::Sequence { node: node.clone(), next: 1 },
                        &self.budget,
                    )?;
                }
                outputs.first().map_or("", String::as_str)
            }
            FlowControl::ForLoop | FlowControl::ForLoopWithBreak => {
                if input == FlowInput::Break {
                    for item in frame.continuations.iter_mut().rev() {
                        if let Continuation::For { node: active, broken, .. } = item
                            && active.id == node.id
                        {
                            *broken = true;
                            break;
                        }
                    }
                    // 中断入口保留最近一次迭代的索引。
                    if let Some(previous) = frame.effects.get(&node.id) {
                        values.clone_from(&previous.values);
                    }
                    ""
                } else {
                    let index = eval.flow_int("first_index")?;
                    let last = eval.flow_int("last_index")?;
                    values.insert("index".into(), Value::Int(index));
                    if index > last {
                        "completed"
                    } else {
                        frame.continue_with(
                            Continuation::For {
                                node: node.clone(),
                                index,
                                last,
                                broken: false,
                            },
                            &self.budget,
                        )?;
                        "loop_body"
                    }
                }
            }
            FlowControl::WhileLoop => {
                if eval.flow_flag("condition") {
                    frame.continue_with(
                        Continuation::While { node: node.clone() },
                        &self.budget,
                    )?;
                    "loop_body"
                } else {
                    "completed"
                }
            }
            _ => {
                let state = match host.flow_state(&self.scope, frame.graph_id, &node.id)? {
                    Some(state) => state,
                    None => {
                        if !frame.flow_states.contains_key(&eval.node_idx) {
                            self.budget.retain(std::mem::size_of::<FlowNodeState>() + 64)?;
                        }
                        frame.flow_states.entry(eval.node_idx).or_default()
                    }
                };
                stateful_output(flow, state, input, eval, self.scope.invocation, values)?
            }
        };
        Ok(next)
    }

    /// 将同一帧中的延迟分支登记为待恢复路径；其它已经就绪的分支可以继续运行。
    pub(super) fn defer_delay(
        &mut self,
        index: usize,
        node: &Node,
        ordinal: u64,
        duration: Duration,
        host: &dyn Host,
    ) -> Result<bool, String> {
        let frame = &mut self.frames[index];
        if frame.continuations.is_empty() && frame.delayed_paths.is_empty() {
            return Ok(false);
        }
        // A new Delay starts when its branch executes, even during late playback.
        let now = host.active_time().unwrap_or(frame.delay_clock);
        frame.queue_delay(
            node,
            ordinal,
            now,
            duration,
            DelayRoute::Completed,
            &self.budget,
        )?;
        frame.next = None;
        Ok(true)
    }

    /// 执行 Timeline 节点的控制入口（Play/PlayFromStart/Stop/Reverse/ReverseFromEnd/SetNewTime）。
    pub(super) fn route_timeline(
        &mut self,
        def: &blueprint_definition::TimelineDefinition,
        eval: &Evaluation,
        host: &mut dyn Host,
        values: &mut HostValues,
    ) -> Result<&'static str, String> {
        let frame = self.frames.last_mut().ok_or("missing timeline frame")?;
        if frame.function {
            return Err("function cannot suspend on Timeline".into());
        }
        let input = frame.flow_input;
        let node = &eval.node;
        let length = def.effective_length();
        let state = match host.flow_state(&self.scope, frame.graph_id, &node.id)? {
            Some(state) => state,
            None => {
                if !frame.flow_states.contains_key(&eval.node_idx) {
                    self.budget.retain(std::mem::size_of::<FlowNodeState>() + 64)?;
                }
                frame.flow_states.entry(eval.node_idx).or_default()
            }
        };
        match input {
            FlowInput::Stop => {
                state.timeline_playing = false;
                state.timeline_generation = state.timeline_generation.wrapping_add(1);
                let t = state.timeline_time().clamp(0.0, length);
                let forward = state.timeline_forward;
                sample_timeline_outputs(def, t, forward, values);
                Ok("")
            }
            FlowInput::SetNewTime => {
                let raw = eval
                    .inputs
                    .get("new_time")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                if !raw.is_finite() {
                    return Err("Timeline New Time requires a finite number".into());
                }
                let t = raw.clamp(0.0, length);
                state.set_timeline_time(t);
                let forward = state.timeline_forward;
                sample_timeline_outputs(def, t, forward, values);
                Ok("update")
            }
            FlowInput::Play
            | FlowInput::Main
            | FlowInput::PlayFromStart
            | FlowInput::Reverse
            | FlowInput::ReverseFromEnd => {
                let forward = matches!(
                    input,
                    FlowInput::Play | FlowInput::Main | FlowInput::PlayFromStart
                );
                let t = match input {
                    FlowInput::PlayFromStart => 0.0,
                    FlowInput::ReverseFromEnd => length,
                    _ => state.timeline_time().clamp(0.0, length),
                };
                state.set_timeline_time(t);
                state.timeline_forward = forward;
                state.timeline_playing = true;
                state.timeline_generation = state.timeline_generation.wrapping_add(1);
                let generation = state.timeline_generation;
                let crossed: Vec<String> = def.crossed_events(t, t, forward, true);
                sample_timeline_outputs(def, t, forward, values);
                frame.continue_with(
                    Continuation::TimelineWait {
                        node: node.clone(),
                        node_idx: eval.node_idx,
                        generation,
                        sample_at: host.active_time().unwrap_or(frame.delay_clock),
                        phase: 0,
                    },
                    &self.budget,
                )?;
                if !crossed.is_empty() {
                    frame.continue_with(
                        Continuation::TimelineEvents {
                            node: node.clone(),
                            pins: crossed,
                            next: 0,
                        },
                        &self.budget,
                    )?;
                }
                Ok("update")
            }
            _ => Ok(""),
        }
    }

    pub(super) fn advance_flow(&mut self, host: &mut dyn Host) -> Result<bool, String> {
        let frame = self.frames.last_mut().ok_or("missing flow frame")?;
        match frame.continuations.pop() {
            Some(Continuation::Sequence { node, next }) => {
                let NodeKind::FlowControl(FlowControl::Sequence { outputs }) = &node.kind else {
                    return Err("invalid sequence continuation".into());
                };
                frame.route(&node, &outputs[next]);
                if next + 1 < outputs.len() {
                    frame.continuations.push(Continuation::Sequence { node, next: next + 1 });
                }
            }
            Some(Continuation::For { node, index, last, broken }) => {
                if broken || index >= last {
                    frame.route(&node, "completed");
                } else {
                    let index = index + 1;
                    let output = frame.effects.get_mut(&node.id).ok_or("missing loop index")?;
                    output.values.insert("index".into(), Value::Int(index));
                    frame.route(&node, "loop_body");
                    frame.continuations.push(Continuation::For { node, index, last, broken });
                }
            }
            Some(Continuation::While { node }) => {
                frame.next = Some(node.id.clone());
                frame.flow_input = FlowInput::Main;
            }
            Some(Continuation::TimelineEvents { node, pins, next }) => {
                if let Some(pin) = pins.get(next) {
                    frame.route(&node, pin);
                    if next + 1 < pins.len() {
                        frame.continuations.push(Continuation::TimelineEvents {
                            node,
                            pins,
                            next: next + 1,
                        });
                    }
                }
            }
            Some(Continuation::TimelineWait {
                node,
                node_idx,
                generation,
                sample_at,
                phase,
            }) => {
                let NodeKind::Timeline(def) = &node.kind else {
                    return Err("invalid timeline continuation".into());
                };
                let length = def.effective_length();
                let state = match host.flow_state(&self.scope, frame.graph_id, &node.id)? {
                    Some(state) => state,
                    None => frame.flow_states.entry(node_idx).or_default(),
                };
                if !state.timeline_playing || state.timeline_generation != generation {
                    return Ok(true);
                }
                let forward = state.timeline_forward;
                let current = state.timeline_time().clamp(0.0, length);
                let at_end = if forward {
                    current >= length - TIMELINE_EPS
                } else {
                    current <= TIMELINE_EPS
                };
                if at_end && (!def.looping || length <= TIMELINE_EPS) {
                    state.timeline_playing = false;
                    frame.route(&node, "finished");
                    return Ok(true);
                }
                if at_end {
                    frame.continue_with(
                        Continuation::TimelineAdvance {
                            node,
                            node_idx,
                            generation,
                            sample_at,
                            step: None,
                        },
                        &self.budget,
                    )?;
                } else {
                    let remaining = if forward { length - current } else { current };
                    let interval = TIMELINE_STEPS[phase];
                    let step = TimelineStep {
                        duration: Duration::from_secs_f64(remaining.min(interval.as_secs_f64())),
                        next_phase: (phase + 1) % TIMELINE_STEPS.len(),
                    };
                    let ordinal = frame
                        .effects
                        .get(&node.id)
                        .ok_or("missing Timeline sample")?
                        .ordinal;
                    // Advance the planned sample time, not the late wake-up time.
                    // Each due sample still goes through the VM's normal step budget.
                    frame.queue_delay(
                        &node,
                        ordinal,
                        sample_at,
                        step.duration,
                        DelayRoute::Timeline {
                            node_idx,
                            generation,
                            step,
                        },
                        &self.budget,
                    )?;
                }
            }
            Some(Continuation::TimelineAdvance {
                node,
                node_idx,
                generation,
                sample_at,
                step,
            }) => {
                let NodeKind::Timeline(def) = &node.kind else {
                    return Err("invalid timeline advance continuation".into());
                };
                let length = def.effective_length();
                let state = match host.flow_state(&self.scope, frame.graph_id, &node.id)? {
                    Some(state) => state,
                    None => frame.flow_states.entry(node_idx).or_default(),
                };
                if !state.timeline_playing || state.timeline_generation != generation {
                    return Ok(true);
                }
                let forward = state.timeline_forward;
                let (prev, next_time) = if let Some(step) = step {
                    let prev = state.timeline_time().clamp(0.0, length);
                    // Use the same nanosecond grid for crossing an exact event key
                    // and its timer (e.g. six samples must reach 0.1, not 0.09999…).
                    let position = Duration::try_from_secs_f64(prev)
                        .map_err(|_| "invalid Timeline position")?;
                    let next_time = if forward {
                        let candidate = position.saturating_add(step.duration).as_secs_f64();
                        if length - candidate <= TIMELINE_EPS {
                            length
                        } else {
                            candidate
                        }
                    } else {
                        let candidate = position.saturating_sub(step.duration).as_secs_f64();
                        if candidate <= TIMELINE_EPS {
                            0.0
                        } else {
                            candidate
                        }
                    };
                    (prev, next_time)
                } else {
                    let wrapped = if forward { 0.0 } else { length };
                    (wrapped, wrapped)
                };
                frame.ordinal = frame
                    .ordinal
                    .checked_add(1)
                    .ok_or("execution ordinal overflow")?;
                state.set_timeline_time(next_time);
                let crossed = def.crossed_events(prev, next_time, forward, step.is_none());
                let mut values = HostValues::new();
                sample_timeline_outputs(def, next_time, forward, &mut values);
                frame.latest_outputs = values.clone();
                frame.effects.insert(
                    node.id.clone(),
                    EffectResult {
                        ordinal: frame.ordinal,
                        values,
                    },
                );
                frame.continue_with(
                    Continuation::TimelineWait {
                        node: node.clone(),
                        node_idx,
                        generation,
                        sample_at,
                        phase: step.map_or(0, |step| step.next_phase),
                    },
                    &self.budget,
                )?;
                if !crossed.is_empty() {
                    frame.continue_with(
                        Continuation::TimelineEvents {
                            node: node.clone(),
                            pins: crossed,
                            next: 0,
                        },
                        &self.budget,
                    )?;
                }
                frame.route(&node, "update");
                let (frame_id, graph, ordinal) = (frame.id, frame.graph_id, frame.ordinal);
                if self.trace_enabled() {
                    let cursor = self.make_debug_cursor(
                        frame_id,
                        graph,
                        &node.id,
                        ordinal,
                        crate::DebugPhase::AfterEffect,
                    );
                    self.record_debug_trace(&cursor);
                }
            }
            None => {
                let Some(Reverse(path)) = frame.delayed_paths.pop() else {
                    return Ok(false);
                };
                let has_sample = matches!(path.route, DelayRoute::Timeline { .. });
                match path.route {
                    DelayRoute::Completed => {
                        let graph = frame.graph.clone();
                        frame.route(&graph.nodes[&path.node], "completed");
                    }
                    DelayRoute::Timeline {
                        node_idx,
                        generation,
                        step,
                    } => {
                        let state =
                            match host.flow_state(&self.scope, frame.graph_id, &path.node)? {
                                Some(state) => state,
                                None => frame.flow_states.entry(node_idx).or_default(),
                            };
                        if !state.timeline_playing || state.timeline_generation != generation {
                            return Ok(true);
                        }
                        frame.continue_with(
                            Continuation::TimelineAdvance {
                                node: frame.layout.indexed[node_idx].node.clone(),
                                node_idx,
                                generation,
                                sample_at: path.deadline,
                                step: Some(step),
                            },
                            &self.budget,
                        )?;
                    }
                }
                let now = host.active_time().unwrap_or(frame.delay_clock);
                let duration = path.deadline.saturating_sub(now);
                frame.delay_clock = path.deadline;
                self.last_source = self
                    .prepared
                    .source_location(frame.graph_id, &path.node)
                    .cloned();
                let call = EffectCallId {
                    invocation: self.scope.invocation,
                    frame: frame.id,
                    node: path.node,
                    ordinal: path.ordinal,
                };
                if duration.is_zero() {
                    // A shared deadline or a late wake-up needs no additional timer.
                    if !has_sample {
                        self.record_debug_wait(&call);
                    }
                } else {
                    self.suspended_node = Some(call.node.clone());
                    self.deferred_wait_ordinal = Some(call.ordinal);
                    self.suspended_outputs.clear();
                    self.state = InvocationState::Suspended(Suspension::Delay(duration));
                    if has_sample {
                        // The publication already traced this visit before the other ready paths ran.
                        self.capture_debug_wait_pause(host, &call)?;
                    } else {
                        self.capture_debug_wait(host, &call)?;
                    }
                }
            }
        }
        Ok(true)
    }
}

fn sample_timeline_outputs(
    def: &blueprint_definition::TimelineDefinition,
    time: f64,
    forward: bool,
    values: &mut HostValues,
) {
    values.insert(
        "direction".into(),
        Value::Name(if forward { "Forward" } else { "Backward" }.into()),
    );
    for track in &def.tracks {
        match &track.kind {
            blueprint_definition::TimelineTrackKind::Float { keys } => {
                let v = blueprint_definition::sample_float_keys(keys, time);
                values.insert(track.id.clone(), Value::Float(v));
            }
            blueprint_definition::TimelineTrackKind::Vector { x, y, z } => {
                let v = [
                    blueprint_definition::sample_float_keys(x, time),
                    blueprint_definition::sample_float_keys(y, time),
                    blueprint_definition::sample_float_keys(z, time),
                ];
                values.insert(track.id.clone(), Value::Vector(v));
            }
            blueprint_definition::TimelineTrackKind::Color { r, g, b, a } => {
                let v = [
                    blueprint_definition::sample_float_keys(r, time) as f32,
                    blueprint_definition::sample_float_keys(g, time) as f32,
                    blueprint_definition::sample_float_keys(b, time) as f32,
                    blueprint_definition::sample_float_keys(a, time) as f32,
                ];
                values.insert(track.id.clone(), Value::Color(v));
            }
            blueprint_definition::TimelineTrackKind::Event { .. } => {}
        }
    }
}

fn stateful_output<'a>(
    flow: &'a FlowControl,
    state: &mut FlowNodeState,
    input: FlowInput,
    eval: &Evaluation,
    invocation: InvocationId,
    values: &mut HostValues,
) -> Result<&'a str, String> {
    let next = match flow {
        FlowControl::DoN => {
            let pass = if input == FlowInput::Reset {
                state.count = 0;
                false
            } else if state.count < eval.flow_int("n")? {
                state.count += 1;
                true
            } else {
                false
            };
            values.insert("counter".into(), Value::Int(state.count));
            if pass { "exit" } else { "" }
        }
        FlowControl::DoOnce => {
            if input == FlowInput::Reset {
                state.flag = Some(false);
                ""
            } else {
                let closed = state.flag.replace(true).unwrap_or_else(|| eval.flow_flag("start_closed"));
                if closed { "" } else { "completed" }
            }
        }
        FlowControl::FlipFlop => {
            let a = !state.flag.unwrap_or(false);
            state.flag = Some(a);
            values.insert("is_a".into(), Value::Bool(a));
            if a { "a" } else { "b" }
        }
        FlowControl::Gate => {
            let closed = state.flag.get_or_insert_with(|| eval.flow_flag("start_closed"));
            match input {
                FlowInput::Open => *closed = false,
                FlowInput::Close => *closed = true,
                FlowInput::Toggle => *closed = !*closed,
                _ => {}
            }
            if input == FlowInput::Main && !*closed { "exit" } else { "" }
        }
        FlowControl::MultiGate { outputs } => {
            if input == FlowInput::Reset {
                *state = Default::default();
                ""
            } else {
                let mut seed = DefaultHasher::new();
                (invocation, eval.ordinal, &eval.node.id).hash(&mut seed);
                multi_gate(
                    state,
                    outputs,
                    eval.flow_int("start_index")?,
                    eval.flow_flag("is_random"),
                    eval.flow_flag("loop"),
                    seed.finish(),
                )
            }
        }
        _ => unreachable!(),
    };
    Ok(next)
}

fn multi_gate<'a>(
    state: &mut FlowNodeState,
    outputs: &'a [String],
    start: i64,
    random: bool,
    looping: bool,
    seed: u64,
) -> &'a str {
    if outputs.is_empty() {
        return "";
    }
    if state.count as usize >= outputs.len() {
        if !looping {
            return "";
        }
        *state = Default::default();
    }
    let free = |index: usize| state.used[index / 64] & (1 << (index % 64)) == 0;
    let start = usize::try_from(start).ok().filter(|i| *i < outputs.len());
    let next = if state.count == 0 && start.is_some() {
        start
    } else if random {
        let remaining = outputs.len() - state.count as usize;
        (0..outputs.len()).filter(|&i| free(i)).nth((seed % remaining as u64) as usize)
    } else {
        (0..outputs.len()).map(|delta| (state.cursor + delta) % outputs.len()).find(|&i| free(i))
    };
    let Some(index) = next else {
        return "";
    };
    state.used[index / 64] |= 1 << (index % 64);
    state.cursor = (index + 1) % outputs.len();
    state.count += 1;
    &outputs[index]
}
