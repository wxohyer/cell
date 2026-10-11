//! Resumable frames and heap evaluation stack over the existing node semantics.
mod collections;
use crate::execution::{RunBudget, value_bytes};
use crate::program::*;
use crate::{ExecutionContext, Executor, Graph, Node, NodeId, NodeKind, Value, ValueType};
use blueprint_definition::{FunctionPurity, GraphId, PortId};
use cell_id::IdGeneratorExt;
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

#[derive(Clone)]
struct Evaluation {
    node: Node,
    pin: String,
    keys: Vec<String>,
    index: usize,
    inputs: HashMap<String, Value>,
    waiting: Option<String>,
    flow: bool,
    loop_remaining: Option<i64>,
    loop_last: Value,
    ordinal: u64,
}
impl Evaluation {
    fn new(node: Node, pin: String, flow: bool, ordinal: u64) -> Self {
        let mut keys: Vec<_> = node.input_types.keys().cloned().collect();
        keys.sort();
        if matches!(node.kind, NodeKind::Conditional) {
            keys = vec!["condition".into()];
        }
        if matches!(node.kind, NodeKind::Loop) {
            keys = vec!["count".into()];
        }
        Self {
            node,
            pin,
            keys,
            index: 0,
            inputs: HashMap::new(),
            waiting: None,
            flow,
            loop_remaining: None,
            loop_last: Value::None,
            ordinal,
        }
    }
}
struct EffectResult {
    ordinal: u64,
    values: HostValues,
}
struct IterationState {
    evaluation: Evaluation,
    array: Arc<crate::TypedArrayValue>,
    body: EntryKey,
    index: usize,
}
struct Frame {
    id: FrameId,
    graph_id: GraphId,
    graph: Arc<Graph>,
    entry: CompiledEntry,
    entry_key: Option<EntryKey>,
    function: bool,
    next: Option<NodeId>,
    data_entry: bool,
    eval: Vec<Evaluation>,
    result: Option<Value>,
    effects: HashMap<NodeId, EffectResult>,
    cache: HashMap<(NodeId, String), Value>,
    context: ExecutionContext,
    ordinal: u64,
    return_evaluation: Option<Evaluation>,
    last_value: Value,
    latest_outputs: HostValues,
    iteration: Option<IterationState>,
    iteration_return: bool,
    locals: BTreeMap<blueprint_definition::LocalVariableId, Value>,
    local_epoch: u64,
}
impl Frame {
    fn new(
        entry_key: Option<EntryKey>,
        graph_id: GraphId,
        graph: Arc<Graph>,
        entry: CompiledEntry,
        function: bool,
        args: NamedValues,
        budget: RunBudget,
        _return_to: Option<NodeId>,
        local_declarations: Option<
            &BTreeMap<blueprint_definition::LocalVariableId, crate::CompiledLocalVariable>,
        >,
    ) -> Result<Self, String> {
        let mut context = ExecutionContext::new();
        context.route_runtime_messages = true;
        context.budget = budget;
        if args
            .keys()
            .any(|id| !entry.inputs.iter().any(|p| &p.id == id))
        {
            return Err("invocation received an undeclared input port".into());
        }
        for port in &entry.inputs {
            let value = args
                .get(&port.id)
                .ok_or_else(|| format!("missing invocation port {}", port.id))?;
            let value = cast(value.clone(), port.ty)?;
            context.budget.retain(
                value_bytes(&value)
                    .saturating_mul(3)
                    .saturating_add(port.name.len())
                    .saturating_add(64),
            )?;
            context.inputs.insert(port.id.to_string(), value.clone());
            context.inputs.insert(port.name.clone(), value.clone());
            context.event_inbox.insert(port.name.clone(), value);
        }
        let mut locals = BTreeMap::new();
        if let Some(declarations) = local_declarations {
            for (id, local) in declarations {
                context.budget.retain(
                    value_bytes(&local.default)
                        .saturating_add(local.name.len())
                        .saturating_add(32),
                )?;
                locals.insert(*id, local.default.clone());
            }
        }
        let node = graph
            .nodes
            .get(&entry.node)
            .ok_or_else(|| "compiled entry node is missing".to_owned())?;
        let data_entry =
            !node.kind.has_execution_input() && !matches!(node.kind, NodeKind::BeginPlay);
        Ok(Self {
            id: cell_id::SystemIdGenerator.generate(),
            graph_id,
            graph,
            entry: entry.clone(),
            entry_key,
            function,
            next: Some(entry.node.clone()),
            data_entry,
            eval: Vec::new(),
            result: None,
            effects: HashMap::new(),
            cache: HashMap::new(),
            context,
            ordinal: 0,
            return_evaluation: None,
            last_value: Value::None,
            latest_outputs: HostValues::new(),
            iteration: None,
            iteration_return: false,
            locals,
            local_epoch: 0,
        })
    }
}
fn cast(value: Value, ty: ValueType) -> Result<Value, String> {
    if ty.can_cast_from(value.value_type()) {
        value
            .cast_to(ty)
            .ok_or_else(|| "runtime value conversion is incompatible".into())
    } else {
        Err(format!(
            "runtime value type {:?} is not {ty:?}",
            value.value_type()
        ))
    }
}
fn validate_value(value: &Value, limit: usize) -> Result<(), String> {
    if value_bytes(value) > limit {
        return Err("execution value size budget exhausted".into());
    }
    match value {
        Value::Float(v) if !v.is_finite() => Err("runtime number is not finite".into()),
        Value::Color(v) if v.iter().any(|v| !v.is_finite()) => {
            Err("runtime color is not finite".into())
        }
        Value::Vector(v) if v.iter().any(|v| !v.is_finite()) => {
            Err("runtime vector is not finite".into())
        }
        _ => Ok(()),
    }
}

pub struct ProgramInvocation {
    program: Arc<CompiledProgram>,
    scope: InvocationScope,
    limits: ExecutionLimits,
    budget: RunBudget,
    frames: Vec<Frame>,
    state: InvocationState,
    host_epoch: Option<u64>,
    suspended_node: Option<NodeId>,
    suspended_outputs: BTreeMap<String, ValueType>,
    suspended_host_outputs: Option<Vec<HostParameter>>,
    last_source: Option<SourceLocation>,
    synchronous: bool,
    emitted_messages: usize,
    debug: Option<crate::debug::InvocationDebug>,
}
impl ProgramInvocation {
    pub fn new(
        program: Arc<CompiledProgram>,
        entry: EntryKey,
        scope: InvocationScope,
        args: NamedValues,
        limits: ExecutionLimits,
    ) -> Result<Self, String> {
        scope.validate()?;
        program.validate()?;
        if limits.steps == 0
            || limits.steps > 100_000
            || limits.depth == 0
            || limits.depth > 64
            || limits.retained_bytes > 16 * 1024 * 1024
            || limits.value_bytes > 1024 * 1024
        {
            return Err("execution limits exceed the supported invocation bounds".into());
        }
        for graph in program.graphs.values() {
            graph.validate()?;
        }
        for spec in &program.required_specs {
            spec.validate()?;
        }
        let compiled = program
            .entries
            .get(&entry)
            .ok_or_else(|| "program entry is undeclared".to_owned())?
            .clone();
        let graph = program
            .graphs
            .get(&compiled.graph)
            .ok_or_else(|| "entry graph is missing".to_owned())?
            .clone();
        let budget = RunBudget::with_limits(limits);
        for value in args.values() {
            validate_value(value, limits.value_bytes)?;
            if matches!(value.value_type(), ValueType::Typed(_)) {
                crate::validate_typed_value(
                    &program.types,
                    value.value_type(),
                    value,
                    crate::ValueVisitLimits {
                        bytes: limits.value_bytes,
                        ..Default::default()
                    },
                )?;
            }
            budget.retain(value_bytes(value))?;
        }
        let local_declarations = program.locals.get(&compiled.graph);
        let frame = Frame::new(
            Some(entry),
            compiled.graph,
            graph,
            compiled,
            matches!(entry, EntryKey::Function(_)),
            args,
            budget.clone(),
            None,
            local_declarations,
        )?;
        Ok(Self {
            program,
            scope,
            limits,
            budget,
            frames: vec![frame],
            state: InvocationState::Ready,
            host_epoch: None,
            suspended_node: None,
            suspended_outputs: BTreeMap::new(),
            suspended_host_outputs: None,
            last_source: None,
            synchronous: false,
            emitted_messages: 0,
            debug: None,
        })
    }
    /// Lifecycle segments forbid explicit yielding, waits and task calls. The
    /// mode follows all child frames and does not statically reject unused graph branches.
    pub fn new_synchronous(
        program: Arc<CompiledProgram>,
        entry: EntryKey,
        scope: InvocationScope,
        args: NamedValues,
        limits: ExecutionLimits,
    ) -> Result<Self, String> {
        let mut invocation = Self::new(program, entry, scope, args, limits)?;
        invocation.synchronous = true;
        Ok(invocation)
    }

    pub fn validate_debug_policy(&self, policy: &crate::DebugPolicy) -> Result<(), String> {
        self.debug_policy_growth(policy).map(|_| ())
    }
    pub fn debug_policy_growth(&self, policy: &crate::DebugPolicy) -> Result<usize, String> {
        if self.synchronous {
            return Err("synchronous lifecycle/function cannot acquire debug pause".into());
        }
        self.program.validate_debug_policy(policy)?;
        // Account for the declaration and hash table conservatively. Retain a
        // high-water charge so toggling the same capacity does not spend it again.
        let size = std::mem::size_of::<crate::debug::InvocationDebug>().saturating_add(
            policy
                .breakpoints
                .len()
                .saturating_mul(std::mem::size_of::<SourceLocation>() * 4 + 32),
        );
        let previous = self.debug.as_ref().map_or(0, |debug| debug.policy_charge);
        let growth = size.saturating_sub(previous);
        if growth > self.budget.remaining_bytes() {
            return Err("debug policy exceeds invocation memory budget".into());
        }
        Ok(growth)
    }
    pub fn set_debug_policy(&mut self, policy: crate::DebugPolicy) -> Result<(), String> {
        let growth = self.debug_policy_growth(&policy)?;
        let bound = self.program.bind_debug_policy(&policy)?;
        self.budget.retain(growth)?;
        if let Some(debug) = &mut self.debug {
            debug.policy = policy;
            debug.bound = bound;
            debug.policy_charge += growth;
            return Ok(());
        }
        let request = policy
            .stop_on_entry
            .then_some(crate::DebugCommand::PauseNext);
        let request_granularity = request.map(|_| policy.granularity);
        self.debug = Some(crate::debug::InvocationDebug {
            policy,
            generation: 0,
            request,
            request_granularity,
            origin: None,
            origin_cursor: None,
            bound,
            policy_charge: growth,
            breakpoint_visits: Default::default(),
            skip: None,
            progress: false,
            candidate: None,
            pause: None,
            install: None,
        });
        Ok(())
    }
    pub fn debug_request_pause(&mut self) -> Result<(), String> {
        if self.synchronous || self.is_terminal() {
            return Err("invocation cannot acquire debug pause".into());
        }
        if self.debug.is_none() {
            self.set_debug_policy(Default::default())?;
        }
        if matches!(self.state, InvocationState::Suspended(_)) {
            let frame = self
                .frames
                .last()
                .ok_or("waiting invocation frame missing")?;
            let node = self
                .suspended_node
                .as_deref()
                .ok_or("waiting invocation source missing")?;
            let cursor = self.make_debug_cursor(
                frame.id,
                frame.graph_id,
                node,
                frame.ordinal,
                crate::DebugPhase::AfterEffect,
            );
            let debug = self.debug.as_mut().unwrap();
            debug.generation = debug
                .generation
                .checked_add(1)
                .ok_or("debug generation exhausted")?;
            let pause = crate::DebugPause {
                generation: debug.generation,
                reason: crate::DebugPauseReason::Requested,
                cursor,
            };
            debug.pause = Some(pause);
            debug.request = None;
            debug.request_granularity = None;
            return Ok(());
        }
        let debug = self.debug.as_mut().unwrap();
        debug.origin_cursor = None;
        debug.request = Some(crate::DebugCommand::PauseNext);
        debug.request_granularity = Some(debug.policy.granularity);
        Ok(())
    }
    pub fn debug_pause(&self) -> Option<&crate::DebugPause> {
        self.debug.as_ref().and_then(|debug| debug.pause.as_ref())
    }
    pub fn debug_install_identity(&self) -> Option<&crate::DebugInstallIdentity> {
        self.debug.as_ref().and_then(|debug| debug.install.as_ref())
    }
    pub fn debug_resume(
        &mut self,
        expected_pause: u64,
        command: crate::DebugCommand,
    ) -> Result<(), String> {
        self.debug_resume_request(expected_pause, command, None)
    }
    /// Resume with a mode belonging only to this request. This does not replace
    /// the breakpoint policy or change the default for later debugger clients.
    pub fn debug_resume_with_granularity(
        &mut self,
        expected_pause: u64,
        command: crate::DebugCommand,
        granularity: crate::DebugGranularity,
    ) -> Result<(), String> {
        self.debug_resume_request(expected_pause, command, Some(granularity))
    }
    fn debug_resume_request(
        &mut self,
        expected_pause: u64,
        command: crate::DebugCommand,
        granularity: Option<crate::DebugGranularity>,
    ) -> Result<(), String> {
        if self.is_terminal() {
            return Err("debug invocation retired".into());
        }
        let debug = self.debug.as_mut().ok_or("debugging is not enabled")?;
        let pause = debug
            .pause
            .as_ref()
            .ok_or("invocation has no debug pause lease")?;
        if pause.generation != expected_pause {
            return Err("debug pause generation changed".into());
        }
        if command == crate::DebugCommand::Cancel {
            return Err("debug cancel must go through Runtime cancellation host".into());
        }
        if debug.install.is_some() {
            return Err("debug effect is awaiting exact installation acknowledgement".into());
        }
        let cursor = pause.cursor.clone();
        debug.generation = debug
            .generation
            .checked_add(1)
            .ok_or("debug generation exhausted")?;
        debug.skip = Some(cursor.clone());
        debug.candidate = None;
        debug.progress = false;
        debug.origin = Some((cursor.frame, self.frames.len()));
        debug.origin_cursor = Some(cursor.clone());
        debug.request = Some(command);
        debug.request_granularity = Some(granularity.unwrap_or(debug.policy.granularity));
        debug.install = None;
        debug.pause = None;
        if matches!(self.state, InvocationState::DebugPaused(_)) {
            self.state = InvocationState::Ready;
        }
        Ok(())
    }
    pub fn debug_ack_install(
        &mut self,
        identity: &crate::DebugInstallIdentity,
    ) -> Result<(), String> {
        let debug = self.debug.as_mut().ok_or("debugging is not enabled")?;
        if debug.install.as_ref() != Some(identity) || identity.scope != self.scope {
            return Err("debug install acknowledgement has stale or foreign effect".into());
        }
        debug.install = None;
        Ok(())
    }
    fn validate_debug_install(
        &self,
        identity: &crate::DebugInstallIdentity,
        call: &EffectCallId,
    ) -> Result<(), String> {
        if identity.scope != self.scope
            || identity.call != *call
            || identity
                .ticket
                .is_some_and(|ticket| ticket.instance != self.scope.instance)
        {
            return Err("debug install identity differs from executed effect".into());
        }
        Ok(())
    }
    fn capture_debug_wait(&mut self, host: &dyn Host, call: &EffectCallId) -> Result<(), String> {
        if self.debug.as_ref().is_none_or(|debug| {
            !matches!(
                debug.request,
                Some(
                    crate::DebugCommand::PauseNext
                        | crate::DebugCommand::StepInto
                        | crate::DebugCommand::StepOver
                        | crate::DebugCommand::StepOut
                )
            )
        }) {
            return Ok(());
        }
        let identity = host.debug_install_identity(&self.scope, call)?;
        if let Some(identity) = &identity {
            self.validate_debug_install(identity, call)?;
        }
        self.debug_request_pause()?;
        let debug = self.debug.as_mut().unwrap();
        debug.install = identity;
        if debug.install.is_some() {
            if let Some(pause) = &mut debug.pause {
                pause.cursor.phase = crate::DebugPhase::AwaitInstall;
                pause.reason = crate::DebugPauseReason::HostBoundary;
            }
        }
        Ok(())
    }
    fn make_debug_cursor(
        &self,
        frame: FrameId,
        graph: GraphId,
        node: &str,
        ordinal: u64,
        phase: crate::DebugPhase,
    ) -> crate::DebugCursor {
        let source = self
            .program
            .sources
            .nodes
            .get(&(graph, node.to_owned()))
            .cloned()
            .unwrap_or(SourceLocation {
                owner: self.program.owner,
                graph,
                node: None,
                pin: None,
                port: None,
            });
        crate::DebugCursor {
            scope: self.scope,
            frame,
            source,
            runtime_node: node.to_owned(),
            ordinal,
            phase,
        }
    }
    fn debug_before(&mut self) -> Result<bool, String> {
        if self.debug.is_none() || self.synchronous {
            return Ok(false);
        }
        let Some(frame) = self.frames.last() else {
            return Ok(false);
        };
        let candidate = if frame.eval.is_empty() {
            frame.next.as_ref().map(|node| {
                self.make_debug_cursor(
                    frame.id,
                    frame.graph_id,
                    node,
                    frame.ordinal.saturating_add(1),
                    crate::DebugPhase::BeforeNode,
                )
            })
        } else {
            let top = frame.eval.last().unwrap();
            if top.index >= top.keys.len() && top.waiting.is_none() {
                Some(self.make_debug_cursor(
                    frame.id,
                    frame.graph_id,
                    &top.node.id,
                    top.ordinal,
                    if top.node.kind.is_effect() {
                        crate::DebugPhase::BeforeEffect
                    } else {
                        crate::DebugPhase::BeforeNode
                    },
                ))
            } else {
                None
            }
        };
        match candidate {
            Some(cursor) => self.debug_checkpoint(cursor, false),
            None => Ok(false),
        }
    }
    fn debug_checkpoint(
        &mut self,
        cursor: crate::DebugCursor,
        after: bool,
    ) -> Result<bool, String> {
        let kind = self
            .program
            .sources
            .debug_sources
            .get(&(cursor.source.graph, cursor.runtime_node.clone()))
            .copied()
            .unwrap_or(if cursor.source.pin.is_some() {
                crate::DebugSourceKind::GeneratedDefault
            } else {
                crate::DebugSourceKind::Authored
            });
        if kind != crate::DebugSourceKind::Authored {
            return Ok(false);
        }
        let depth = self.frames.len();
        let Some(debug) = &mut self.debug else {
            return Ok(false);
        };
        if debug.candidate.as_ref() == Some(&cursor) {
            return Ok(false);
        }
        debug.candidate = Some(cursor.clone());
        if debug.skip.as_ref() == Some(&cursor) {
            debug.skip = None;
            return Ok(false);
        }
        let visit = cursor
            .source
            .node
            .map(|node| (cursor.frame, cursor.source.graph, node));
        let breakpoint = cursor.phase == crate::DebugPhase::BeforeNode
            && debug.bound.contains(&cursor.source)
            && visit.is_some_and(|key| debug.breakpoint_visits.get(&key) != Some(&cursor.ordinal));
        let same_visit = debug.origin_cursor.as_ref().is_some_and(|origin| {
            origin.frame == cursor.frame
                && origin.runtime_node == cursor.runtime_node
                && origin.ordinal == cursor.ordinal
        });
        let origin_pending = debug.origin_cursor.as_ref().is_some_and(|origin| {
            self.frames
                .iter()
                .find(|frame| frame.id == origin.frame)
                .is_some_and(|frame| {
                    frame.eval.iter().any(|eval| {
                        eval.node.id == origin.runtime_node && eval.ordinal == origin.ordinal
                    })
                })
        });
        let node_boundary = !same_visit
            && match cursor.phase {
                crate::DebugPhase::BeforeNode
                | crate::DebugPhase::BeforeEffect
                | crate::DebugPhase::CallEnter
                | crate::DebugPhase::CallReturn => true,
                crate::DebugPhase::AfterEffect | crate::DebugPhase::AwaitInstall => false,
            };
        let requested = if debug.request_granularity == Some(crate::DebugGranularity::Node) {
            match debug.request {
                Some(crate::DebugCommand::PauseNext | crate::DebugCommand::StepInto) => {
                    node_boundary
                }
                Some(crate::DebugCommand::StepOver) => {
                    node_boundary
                        && !origin_pending
                        && debug.origin.is_some_and(|(_, target)| depth <= target)
                }
                Some(crate::DebugCommand::StepOut) => {
                    node_boundary && debug.origin.is_some_and(|(_, target)| depth < target)
                }
                _ => false,
            }
        } else {
            match debug.request {
                Some(crate::DebugCommand::PauseNext) => true,
                Some(crate::DebugCommand::StepInto) => true,
                Some(crate::DebugCommand::StepOver) => {
                    debug.origin.is_some_and(|(frame, target)| {
                        depth <= target
                            && (cursor.frame != frame
                                || after
                                || cursor.phase == crate::DebugPhase::BeforeNode
                                    && self
                                        .frames
                                        .last()
                                        .is_some_and(|frame| frame.eval.is_empty()))
                    })
                }
                Some(crate::DebugCommand::StepOut) => {
                    debug.origin.is_some_and(|(_, target)| depth < target)
                }
                _ => false,
            }
        };
        let install_boundary = debug.install.is_some()
            && matches!(
                debug.request,
                Some(
                    crate::DebugCommand::PauseNext
                        | crate::DebugCommand::StepInto
                        | crate::DebugCommand::StepOver
                        | crate::DebugCommand::StepOut
                )
            );
        if !breakpoint && !requested && !install_boundary {
            return Ok(false);
        }
        if breakpoint {
            let key = visit.unwrap();
            if !debug.breakpoint_visits.contains_key(&key) {
                self.budget.retain(std::mem::size_of_val(&key) + 64)?;
            }
            debug.breakpoint_visits.insert(key, cursor.ordinal);
        }
        debug.generation = debug
            .generation
            .checked_add(1)
            .ok_or("debug generation exhausted")?;
        let pause = crate::DebugPause {
            generation: debug.generation,
            reason: if breakpoint {
                crate::DebugPauseReason::Breakpoint
            } else if debug.install.is_some() {
                crate::DebugPauseReason::HostBoundary
            } else if debug.request == Some(crate::DebugCommand::PauseNext) {
                crate::DebugPauseReason::Requested
            } else {
                crate::DebugPauseReason::Step
            },
            cursor,
        };
        self.last_source = Some(pause.cursor.source.clone());
        debug.request = None;
        debug.request_granularity = None;
        debug.pause = Some(pause.clone());
        self.state = InvocationState::DebugPaused(pause);
        Ok(true)
    }
    pub fn debug_snapshot(
        &self,
        expected_pause: u64,
        limits: crate::DebugSnapshotLimits,
    ) -> Result<crate::InvocationDebugSnapshot, String> {
        if self.is_terminal() {
            return Err("debug invocation retired".into());
        }
        let pause = self
            .debug_pause()
            .filter(|pause| pause.generation == expected_pause)
            .ok_or("debug pause generation changed")?
            .clone();
        if limits.frames == 0
            || limits.frames > 64
            || limits.values == 0
            || limits.values > 4096
            || limits.bytes == 0
            || limits.bytes > 1024 * 1024
        {
            return Err("debug snapshot limits invalid".into());
        }
        let base =
            std::mem::size_of::<crate::InvocationDebugSnapshot>() + pause.cursor.runtime_node.len();
        if limits.bytes < base {
            return Err("debug snapshot header exceeds byte budget".into());
        }
        let mut bytes = base;
        let mut count = 0usize;
        let mut truncated = false;
        let mut frames = Vec::new();
        for frame in self.frames.iter().rev().take(limits.frames) {
            if bytes.saturating_add(std::mem::size_of::<crate::DebugFrameSnapshot>()) > limits.bytes
            {
                truncated = true;
                break;
            }
            bytes += std::mem::size_of::<crate::DebugFrameSnapshot>();
            let mut frame_truncated = false;
            let mut row = |name: String,
                           port: Option<PortId>,
                           ty: ValueType,
                           value: Option<&Value>|
             -> Option<crate::DebugValueSnapshot> {
                let base = name
                    .len()
                    .saturating_add(std::mem::size_of::<crate::DebugValueSnapshot>());
                if count >= limits.values || bytes.saturating_add(base) > limits.bytes {
                    frame_truncated = true;
                    return None;
                }
                count += 1;
                bytes += base;
                let size = value.map_or(0, value_bytes);
                let omit = bytes.saturating_add(size) > limits.bytes;
                if omit {
                    frame_truncated = true;
                } else {
                    bytes += size;
                }
                Some(crate::DebugValueSnapshot {
                    name,
                    port,
                    ty,
                    value: (!omit).then(|| value.cloned()).flatten(),
                    truncated: omit,
                })
            };
            let arguments = frame
                .entry
                .inputs
                .iter()
                .filter_map(|port| {
                    row(
                        port.name.clone(),
                        Some(port.id),
                        port.ty,
                        frame.context.inputs.get(&port.id.to_string()),
                    )
                })
                .collect();
            let locals = self
                .program
                .locals
                .get(&frame.graph_id)
                .into_iter()
                .flat_map(|locals| locals.values())
                .filter_map(|local| {
                    row(
                        local.name.clone(),
                        None,
                        local.data_type,
                        frame.locals.get(&local.id),
                    )
                    .map(|value| crate::DebugLocalSnapshot {
                        id: local.id,
                        name: value.name,
                        ty: value.ty,
                        value: value.value,
                        truncated: value.truncated,
                    })
                })
                .collect();
            let outputs = frame
                .entry
                .outputs
                .iter()
                .filter_map(|port| {
                    row(
                        port.name.clone(),
                        Some(port.id),
                        port.ty,
                        frame
                            .context
                            .outputs
                            .get(&port.id.to_string())
                            .or_else(|| frame.context.outputs.get(&port.name)),
                    )
                })
                .collect();
            let mut temporaries = Vec::new();
            if let Some(eval) = frame.eval.last() {
                let mut inputs = eval.inputs.iter().collect::<Vec<_>>();
                inputs.sort_by_key(|(key, _)| *key);
                for (name, value) in inputs {
                    if let Some(value) = row(name.clone(), None, value.value_type(), Some(value)) {
                        temporaries.push(value);
                    } else {
                        break;
                    }
                }
            }
            if frame.id == pause.cursor.frame {
                if let Some(effect) = frame.effects.get(&pause.cursor.runtime_node) {
                    let mut outputs = effect.values.iter().collect::<Vec<_>>();
                    outputs.sort_by_key(|(name, _)| *name);
                    for (name, value) in outputs {
                        if let Some(value) = row(
                            format!("output.{name}"),
                            None,
                            value.value_type(),
                            Some(value),
                        ) {
                            temporaries.push(value);
                        } else {
                            break;
                        }
                    }
                }
            }
            frames.push(crate::DebugFrameSnapshot {
                frame: frame.id,
                graph: frame.graph_id,
                entry: frame.entry_key,
                source: frame.next.as_ref().and_then(|node| {
                    self.program
                        .sources
                        .nodes
                        .get(&(frame.graph_id, node.clone()))
                        .cloned()
                }),
                arguments,
                locals,
                local_epoch: frame.local_epoch,
                outputs,
                temporaries,
                truncated: frame_truncated,
            });
            truncated |= frame_truncated;
        }
        truncated |= self.frames.len() > limits.frames;
        Ok(crate::InvocationDebugSnapshot {
            scope: self.scope,
            pause,
            definition_source: self.program.definition_source,
            frames,
            steps_used: self.steps_used(),
            charged_bytes: self.retained_bytes(),
            truncated,
        })
    }
    pub fn scope(&self) -> InvocationScope {
        self.scope
    }
    pub fn state(&self) -> &InvocationState {
        &self.state
    }
    pub fn is_terminal(&self) -> bool {
        matches!(
            self.state,
            InvocationState::Completed(_)
                | InvocationState::Cancelled
                | InvocationState::Faulted(_)
        )
    }
    pub fn source_location(&self) -> Option<SourceLocation> {
        self.last_source.clone()
    }
    pub fn cancel(&mut self, host: &mut dyn Host) {
        if let InvocationState::Suspended(Suspension::HostTask { ticket }) = self.state {
            host.cancel_task(&self.scope, ticket);
        }
        self.budget.cancel();
        self.state = InvocationState::Cancelled;
        self.frames.clear();
        if let Some(debug) = &mut self.debug {
            debug.pause = None;
            debug.install = None;
            debug.request = None;
            debug.request_granularity = None;
        }
    }
    fn invalidate(&mut self) {
        for frame in &mut self.frames {
            frame.cache.clear();
        }
    }
    pub fn resume(&mut self, payload: ResumePayload) -> Result<(), String> {
        let values = match (&self.state, payload) {
            (InvocationState::Suspended(Suspension::Delay(_)), ResumePayload::DelayElapsed) => {
                HostValues::new()
            }
            (
                InvocationState::Suspended(Suspension::WaitEvent { event, target }),
                ResumePayload::Event {
                    event: actual,
                    target: scope,
                    values,
                },
            ) if *event == actual && *target == scope => {
                let schema = self
                    .program
                    .event_schemas
                    .get(event)
                    .ok_or("wait event signature is missing")?;
                if values
                    .keys()
                    .any(|id| !schema.iter().any(|port| port.id == *id))
                {
                    return Err("event resume contains an undeclared port".into());
                }
                let mut output = HostValues::new();
                for port in schema {
                    let value = values
                        .get(&port.id)
                        .ok_or("event resume is missing a declared port")?;
                    output.insert(port.id.to_string(), cast(value.clone(), port.ty)?);
                    output.insert(port.name.clone(), cast(value.clone(), port.ty)?);
                }
                output
            }
            (
                InvocationState::Suspended(Suspension::HostTask { ticket }),
                ResumePayload::HostTask {
                    ticket: actual,
                    result,
                },
            ) if *ticket == actual => {
                let values = result?;
                if self
                    .suspended_node
                    .as_ref()
                    .and_then(|id| self.frames.last().and_then(|f| f.graph.nodes.get(id)))
                    .is_some_and(|n| matches!(n.kind, NodeKind::PublicCall { .. }))
                {
                    for value in values.values() {
                        validate_public_value(value)?;
                    }
                }
                validate_parameters(
                    &values,
                    self.suspended_host_outputs
                        .as_deref()
                        .ok_or("frozen host result schema is missing")?,
                    self.limits.value_bytes,
                )
                .map_err(|error| {
                    self.host_parameter_error(
                        error,
                        self.suspended_node.as_ref().and_then(|id| {
                            self.frames
                                .last()
                                .and_then(|frame| frame.graph.nodes.get(id))
                        }),
                        "result",
                    )
                })?;
                values
            }
            _ => {
                return Err("resume does not match the suspended invocation and generation".into());
            }
        };
        for value in values.values() {
            validate_value(value, self.limits.value_bytes)?;
            if matches!(value.value_type(), ValueType::Typed(_)) {
                crate::validate_typed_value(
                    &self.program.types,
                    value.value_type(),
                    value,
                    crate::ValueVisitLimits {
                        bytes: self.limits.value_bytes,
                        ..Default::default()
                    },
                )?;
            }
            self.budget.retain(value_bytes(value))?;
        }
        if let Some(node) = self.suspended_node.take() {
            let frame = self.frames.last_mut().ok_or("suspended frame is missing")?;
            let mut checked = HostValues::new();
            for (pin, ty) in &self.suspended_outputs {
                checked.insert(
                    pin.clone(),
                    cast(
                        values
                            .get(pin)
                            .ok_or("resume result is missing a declared output")?
                            .clone(),
                        *ty,
                    )?,
                );
            }
            frame.last_value = checked.values().next().cloned().unwrap_or(Value::None);
            frame.latest_outputs = checked.clone();
            frame.effects.insert(
                node,
                EffectResult {
                    ordinal: frame.ordinal,
                    values: checked,
                },
            );
        }
        self.suspended_outputs.clear();
        self.suspended_host_outputs = None;
        self.invalidate();
        self.host_epoch = None;
        self.state = InvocationState::Ready;
        Ok(())
    }
    pub fn step(&mut self, host: &mut dyn Host, slice_steps: u32) -> StepResult {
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
        if host.safe_point_required() && self.debug.is_none() {
            self.state = InvocationState::Yielded;
            return StepResult {
                state: self.state.clone(),
                steps_consumed: 0,
            };
        }
        if slice_steps == 0 {
            self.state = InvocationState::Yielded;
            return StepResult {
                state: self.state.clone(),
                steps_consumed: 0,
            };
        }
        let epoch = host.state_epoch(&self.scope);
        if self.host_epoch != Some(epoch) {
            self.invalidate();
            // A data-demand call is provisional. Restart its caller's demand, including
            // already-read arguments, rather than returning a mixture of state epochs.
            let pending_pure = self.frames.iter().position(|frame| {
                frame.return_evaluation.as_ref().is_some_and(|evaluation| {
                    matches!(
                        evaluation.node.kind,
                        NodeKind::CallFunction {
                            purity: FunctionPurity::Pure,
                            ..
                        }
                    )
                })
            });
            let restart = pending_pure.and_then(|index| {
                let evaluation = self.frames[index].return_evaluation.clone();
                self.frames.truncate(index);
                evaluation
            });
            // A yielded pure/input evaluation is not a committed effect. Its already-read
            // stateful dependencies must be refreshed when the model epoch changed.
            if let Some(frame) = self.frames.last_mut() {
                if let Some(root) = frame.eval.first().cloned().or(restart) {
                    frame.eval.clear();
                    frame.result = None;
                    frame.eval.push(Evaluation::new(
                        root.node,
                        root.pin,
                        root.flow,
                        root.ordinal,
                    ));
                }
            }
            self.host_epoch = Some(epoch);
        }
        self.state = InvocationState::Ready;
        let mut consumed = 0;
        while consumed < slice_steps
            && !self.is_terminal()
            && !matches!(
                self.state,
                InvocationState::Suspended(_)
                    | InvocationState::Yielded
                    | InvocationState::DebugPaused(_)
            )
        {
            consumed += 1;
            if let Err(error) = self.budget.step() {
                self.state = if error.contains("cancelled") {
                    InvocationState::Cancelled
                } else {
                    InvocationState::Faulted(error)
                };
                break;
            }
            if let Err(error) = self.tick(host) {
                self.state = InvocationState::Faulted(error);
                break;
            }
        }
        if matches!(self.state, InvocationState::Ready) {
            self.state = InvocationState::Yielded;
        }
        StepResult {
            state: self.state.clone(),
            steps_consumed: consumed,
        }
    }
    fn tick(&mut self, host: &mut dyn Host) -> Result<(), String> {
        if self.debug_before()? {
            return Ok(());
        }
        if self
            .frames
            .last()
            .is_some_and(|frame| frame.iteration.is_some())
        {
            return self.advance_iteration();
        }
        let Some(frame) = self.frames.last_mut() else {
            return Err("invocation has no frame".into());
        };
        if frame.eval.is_empty() {
            if let Some(id) = frame.next.take() {
                // State-reading data (including pure user calls) is shared only within
                // this demand phase, never across subsequent execution-flow visits.
                frame.cache.clear();
                let source = frame
                    .graph
                    .nodes
                    .get(&id)
                    .ok_or("execution node is missing")?;
                self.last_source = self
                    .program
                    .sources
                    .nodes
                    .get(&(frame.graph_id, id.clone()))
                    .cloned();
                if self.synchronous && requires_asynchronous_execution(&source.kind) {
                    return Err(
                        "synchronous lifecycle forbids yielding, waiting or task calls".into(),
                    );
                }
                self.budget.retain(node_bytes(source))?;
                let node = source.clone();
                frame.ordinal = frame
                    .ordinal
                    .checked_add(1)
                    .ok_or("execution ordinal overflow")?;
                let pin = node
                    .outputs
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "out".into());
                frame
                    .eval
                    .push(Evaluation::new(node, pin, true, frame.ordinal));
                return Ok(());
            }
            return self.complete_frame();
        }
        // An upstream evaluation is delivered to its waiting parent without recursion.
        if let Some(value) = frame.result.take() {
            let top = frame.eval.last_mut().unwrap();
            let input = top
                .waiting
                .take()
                .ok_or("evaluation result has no consumer")?;
            let value = cast(value, top.node.input_type(&input))?;
            self.budget
                .retain(value_bytes(&value).saturating_add(input.len()))?;
            top.inputs.insert(input, value);
            top.index += 1;
            return Ok(());
        }
        let top = frame.eval.last_mut().unwrap();
        if self.synchronous && requires_asynchronous_execution(&top.node.kind) {
            self.last_source = self
                .program
                .sources
                .nodes
                .get(&(frame.graph_id, top.node.id.clone()))
                .cloned();
            return Err("synchronous lifecycle forbids yielding, waiting or task calls".into());
        }
        if matches!(top.node.kind, NodeKind::Conditional) && top.index == 1 && top.keys.len() == 1 {
            let condition = cast(top.inputs["condition"].clone(), ValueType::Bool)?;
            top.keys.push(
                if condition == Value::Bool(true) {
                    "true"
                } else {
                    "false"
                }
                .into(),
            );
        }
        if matches!(top.node.kind, NodeKind::Loop) && top.index == 1 && top.loop_remaining.is_none()
        {
            let count = cast(top.inputs["count"].clone(), ValueType::Int)?
                .as_i64()
                .ok_or("invalid loop count")?;
            top.loop_remaining = Some(count.max(0));
            if count > 0 {
                top.keys.push("body".into());
            }
        }
        if top.index < top.keys.len() {
            let pin = top.keys[top.index].clone();
            self.last_source = self
                .program
                .sources
                .pins
                .get(&(frame.graph_id, top.node.id.clone(), pin.clone()))
                .cloned()
                .or_else(|| {
                    self.program
                        .sources
                        .nodes
                        .get(&(frame.graph_id, top.node.id.clone()))
                        .cloned()
                });
            let expected = top.node.input_type(&pin);
            let Some((source, output)) = top.node.inputs.get(&pin).cloned() else {
                if expected == ValueType::Any {
                    top.inputs.insert(pin, Value::None);
                    top.index += 1;
                    return Ok(());
                }
                return Err(format!(
                    "required input {}.{pin} is unconnected",
                    top.node.id
                ));
            };
            if let Some(values) = frame.effects.get(&source) {
                if values.ordinal > frame.ordinal {
                    return Err("effect result comes from a future execution ordinal".into());
                }
                let value = values
                    .values
                    .get(&output)
                    .ok_or("flow result output is missing")?
                    .clone();
                top.inputs.insert(pin, cast(value, expected)?);
                top.index += 1;
                return Ok(());
            }
            if let Some(value) = frame.cache.get(&(source.clone(), output.clone())) {
                top.inputs.insert(pin, cast(value.clone(), expected)?);
                top.index += 1;
                return Ok(());
            }
            let definition = frame
                .graph
                .nodes
                .get(&source)
                .ok_or("input source is missing")?;
            self.budget.retain(node_bytes(definition))?;
            let upstream = definition.clone();
            if upstream.kind.is_effect() {
                return Err(format!(
                    "effect {source} must execute through flow before its data output is read"
                ));
            }
            if frame.eval.iter().any(|value| value.node.id == source) {
                return Err("data evaluation cycle".into());
            }
            let top = frame.eval.last_mut().unwrap();
            top.waiting = Some(pin);
            frame.ordinal = frame
                .ordinal
                .checked_add(1)
                .ok_or("execution ordinal overflow")?;
            frame
                .eval
                .push(Evaluation::new(upstream, output, false, frame.ordinal));
            return Ok(());
        }
        if let Some(remaining) = top.loop_remaining {
            if remaining > 0 {
                top.loop_last = top.inputs.get("body").cloned().unwrap_or(Value::None);
                top.loop_remaining = Some(remaining - 1);
                if remaining > 1 {
                    top.inputs.remove("body");
                    top.index = 1;
                    frame.cache.clear();
                    return Ok(());
                }
            }
        }
        let evaluation = frame.eval.pop().unwrap();
        self.execute_evaluation(evaluation, host)
    }
    fn execute_evaluation(
        &mut self,
        evaluation: Evaluation,
        host: &mut dyn Host,
    ) -> Result<(), String> {
        let index = self.frames.len() - 1;
        let node = &evaluation.node;
        let pure_context = self.frames.iter().any(|frame| matches!(frame.entry_key,
            Some(EntryKey::Function(id)) if self.program.function_purity(id) == FunctionPurity::Pure));
        if pure_context
            && (node.kind.has_external_effect()
                || node.kind.can_suspend()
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
                        body: EntryKey::Task(_),
                        ..
                    }
                )
                || matches!(node.kind, NodeKind::ForEach { body: EntryKey::Function(id), .. }
                if self.program.function_purity(id) != FunctionPurity::Pure))
        {
            return Err(
                "pure function cannot produce external effects, suspend or call impure code".into(),
            );
        }
        self.last_source = self
            .program
            .sources
            .nodes
            .get(&(self.frames[index].graph_id, node.id.clone()))
            .cloned();
        let call = EffectCallId {
            invocation: self.scope.invocation,
            frame: self.frames[index].id,
            node: node.id.clone(),
            ordinal: evaluation.ordinal,
        };
        let mut values = HostValues::new();
        let mut next = "then";
        let mut changed = false;
        let mut output_precharged = false;
        match &node.kind {
            NodeKind::ArrayMake { .. }
            | NodeKind::ArrayGet { .. }
            | NodeKind::ArraySet { .. }
            | NodeKind::StructMake { .. }
            | NodeKind::StructGet { .. }
            | NodeKind::StructSet { .. }
            | NodeKind::EnumConst { .. }
            | NodeKind::EnumIs { .. } => {
                let result = self.compute_collection(node, &evaluation.inputs)?;
                let cost = crate::visit_value(&result, Default::default(), |_| Ok(()))?;
                for _ in 0..cost.nodes {
                    self.budget.step()?;
                }
                values.insert("out".into(), result);
            }
            NodeKind::ForEach { ty, body } => {
                let Value::Array(array) = evaluation
                    .inputs
                    .get("array")
                    .ok_or("ForEach array missing")?
                else {
                    return Err("ForEach expects typed array".into());
                };
                if array.ty() != *ty {
                    return Err("ForEach array exact type differs".into());
                }
                if self.frames[index].function && matches!(body, EntryKey::Task(_)) {
                    return Err("function cannot iterate a suspending task body".into());
                }
                self.budget
                    .retain(value_bytes(&Value::Array(array.clone())))?;
                self.frames[index].iteration = Some(IterationState {
                    array: array.clone(),
                    body: *body,
                    index: 0,
                    evaluation,
                });
                return Ok(());
            }

            NodeKind::BeginPlay => {}
            NodeKind::Branch => {
                next = if cast(evaluation.inputs["condition"].clone(), ValueType::Bool)?
                    == Value::Bool(true)
                {
                    "true"
                } else {
                    "false"
                }
            }
            NodeKind::Delay => {
                if self.frames[index].function {
                    return Err("function cannot suspend on Delay".into());
                }
                let duration = crate::execution::checked_duration(
                    evaluation.inputs["duration"]
                        .as_f64()
                        .ok_or("Delay expects numeric duration")?,
                )?;
                self.frames[index].next = node.execution_outputs.get("completed").cloned();
                if !duration.is_zero() {
                    self.state = InvocationState::Suspended(Suspension::Delay(duration));
                    self.suspended_node = Some(node.id.clone());
                    self.suspended_outputs.clear();
                    self.capture_debug_wait(host, &call)?;
                    return Ok(());
                }
                next = "completed";
            }
            NodeKind::GetLocal { variable, ty } => {
                let value = self.frames[index]
                    .locals
                    .get(variable)
                    .ok_or("local is outside current frame graph")?
                    .clone();
                values.insert("out".into(), cast(value, *ty)?);
            }
            NodeKind::SetLocal { variable, ty } => {
                let value = cast(evaluation.inputs["value"].clone(), *ty)?;
                if !self.frames[index].locals.contains_key(variable) {
                    return Err("local is outside current frame graph".into());
                }
                if matches!(ty, ValueType::Typed(_)) {
                    crate::validate_typed_value(
                        &self.program.types,
                        *ty,
                        &value,
                        Default::default(),
                    )?;
                }
                host.validate_local_value(&self.scope, &value)?;
                self.budget.retain(value_bytes(&value))?;
                let epoch = self.frames[index]
                    .local_epoch
                    .checked_add(1)
                    .ok_or("frame local epoch exhausted")?;
                self.frames[index].locals.insert(*variable, value.clone());
                self.frames[index].local_epoch = epoch;
                self.frames[index].cache.clear();
                values.insert("out".into(), value);
            }
            NodeKind::GetVariable { variable, ty } => {
                values.insert(
                    "out".into(),
                    cast(host.variable_get(&self.scope, *variable)?, *ty)?,
                );
            }
            NodeKind::SetVariable { variable, ty } => {
                let value = cast(evaluation.inputs["value"].clone(), *ty)?;
                host.variable_set(&self.scope, *variable, value.clone())?;
                values.insert("out".into(), value);
                changed = true;
            }
            NodeKind::SelfValue => {
                values.insert("out".into(), host.self_value(&self.scope)?);
            }
            NodeKind::OwnerValue => {
                values.insert("out".into(), host.owner_value(&self.scope)?);
            }
            NodeKind::GetBinding { binding, ty } => {
                values.insert(
                    "out".into(),
                    cast(host.binding_get(&self.scope, *binding)?, *ty)?,
                );
            }
            NodeKind::GetPublicProperty { import, port, ty } => {
                let target = public_target(&evaluation.inputs)?;
                let value = host.get_public_property(&self.scope, &call, *import, target)?;
                validate_public_value(&value)?;
                values.insert(port.to_string(), cast(value, *ty)?);
            }
            NodeKind::SubscribePublicSignal { import, event } => {
                if self.frames[index].function {
                    return Err("synchronous function cannot subscribe across owners".into());
                }
                host.subscribe_public_signal(
                    &self.scope,
                    &call,
                    *import,
                    public_target(&evaluation.inputs)?,
                    *event,
                )?;
                changed = true;
            }
            NodeKind::PublicCall {
                import,
                inputs: _,
                outputs,
            } => {
                if self.frames[index].function {
                    return Err("synchronous function cannot invoke another owner".into());
                }
                let target = public_target(&evaluation.inputs)?;
                let mut args = NamedValues::new();
                for (name, value) in &evaluation.inputs {
                    if name != "target" {
                        validate_public_value(value)?;
                        args.insert(
                            name.parse()
                                .map_err(|_| "public port must have a stable PortId")?,
                            value.clone(),
                        );
                    }
                }
                host.invocation_retained_bytes(&self.scope, self.retained_bytes());
                let ticket = host.begin_public_call(&self.scope, &call, *import, target, args)?;
                if ticket.instance != self.scope.instance {
                    return Err("public call returned a foreign caller ticket".into());
                }
                self.frames[index].next = node.execution_outputs.get("completed").cloned();
                self.suspended_node = Some(node.id.clone());
                self.suspended_outputs = outputs.clone();
                self.suspended_host_outputs = Some(
                    outputs
                        .iter()
                        .map(|(name, ty)| HostParameter {
                            name: name.clone(),
                            ty: *ty,
                            object_kind: None,
                        })
                        .collect(),
                );
                self.state = InvocationState::Suspended(Suspension::HostTask { ticket });
                self.capture_debug_wait(host, &call)?;
                return Ok(());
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
                let expected = if matches!(node.kind, NodeKind::HostQuery { .. }) {
                    HostOperationKind::Query
                } else if matches!(node.kind, NodeKind::HostTask { .. }) {
                    HostOperationKind::Task
                } else {
                    HostOperationKind::Command
                };
                let spec = host
                    .operation_spec(*operation)
                    .ok_or("host operation is not registered")?;
                spec.validate()?;
                if spec.kind != expected || !self.program.required_specs.contains(&spec) {
                    return Err(
                        "host operation is not declared with the frozen version and call mode"
                            .into(),
                    );
                }
                if spec.inputs.len() != inputs.len()
                    || spec.outputs.len() != outputs.len()
                    || spec
                        .inputs
                        .iter()
                        .any(|p| inputs.get(&p.name) != Some(&p.ty))
                    || spec
                        .outputs
                        .iter()
                        .any(|p| outputs.get(&p.name) != Some(&p.ty))
                {
                    return Err("compiled host node signature differs from the catalog".into());
                }
                let args: HostValues = evaluation.inputs.clone().into_iter().collect();
                validate_parameters(&args, &spec.inputs, self.limits.value_bytes)
                    .map_err(|error| self.host_parameter_error(error, Some(node), "arguments"))?;
                if expected == HostOperationKind::Task {
                    if self.frames[index].function {
                        return Err("function cannot suspend on HostTask".into());
                    }
                    host.invocation_retained_bytes(&self.scope, self.retained_bytes());
                    let ticket = host.begin_task(&self.scope, &call, *operation, args)?;
                    if ticket.instance != self.scope.instance {
                        return Err("host task returned a foreign generation or owner".into());
                    }
                    self.frames[index].next = node.execution_outputs.get("completed").cloned();
                    self.suspended_node = Some(node.id.clone());
                    self.suspended_outputs = outputs.clone();
                    self.suspended_host_outputs = Some(spec.outputs.clone());
                    self.state = InvocationState::Suspended(Suspension::HostTask { ticket });
                    self.capture_debug_wait(host, &call)?;
                    return Ok(());
                }
                values = if expected == HostOperationKind::Query {
                    host.query(&self.scope, &call, *operation, args)?
                } else {
                    changed = true;
                    host.command(&self.scope, &call, *operation, args)?
                };
                validate_parameters(&values, &spec.outputs, self.limits.value_bytes)
                    .map_err(|error| self.host_parameter_error(error, Some(node), "result"))?;
            }
            NodeKind::WaitEvent { event, outputs } => {
                if self.frames[index].function {
                    return Err("function cannot suspend on WaitEvent".into());
                }
                if !self.program.event_schemas.contains_key(event) {
                    return Err("wait event is undeclared".into());
                }
                let target = event_target(&evaluation.inputs, self.scope.instance)?;
                if target != self.scope.instance && !self.program.public_events.contains(event) {
                    return Err("cross-instance wait requires a public event interface".into());
                }
                self.frames[index].next = node.execution_outputs.get("completed").cloned();
                self.suspended_node = Some(node.id.clone());
                self.suspended_outputs = outputs.clone();
                self.state = InvocationState::Suspended(Suspension::WaitEvent {
                    event: *event,
                    target,
                });
                self.capture_debug_wait(host, &call)?;
                return Ok(());
            }
            NodeKind::EmitEvent { event, .. } => {
                let schema = self
                    .program
                    .event_schemas
                    .get(event)
                    .ok_or("emitted event is undeclared")?;
                let mut args = NamedValues::new();
                for port in schema {
                    let value = evaluation
                        .inputs
                        .get(&port.id.to_string())
                        .or_else(|| evaluation.inputs.get(&port.name))
                        .ok_or("emitted event argument is missing")?;
                    args.insert(port.id, cast(value.clone(), port.ty)?);
                }
                let target = event_target(&evaluation.inputs, self.scope.instance)?;
                if target != self.scope.instance && !self.program.public_events.contains(event) {
                    return Err("cross-instance emit requires a public event interface".into());
                }
                host.emit_event(
                    &self.scope,
                    &call,
                    *event,
                    event_target(&evaluation.inputs, self.scope.instance)?,
                    args,
                )?;
                changed = true;
            }
            NodeKind::Yield => self.state = InvocationState::Yielded,
            NodeKind::CallFunction { export, .. } | NodeKind::CallTask { export, .. } => {
                let entry = if matches!(node.kind, NodeKind::CallFunction { .. }) {
                    EntryKey::Function(*export)
                } else {
                    if self.frames[index].function {
                        return Err("function cannot call a suspending task".into());
                    }
                    EntryKey::Task(*export)
                };
                let compiled = self
                    .program
                    .entries
                    .get(&entry)
                    .ok_or("called entry is undeclared")?
                    .clone();
                let mut args = NamedValues::new();
                for port in &compiled.inputs {
                    args.insert(
                        port.id,
                        cast(
                            evaluation
                                .inputs
                                .get(&port.id.to_string())
                                .or_else(|| evaluation.inputs.get(&port.name))
                                .ok_or("called argument is missing")?
                                .clone(),
                            port.ty,
                        )?,
                    );
                }
                let graph = self
                    .program
                    .graphs
                    .get(&compiled.graph)
                    .ok_or("called graph is missing")?
                    .clone();
                if self.frames.len() >= self.limits.depth {
                    return Err("execution call depth exhausted".into());
                }
                let local_declarations = self.program.locals.get(&compiled.graph);
                let mut child = Frame::new(
                    Some(entry),
                    compiled.graph,
                    graph,
                    compiled,
                    matches!(entry, EntryKey::Function(_)) || self.frames[index].function,
                    args,
                    self.budget.clone(),
                    Some(node.id.clone()),
                    local_declarations,
                )?;
                child.return_evaluation = Some(evaluation);
                self.frames.push(child);
                return Ok(());
            }
            NodeKind::SubGraph {
                graph,
                entry,
                output_pin,
                output_ty,
                input_map,
            } => {
                if self.frames.len() >= self.limits.depth {
                    return Err("execution call depth exhausted".into());
                }
                graph.validate()?;
                let mut args = NamedValues::new();
                let mut ports = Vec::new();
                for (local, remote) in input_map {
                    let id: PortId = cell_id::SystemIdGenerator.generate();
                    args.insert(
                        id,
                        evaluation
                            .inputs
                            .get(local)
                            .ok_or("subgraph argument is missing")?
                            .clone(),
                    );
                    ports.push(EntryPort {
                        id,
                        name: remote.clone(),
                        ty: ValueType::Any,
                    });
                }
                let compiled = CompiledEntry {
                    graph: self.frames[index].graph_id,
                    node: entry.clone(),
                    inputs: ports,
                    outputs: vec![EntryPort {
                        id: cell_id::SystemIdGenerator.generate(),
                        name: output_pin.clone(),
                        ty: *output_ty,
                    }],
                };
                let local_declarations = self.program.locals.get(&compiled.graph);
                let mut child = Frame::new(
                    None,
                    compiled.graph,
                    graph.clone(),
                    compiled,
                    self.frames[index].function,
                    args,
                    self.budget.clone(),
                    Some(node.id.clone()),
                    local_declarations,
                )?;
                child.return_evaluation = Some(evaluation);
                self.frames.push(child);
                return Ok(());
            }
            NodeKind::Return { outputs } => {
                for (pin, ty) in outputs {
                    self.frames[index].context.outputs.insert(
                        pin.clone(),
                        cast(
                            evaluation
                                .inputs
                                .get(pin)
                                .ok_or("return output is missing")?
                                .clone(),
                            *ty,
                        )?,
                    );
                }
                self.frames[index].next = None;
                return self.complete_frame();
            }
            NodeKind::Loop => {
                values.insert(evaluation.pin.clone(), evaluation.loop_last.clone());
            }
            _ => {
                let frame = &mut self.frames[index];
                self.budget.retain(
                    evaluation
                        .inputs
                        .iter()
                        .map(|(key, value)| key.len().saturating_add(value_bytes(value)))
                        .sum(),
                )?;
                let value = Executor::compute_resolved(
                    &frame.graph,
                    node,
                    &mut frame.context,
                    evaluation.inputs.clone(),
                )?;
                let screens = std::mem::take(&mut frame.context.screen_messages);
                let consoles = std::mem::take(&mut frame.context.console_messages);
                let source = self.last_source.clone().unwrap_or(SourceLocation {
                    owner: self.program.owner,
                    graph: frame.graph_id,
                    node: None,
                    pin: None,
                    port: None,
                });
                let mut messages = Vec::with_capacity(screens.len() + consoles.len());
                for message in screens {
                    messages.push(RuntimeMessage {
                        scope: self.scope,
                        call: call.clone(),
                        source: source.clone(),
                        channel: RuntimeMessageChannel::Screen,
                        text: message.text,
                        color: message.color,
                        duration: message.duration,
                        key: message.key,
                    });
                }
                for text in consoles {
                    messages.push(RuntimeMessage {
                        scope: self.scope,
                        call: call.clone(),
                        source: source.clone(),
                        channel: RuntimeMessageChannel::Console,
                        text,
                        color: [1.; 4],
                        duration: std::time::Duration::ZERO,
                        key: None,
                    });
                }
                if !messages.is_empty() {
                    if messages.len() > 2
                        || self.emitted_messages.saturating_add(messages.len()) > 4096
                    {
                        return Err("runtime message count budget exhausted".into());
                    }
                    for message in &messages {
                        message.validate()?;
                    }
                    // Reserve the returned data before publishing a visible effect.
                    validate_value(&value, self.limits.value_bytes)?;
                    self.budget
                        .retain(value_bytes(&value).saturating_add(node.id.len()))?;
                    output_precharged = true;
                    host.invocation_retained_bytes(&self.scope, self.retained_bytes());
                    let count = messages.len();
                    host.publish_messages(&self.scope, &call, messages)?;
                    self.emitted_messages += count;
                }
                let pin = node
                    .outputs
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "out".into());
                values.insert(pin, value);
            }
        }
        for value in values.values() {
            validate_value(value, self.limits.value_bytes)?;
            if matches!(value.value_type(), ValueType::Typed(_)) {
                crate::validate_typed_value(
                    &self.program.types,
                    value.value_type(),
                    value,
                    crate::ValueVisitLimits {
                        bytes: self.limits.value_bytes,
                        ..Default::default()
                    },
                )?;
            }
            if !output_precharged {
                self.budget
                    .retain(value_bytes(value).saturating_add(node.id.len()))?;
            }
        }
        if changed {
            self.invalidate();
            self.host_epoch = Some(host.state_epoch(&self.scope));
        }
        let host_boundary =
            matches!(node.kind, NodeKind::HostCommand { .. }) && host.safe_point_required();
        let debug_after = if node.kind.is_effect() {
            Some((
                self.frames[index].id,
                self.frames[index].graph_id,
                node.id.clone(),
                evaluation.ordinal,
            ))
        } else {
            None
        };
        self.finish_evaluation(evaluation, values, next)?;
        if let Some((frame, graph, node, ordinal)) = debug_after {
            let install = if self.debug.is_some() {
                host.debug_install_identity(&self.scope, &call)?
            } else {
                None
            };
            if let Some(identity) = &install {
                self.validate_debug_install(identity, &call)?;
            }
            if let Some(debug) = &mut self.debug {
                debug.install = install.clone();
            }
            let phase = if install.is_some() {
                crate::DebugPhase::AwaitInstall
            } else {
                crate::DebugPhase::AfterEffect
            };
            let cursor = self.make_debug_cursor(frame, graph, &node, ordinal, phase);
            self.debug_checkpoint(cursor, true)?;
        }
        if host_boundary && matches!(self.state, InvocationState::Ready) {
            self.state = InvocationState::Yielded;
        }
        Ok(())
    }
    fn finish_evaluation(
        &mut self,
        evaluation: Evaluation,
        values: HostValues,
        next: &str,
    ) -> Result<(), String> {
        let frame = self
            .frames
            .last_mut()
            .ok_or("evaluation frame is missing")?;
        let value = values.get(&evaluation.pin).cloned().unwrap_or(Value::None);
        frame.last_value = value.clone();
        if evaluation.flow {
            if !frame.data_entry {
                frame.latest_outputs = values.clone();
                frame.effects.insert(
                    evaluation.node.id.clone(),
                    EffectResult {
                        ordinal: evaluation.ordinal,
                        values,
                    },
                );
                frame.next = evaluation.node.execution_outputs.get(next).cloned();
            } else {
                frame.context.outputs.extend(values);
                frame
                    .context
                    .outputs
                    .entry(evaluation.pin.clone())
                    .or_insert(value);
                frame.next = None;
            }
        } else {
            for (pin, value) in values {
                frame.cache.insert((evaluation.node.id.clone(), pin), value);
            }
            frame.result = Some(value);
        }
        Ok(())
    }
    fn complete_frame(&mut self) -> Result<(), String> {
        let frame = self.frames.pop().ok_or("completed frame is missing")?;
        if let Some(debug) = &mut self.debug {
            debug
                .breakpoint_visits
                .retain(|(id, _, _), _| *id != frame.id);
        }
        let mut output = NamedValues::new();
        let mut values = HostValues::new();
        for port in &frame.entry.outputs {
            let value = frame
                .context
                .outputs
                .get(&port.id.to_string())
                .or_else(|| frame.context.outputs.get(&port.name))
                .or_else(|| frame.latest_outputs.get(&port.id.to_string()))
                .or_else(|| frame.latest_outputs.get(&port.name))
                .cloned()
                .or_else(|| (frame.entry.outputs.len() == 1).then(|| frame.last_value.clone()))
                .ok_or("entry did not produce a declared output")?;
            let value = cast(value, port.ty)?;
            validate_value(&value, self.limits.value_bytes)?;
            output.insert(port.id, value.clone());
            values.insert(port.id.to_string(), value.clone());
            values.insert(port.name.clone(), value);
        }
        if frame.iteration_return {
            let parent = self.frames.last_mut().ok_or("ForEach parent missing")?;
            let iteration = parent
                .iteration
                .as_mut()
                .ok_or("ForEach continuation missing")?;
            iteration.index = iteration
                .index
                .checked_add(1)
                .ok_or("ForEach index overflow")?;
            let (id, graph, node, ordinal) = (
                parent.id,
                parent.graph_id,
                iteration.evaluation.node.id.clone(),
                iteration.evaluation.ordinal,
            );
            let cursor =
                self.make_debug_cursor(id, graph, &node, ordinal, crate::DebugPhase::CallReturn);
            self.debug_checkpoint(cursor, false)?;
            return Ok(());
        }
        if let Some(evaluation) = frame.return_evaluation {
            let cursor_info = self.frames.last().map(|parent| {
                (
                    parent.id,
                    parent.graph_id,
                    evaluation.node.id.clone(),
                    evaluation.ordinal,
                )
            });
            let parent = self
                .frames
                .last_mut()
                .ok_or("call parent frame is missing")?;
            if evaluation.flow && evaluation.node.kind.is_effect() {
                parent.latest_outputs = values.clone();
                parent.effects.insert(
                    evaluation.node.id.clone(),
                    EffectResult {
                        ordinal: evaluation.ordinal,
                        values,
                    },
                );
                parent.next = evaluation
                    .node
                    .execution_outputs
                    .get(
                        if matches!(evaluation.node.kind, NodeKind::CallTask { .. }) {
                            "completed"
                        } else {
                            "then"
                        },
                    )
                    .cloned();
                self.invalidate();
            } else {
                // Preserve the requested pin and all sibling outputs from this one call.
                // finish_evaluation also handles a data-entry root without a waiting parent.
                for value in values.values() {
                    self.budget.retain(value_bytes(value))?;
                }
                self.finish_evaluation(evaluation, values, "then")?;
            }
            if let Some((id, graph, node, ordinal)) = cursor_info {
                let cursor = self.make_debug_cursor(
                    id,
                    graph,
                    &node,
                    ordinal,
                    crate::DebugPhase::CallReturn,
                );
                self.debug_checkpoint(cursor, false)?;
            }
        } else {
            self.state = InvocationState::Completed(output);
        }
        Ok(())
    }
    pub fn retained_bytes(&self) -> usize {
        self.limits
            .retained_bytes
            .saturating_sub(self.budget.remaining_bytes())
    }
    fn host_parameter_error(&self, error: String, node: Option<&Node>, direction: &str) -> String {
        if !error.starts_with("host object handle has the wrong declared category") {
            return error;
        }
        let Some(node) = node else {
            return error;
        };
        let operation = match node.kind {
            NodeKind::HostQuery { operation, .. }
            | NodeKind::HostCommand { operation, .. }
            | NodeKind::HostTask { operation, .. } => operation,
            _ => return error,
        };
        let mut message = format!(
            "{error}; operation={}; direction={direction}; runtime_node={}",
            operation.identifier(),
            node.id,
        );
        if let Some(author_node) = self.last_source.as_ref().and_then(|source| source.node) {
            message.push_str(&format!("; author_node={author_node}"));
        }
        message
    }
    pub fn steps_used(&self) -> u64 {
        self.limits
            .steps
            .saturating_sub(self.budget.remaining_steps() as u64)
    }
}
fn node_bytes(node: &Node) -> usize {
    node.id
        .len()
        .saturating_add(node.label.as_ref().map_or(0, String::len))
        .saturating_add(
            node.input_types
                .keys()
                .chain(node.output_types.keys())
                .map(String::len)
                .sum::<usize>(),
        )
        .saturating_add(
            node.inputs
                .iter()
                .map(|(pin, (node, output))| pin.len() + node.len() + output.len())
                .sum::<usize>(),
        )
        .saturating_add(match &node.kind {
            NodeKind::Const { value } => value_bytes(value),
            _ => std::mem::size_of::<Node>(),
        })
}
fn event_target(
    inputs: &HashMap<String, Value>,
    default: InstanceHandle,
) -> Result<InstanceHandle, String> {
    match inputs.get("target") {
        None => Ok(default),
        Some(Value::Handle(RuntimeHandle::Instance(target))) => Ok(*target),
        _ => Err("event target must be a typed live instance handle".into()),
    }
}
fn requires_asynchronous_execution(kind: &NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::Yield
            | NodeKind::Delay
            | NodeKind::WaitEvent { .. }
            | NodeKind::HostTask { .. }
            | NodeKind::CallTask { .. }
            | NodeKind::PublicCall { .. }
            | NodeKind::SubscribePublicSignal { .. }
    )
}

fn validate_parameters(
    values: &HostValues,
    schema: &[HostParameter],
    limit: usize,
) -> Result<(), String> {
    if values.len() != schema.len() {
        return Err("host result/arguments contain missing or undeclared parameters".into());
    }
    for port in schema {
        let value = values.get(&port.name).ok_or("host parameter is missing")?;
        validate_value(value, limit)?;
        cast(value.clone(), port.ty)?;
        if matches!(port.ty, ValueType::Handle) && !matches!(value, Value::Handle(_))
            || matches!(port.ty, ValueType::Resource) && !matches!(value, Value::Resource(_))
        {
            return Err(
                "host reference parameter requires a non-null typed handle/resource".into(),
            );
        }
        if let Some(kind) = port.object_kind {
            if !matches!(value,Value::Handle(RuntimeHandle::Object(object))if object.kind==kind) {
                let actual = match value {
                    Value::Handle(RuntimeHandle::Object(object)) => {
                        format!("Object({:?})", object.kind)
                    }
                    Value::Handle(RuntimeHandle::Owner(_)) => "Owner".into(),
                    Value::Handle(RuntimeHandle::Instance(_)) => "Instance".into(),
                    Value::Handle(RuntimeHandle::HostTask(_)) => "HostTask".into(),
                    Value::Handle(RuntimeHandle::PublicSlot(_)) => "PublicSlot".into(),
                    _ => format!("non-handle({:?})", value.value_type()),
                };
                return Err(format!(
                    "host object handle has the wrong declared category; parameter={}; expected=Object({kind:?}); actual={actual}",
                    port.name,
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "invocation_tests.rs"]
mod tests;

fn public_target(values: &HashMap<String, Value>) -> Result<RuntimeHandle, String> {
    match values.get("target") {
        Some(Value::Handle(handle @ (RuntimeHandle::Owner(_) | RuntimeHandle::Instance(_)))) => {
            Ok(*handle)
        }
        _ => Err("public target must be a typed Owner/Instance handle".into()),
    }
}
pub fn validate_public_value(value: &Value) -> Result<(), String> {
    crate::visit_value(value, Default::default(), |value| {
        if matches!(
            value,
            Value::Handle(RuntimeHandle::Object(_) | RuntimeHandle::HostTask(_))
                | Value::Resource(_)
                | Value::Object(_)
        ) {
            return Err("private runtime objects cannot cross public interfaces".into());
        }
        Ok(())
    })?;
    Ok(())
}
