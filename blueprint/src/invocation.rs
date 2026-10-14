//! Resumable frames and heap evaluation stack over the existing node semantics.
mod collections;
mod inspection;
use crate::prepared_program::{EntryDirectory, GraphLayout};
use crate::program::*;
use crate::run_support::{RunBudget, value_bytes};
use crate::value_compute::FrameValues;
use crate::{Graph, Node, NodeId, NodeKind, PreparedProgram, Value, ValueType};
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
    keys: Arc<[String]>,
    index: usize,
    inputs: HashMap<String, Value>,
    waiting: Option<String>,
    flow: bool,
    loop_remaining: Option<i64>,
    loop_last: Value,
    ordinal: u64,
    trace_phases: u8,
}
impl Evaluation {
    fn new(node: Node, pin: String, flow: bool, ordinal: u64, keys: Arc<[String]>) -> Self {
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
            trace_phases: 0,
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
    entry: Arc<CompiledEntry>,
    entry_key: Option<EntryKey>,
    function: bool,
    next: Option<NodeId>,
    data_entry: bool,
    eval: Vec<Evaluation>,
    result: Option<Value>,
    effects: HashMap<NodeId, EffectResult>,
    cache: HashMap<(NodeId, String), Value>,
    context: FrameValues,
    layout: Arc<GraphLayout>,
    parameters: Arc<EntryDirectory>,
    ordinal: u64,
    return_evaluation: Option<Evaluation>,
    last_value: Value,
    latest_outputs: HostValues,
    iteration: Option<IterationState>,
    iteration_return: bool,
    locals: BTreeMap<blueprint_definition::LocalVariableId, Value>,
    local_epoch: u64,
    trace_visit: Option<(u64, u8)>,
}
impl Frame {
    fn control_bytes() -> usize {
        4 * (std::mem::size_of::<Self>() + 64)
    }

    fn new(
        entry_key: Option<EntryKey>,
        graph: Arc<Graph>,
        entry: Arc<CompiledEntry>,
        function: bool,
        args: NamedValues,
        budget: RunBudget,
        prepared: &PreparedProgram,
    ) -> Result<Self, String> {
        // Covers this frame and Vec growth slack before any private allocation.
        budget.retain(
            Self::control_bytes()
                .checked_add(entry.node.len())
                .ok_or("execution retained data budget exhausted")?,
        )?;
        let mut context = FrameValues::default();
        let layout = prepared.graph_layout(&graph)?;
        let parameters = match entry_key {
            Some(key) => prepared.entry_directory(key)?,
            None => PreparedProgram::legacy_entry(entry.clone(), &budget)?,
        };
        if args.keys().any(|id| !parameters.input_ids.contains(id)) {
            return Err("invocation received an undeclared input port".into());
        }
        for (port, key) in entry.inputs.iter().zip(&parameters.input_keys) {
            let value = args
                .get(&port.id)
                .ok_or_else(|| format!("missing invocation port {}", port.id))?;
            let data = value_bytes(value)
                .checked_mul(3)
                .and_then(|bytes| bytes.checked_add(512))
                .ok_or("execution retained data budget exhausted")?;
            let text = port
                .name
                .len()
                .checked_mul(2)
                .and_then(|bytes| bytes.checked_add(key.len()))
                .ok_or("execution retained data budget exhausted")?;
            let rows = crate::run_support::private_rows_bytes::<(String, Value)>(3, text)?;
            budget.retain(
                data.checked_add(rows)
                    .ok_or("execution retained data budget exhausted")?,
            )?;
            let value = cast(value.clone(), port.ty.clone())?;
            context.inputs.insert(key.clone(), value.clone());
            context
                .named_inputs
                .insert(port.name.clone(), value.clone());
            context.event_inbox.insert(port.name.clone(), value);
        }
        let mut locals = BTreeMap::new();
        if let Some(declarations) = prepared.program().locals.get(&entry.graph) {
            for (id, local) in declarations {
                let rows = crate::run_support::private_rows_bytes::<(
                    blueprint_definition::LocalVariableId,
                    Value,
                )>(1, local.name.len())?;
                budget.retain(
                    rows.checked_add(value_bytes(&local.default))
                        .ok_or("execution retained data budget exhausted")?,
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
            graph_id: entry.graph,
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
            layout,
            parameters,
            ordinal: 0,
            return_evaluation: None,
            last_value: Value::None,
            latest_outputs: HostValues::new(),
            iteration: None,
            iteration_return: false,
            locals,
            local_epoch: 0,
            trace_visit: None,
        })
    }
}
fn cast(value: Value, ty: ValueType) -> Result<Value, String> {
    if ty.can_cast_from(&value.value_type()) {
        value
            .cast_to(&ty)
            .ok_or_else(|| "runtime value conversion is incompatible".into())
    } else {
        Err(format!(
            "runtime value type {:?} is not {ty:?}",
            value.value_type()
        ))
    }
}
fn validate_value(value: &Value, limit: usize) -> Result<(), String> {
    crate::run_support::check_bytes_lengths(value)?;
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
    prepared: Arc<PreparedProgram>,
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
    library_error: Option<crate::LibraryCallError>,
    suspended_library: Option<Arc<crate::CompiledLibraryCall>>,
    synchronous: bool,
    public_synchronous: bool,
    emitted_messages: usize,
    debug: Option<crate::debug::InvocationDebug>,
    capture: inspection::DebugCapture,
}
impl ProgramInvocation {
    fn body_control_bytes() -> usize {
        std::mem::size_of::<Self>() + 64 + RunBudget::control_allocation_bytes()
    }
    /// Minimum before private Budget Arc allocation; actual frames/args/locals
    /// are also precharged and remain cumulative after return or cancellation.
    pub fn base_control_bytes() -> usize {
        Self::body_control_bytes() + Frame::control_bytes()
    }

    pub fn new(
        program: Arc<CompiledProgram>,
        entry: EntryKey,
        scope: InvocationScope,
        args: NamedValues,
        limits: ExecutionLimits,
    ) -> Result<Self, String> {
        Self::new_prepared(
            PreparedProgram::prepare(program)?,
            entry,
            scope,
            args,
            limits,
        )
    }
    /// Start a private invocation over a shared immutable execution plan. Plan
    /// reservations belong to Runtime; this VM's budget accounts private state only.
    pub fn new_prepared(
        prepared: Arc<PreparedProgram>,
        entry: EntryKey,
        scope: InvocationScope,
        args: NamedValues,
        limits: ExecutionLimits,
    ) -> Result<Self, String> {
        let program = prepared.program().clone();
        scope.validate()?;
        if limits.steps == 0
            || limits.steps > 100_000
            || limits.depth == 0
            || limits.depth > 64
            || limits.retained_bytes > 16 * 1024 * 1024
            || limits.value_bytes > 1024 * 1024
        {
            return Err("execution limits exceed the supported invocation bounds".into());
        }
        let compiled = prepared.entry_directory(entry)?.entry.clone();
        let graph = program
            .graphs
            .get(&compiled.graph)
            .ok_or_else(|| "entry graph is missing".to_owned())?
            .clone();
        let minimum = Self::base_control_bytes()
            .checked_add(compiled.node.len())
            .ok_or("invocation private control budget exhausted")?;
        if limits.retained_bytes < minimum {
            return Err("invocation private control budget exhausted".into());
        }
        // Compare BEFORE RunBudget::with_limits allocates its three Arc cells.
        let budget = RunBudget::with_limits(limits);
        budget.retain(Self::body_control_bytes())?;
        for value in args.values() {
            validate_value(value, limits.value_bytes)?;
            // Invocation ingress is one logical delivery, separate from reference retention.
            budget.process_value(value)?;
            if matches!(value.value_type(), ValueType::Typed(_)) {
                crate::validate_typed_value(
                    &program.types,
                    &value.value_type(),
                    value,
                    crate::ValueVisitLimits {
                        bytes: limits.value_bytes,
                        ..Default::default()
                    },
                )?;
            }
            budget.retain(value_bytes(value))?;
        }
        let frame = Frame::new(
            Some(entry),
            graph,
            compiled,
            matches!(entry, EntryKey::Function(_)),
            args,
            budget.clone(),
            &prepared,
        )?;
        Ok(Self {
            program,
            prepared,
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
            library_error: None,
            suspended_library: None,
            synchronous: false,
            public_synchronous: false,
            emitted_messages: 0,
            debug: None,
            capture: Default::default(),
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
        Self::new_synchronous_prepared(
            PreparedProgram::prepare(program)?,
            entry,
            scope,
            args,
            limits,
        )
    }

    /// Public Function/Command segments retain the real VM's debug and CPU-slice
    /// continuation. Only Runtime-owned synchronous public calls may suspend them;
    /// explicit yields, waits, task calls and subscriptions remain forbidden.
    pub fn new_public_synchronous(
        program: Arc<CompiledProgram>,
        entry: EntryKey,
        scope: InvocationScope,
        args: NamedValues,
        limits: ExecutionLimits,
    ) -> Result<Self, String> {
        Self::new_public_synchronous_prepared(
            PreparedProgram::prepare(program)?,
            entry,
            scope,
            args,
            limits,
        )
    }

    pub fn new_synchronous_prepared(
        prepared: Arc<PreparedProgram>,
        entry: EntryKey,
        scope: InvocationScope,
        args: NamedValues,
        limits: ExecutionLimits,
    ) -> Result<Self, String> {
        let mut invocation = Self::new_prepared(prepared, entry, scope, args, limits)?;
        invocation.synchronous = true;
        Ok(invocation)
    }
    pub fn new_public_synchronous_prepared(
        prepared: Arc<PreparedProgram>,
        entry: EntryKey,
        scope: InvocationScope,
        args: NamedValues,
        limits: ExecutionLimits,
    ) -> Result<Self, String> {
        let mut invocation = Self::new_prepared(prepared, entry, scope, args, limits)?;
        invocation.public_synchronous = true;
        Ok(invocation)
    }
    pub fn prepared_program(&self) -> &Arc<PreparedProgram> {
        &self.prepared
    }

    pub fn validate_debug_policy(&self, policy: &crate::DebugPolicy) -> Result<(), String> {
        self.debug_policy_growth(policy).map(|_| ())
    }
    pub fn debug_policy_growth(&self, policy: &crate::DebugPolicy) -> Result<usize, String> {
        if self.synchronous {
            return Err("synchronous lifecycle/function cannot acquire debug pause".into());
        }
        self.prepared.validate_debug_policy(policy)?;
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
        let bound = self.prepared.bind_debug_policy(&policy)?;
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
    /// The accepted request follows synchronous public-call receipts unchanged.
    /// Reading it never creates a pause or advances the VM.
    pub fn debug_pending_command(&self) -> Option<crate::DebugCommand> {
        self.debug.as_ref().and_then(|debug| debug.request)
    }
    /// Runtime uses this for Continue across a synchronous call chain. Preserve
    /// any actual pause lease, suspension, ticket and accepted effect receipt.
    pub fn debug_clear_step_request(&mut self) {
        if let Some(debug) = &mut self.debug {
            debug.request = None;
            debug.request_granularity = None;
            debug.origin = None;
            debug.origin_cursor = None;
            debug.candidate = None;
            debug.progress = false;
        }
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
    fn record_debug_wait(&mut self, call: &EffectCallId) {
        if self.trace_enabled()
            && let Some(frame) = self.frames.last()
        {
            let cursor = self.make_debug_cursor(
                frame.id,
                frame.graph_id,
                &call.node,
                call.ordinal,
                crate::DebugPhase::AfterEffect,
            );
            self.record_debug_trace(&cursor);
        }
    }
    fn capture_debug_wait(&mut self, host: &dyn Host, call: &EffectCallId) -> Result<(), String> {
        self.record_debug_wait(call);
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
        if debug.install.is_some()
            && let Some(pause) = &mut debug.pause
        {
            pause.cursor.phase = crate::DebugPhase::AwaitInstall;
            pause.reason = crate::DebugPauseReason::HostBoundary;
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
            .prepared
            .source_location(graph, node)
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
        if (self.debug.is_none() && !self.trace_enabled())
            || (self.synchronous && !self.trace_enabled())
        {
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
        self.record_debug_trace(&cursor);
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
        self.state = InvocationState::DebugPaused(Box::new(pause));
        Ok(true)
    }
    pub fn debug_snapshot(
        &self,
        expected_pause: u64,
        limits: crate::DebugSnapshotLimits,
    ) -> Result<crate::InvocationDebugSnapshot, String> {
        self.inspection_snapshot(expected_pause, limits)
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
    pub fn suspended_library_call(&self) -> Option<&crate::CompiledLibraryCall> {
        self.suspended_library.as_deref()
    }
    pub fn library_error(&self) -> Option<&crate::LibraryCallError> {
        self.library_error.as_ref()
    }
    fn record_library_error(
        &mut self,
        call: &crate::CompiledLibraryCall,
        error: crate::LibraryCallError,
    ) -> String {
        let error = error.attributed(call, self.last_source.clone());
        let message = error.to_string();
        self.library_error = Some(error);
        message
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
        let payload = if let ResumePayload::LibraryTask { ticket, result } = payload {
            if !matches!(self.state, InvocationState::Suspended(Suspension::HostTask { ticket: expected }) if expected == ticket)
            {
                return Err("library resume ticket does not match suspended invocation".into());
            }
            let call = self
                .suspended_library
                .clone()
                .ok_or("library result targets a non-library task")?;
            match result {
                Ok(values) => ResumePayload::HostTask {
                    ticket,
                    result: Ok(values),
                },
                Err(error) => return Err(self.record_library_error(&call, error)),
            }
        } else {
            payload
        };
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
                    output.insert(port.id.to_string(), cast(value.clone(), port.ty.clone())?);
                    output.insert(port.name.clone(), cast(value.clone(), port.ty.clone())?);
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
                let values = if let Some(call) = self.suspended_library.clone() {
                    let named = library_named_values(values)
                        .map_err(|error| self.record_library_error(&call, error))?;
                    let checked = call
                        .validate_outputs(named, self.limits.value_bytes)
                        .map_err(|error| self.record_library_error(&call, error))?;
                    checked
                        .into_iter()
                        .map(|(id, value)| (id.to_string(), value))
                        .collect()
                } else {
                    values
                };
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
            // A completed host task delivers outputs once; cached aliases do not charge again.
            self.budget.process_value(value)?;
            if matches!(value.value_type(), ValueType::Typed(_)) {
                crate::validate_typed_value(
                    &self.program.types,
                    &value.value_type(),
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
                        ty.clone(),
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
        self.suspended_library = None;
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
            if let Some(frame) = self.frames.last_mut()
                && let Some(root) = frame.eval.first().cloned().or(restart)
            {
                frame.eval.clear();
                frame.result = None;
                let trace_phases = root.trace_phases;
                let keys = frame.layout.nodes[&root.node.id].keys.clone();
                let mut evaluation =
                    Evaluation::new(root.node, root.pin, root.flow, root.ordinal, keys);
                evaluation.trace_phases = trace_phases;
                frame.eval.push(evaluation);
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
                if let Some(message) = synchronous_execution_error(
                    self.synchronous,
                    self.public_synchronous,
                    &source.kind,
                ) {
                    return Err(message.into());
                }
                let layout = frame
                    .layout
                    .nodes
                    .get(&id)
                    .ok_or("prepared node layout is missing")?;
                self.budget.retain(layout.retained_bytes)?;
                let keys = layout.keys.clone();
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
                let mut evaluation = Evaluation::new(node, pin, true, frame.ordinal, keys);
                if let Some((ordinal, phases)) = &frame.trace_visit
                    && *ordinal == evaluation.ordinal
                {
                    evaluation.trace_phases = *phases;
                }
                frame.eval.push(evaluation);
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
        if let Some(message) =
            synchronous_execution_error(self.synchronous, self.public_synchronous, &top.node.kind)
        {
            self.last_source = self
                .program
                .sources
                .nodes
                .get(&(frame.graph_id, top.node.id.clone()))
                .cloned();
            return Err(message.into());
        }
        if matches!(top.node.kind, NodeKind::Conditional) && top.index == 1 && top.keys.len() == 1 {
            let condition = cast(top.inputs["condition"].clone(), ValueType::Bool)?;
            top.keys = vec![
                "condition".into(),
                if condition == Value::Bool(true) {
                    "true"
                } else {
                    "false"
                }
                .into(),
            ]
            .into();
        }
        if matches!(top.node.kind, NodeKind::Loop) && top.index == 1 && top.loop_remaining.is_none()
        {
            let count = cast(top.inputs["count"].clone(), ValueType::Int)?
                .as_i64()
                .ok_or("invalid loop count")?;
            top.loop_remaining = Some(count.max(0));
            if count > 0 {
                top.keys = vec!["count".into(), "body".into()].into();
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
            let layout = frame
                .layout
                .nodes
                .get(&source)
                .ok_or("prepared input node layout is missing")?;
            self.budget.retain(layout.retained_bytes)?;
            let keys = layout.keys.clone();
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
            frame.eval.push(Evaluation::new(
                upstream,
                output,
                false,
                frame.ordinal,
                keys,
            ));
            return Ok(());
        }
        if let Some(remaining) = top.loop_remaining
            && remaining > 0
        {
            top.loop_last = top.inputs.get("body").cloned().unwrap_or(Value::None);
            top.loop_remaining = Some(remaining - 1);
            if remaining > 1 {
                top.inputs.remove("body");
                top.index = 1;
                frame.cache.clear();
                return Ok(());
            }
        }
        // Keep the owned evaluation until execution accepts its continuation. On
        // failure its real inputs remain inspectable without a diagnostic clone.
        let index = self.frames.len() - 1;
        let mut evaluation = self.frames[index].eval.pop();
        match self.execute_evaluation(&mut evaluation, host) {
            Ok(()) => Ok(()),
            Err(error) => {
                if let Some(evaluation) = evaluation {
                    self.frames[index].eval.push(evaluation);
                }
                Err(error)
            }
        }
    }
    fn execute_evaluation(
        &mut self,
        pending: &mut Option<Evaluation>,
        host: &mut dyn Host,
    ) -> Result<(), String> {
        let evaluation = pending.as_ref().ok_or("evaluation is missing")?;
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
                // Collection validation, copy work and output retention are precharged before cloning inputs.
                output_precharged = true;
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
                if array.ty() != ty {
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
                    evaluation: pending.take().unwrap(),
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
                values.insert("out".into(), cast(value, ty.clone())?);
            }
            NodeKind::SetLocal { variable, ty } => {
                let value = cast(evaluation.inputs["value"].clone(), ty.clone())?;
                if !self.frames[index].locals.contains_key(variable) {
                    return Err("local is outside current frame graph".into());
                }
                if matches!(ty, ValueType::Typed(_)) {
                    crate::validate_typed_value(
                        &self.program.types,
                        ty,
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
                    cast(host.variable_get(&self.scope, *variable)?, ty.clone())?,
                );
            }
            NodeKind::SetVariable { variable, ty } => {
                let value = cast(evaluation.inputs["value"].clone(), ty.clone())?;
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
                    cast(host.binding_get(&self.scope, *binding)?, ty.clone())?,
                );
            }
            NodeKind::GetPublicProperty { import, port, ty } => {
                let target = public_target(&evaluation.inputs)?;
                let value = host.get_public_property(&self.scope, &call, *import, target)?;
                validate_public_value(&value)?;
                values.insert(port.to_string(), cast(value, ty.clone())?);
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
                let target = public_target(&evaluation.inputs)?;
                let synchronous = host.public_call_is_synchronous(&self.scope, *import, target)?;
                if (self.frames[index].function || self.public_synchronous) && !synchronous {
                    return Err("function/public synchronous invocation cannot call a suspending public interface".into());
                }
                let mut args = NamedValues::new();
                for (name, value) in &evaluation.inputs {
                    if name != "target" {
                        validate_public_value(value)?;
                        args.insert(
                            self.frames[index].layout.nodes[&node.id]
                                .public_arguments
                                .get(name)
                                .copied()
                                .ok_or("public port must have a stable PortId")?,
                            value.clone(),
                        );
                    }
                }
                host.invocation_retained_bytes(&self.scope, self.retained_bytes());
                let ticket = if synchronous {
                    host.begin_synchronous_public_call(&self.scope, &call, *import, target, args)?
                } else {
                    host.begin_public_call(&self.scope, &call, *import, target, args)?
                };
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
                            ty: ty.clone(),
                            object_kind: None,
                        })
                        .collect(),
                );
                self.state = InvocationState::Suspended(Suspension::HostTask { ticket });
                if synchronous {
                    self.record_debug_wait(&call);
                } else {
                    self.capture_debug_wait(host, &call)?;
                }
                return Ok(());
            }
            NodeKind::LibraryFunction { call: binding }
            | NodeKind::LibraryTask { call: binding } => {
                if binding.is_task() && self.frames[index].function {
                    return Err(self.record_library_error(
                        binding,
                        crate::LibraryCallError::new(
                            crate::LibraryCallErrorKind::Protocol,
                            "cell.library.wait_in_function",
                            "function cannot suspend on LibraryTask",
                        ),
                    ));
                }
                let args = library_named_values(evaluation.inputs.clone().into_iter().collect())
                    .map_err(|e| self.record_library_error(binding, e))?;
                let args = binding
                    .validate_inputs(args, self.limits.value_bytes)
                    .map_err(|e| self.record_library_error(binding, e))?;
                self.budget.retain(binding.parameter_bytes()).map_err(|m| {
                    self.record_library_error(
                        binding,
                        crate::LibraryCallError::new(
                            crate::LibraryCallErrorKind::Budget,
                            "cell.library.parameter_budget",
                            m,
                        ),
                    )
                })?;
                for value in args.values() {
                    // Each actual library invocation processes all input aliases.
                    self.budget.process_value(value)?;
                    self.budget.retain(value_bytes(value)).map_err(|m| {
                        self.record_library_error(
                            binding,
                            crate::LibraryCallError::new(
                                crate::LibraryCallErrorKind::Budget,
                                "cell.library.input_budget",
                                m,
                            ),
                        )
                    })?;
                }
                if binding.is_task() {
                    host.invocation_retained_bytes(&self.scope, self.retained_bytes());
                    let ticket = host
                        .begin_library_task(&self.scope, &call, binding, args)
                        .map_err(|e| self.record_library_error(binding, e))?;
                    if ticket.instance != self.scope.instance {
                        host.cancel_task(&self.scope, ticket);
                        return Err(self.record_library_error(
                            binding,
                            crate::LibraryCallError::new(
                                crate::LibraryCallErrorKind::Protocol,
                                "cell.library.ticket",
                                "library task returned a foreign instance",
                            ),
                        ));
                    }
                    self.frames[index].next = node.execution_outputs.get("completed").cloned();
                    self.suspended_node = Some(node.id.clone());
                    self.suspended_outputs = binding.output_types();
                    self.suspended_host_outputs = Some(
                        binding
                            .outputs()
                            .iter()
                            .map(|(id, p)| HostParameter {
                                name: id.to_string(),
                                ty: crate::runtime_scalar_type(p.value_type),
                                object_kind: None,
                            })
                            .collect(),
                    );
                    self.suspended_library = Some(binding.clone());
                    self.state = InvocationState::Suspended(Suspension::HostTask { ticket });
                    self.capture_debug_wait(host, &call)?;
                    return Ok(());
                }
                let outputs = host
                    .library_function(&self.scope, &call, binding, args)
                    .map_err(|e| self.record_library_error(binding, e))?;
                let outputs = binding
                    .validate_outputs(outputs, self.limits.value_bytes)
                    .map_err(|e| self.record_library_error(binding, e))?;
                for value in outputs.values() {
                    // Synchronous library output delivery mirrors task resume.
                    self.budget.process_value(value)?;
                    self.budget
                        .retain(value_bytes(value).saturating_add(node.id.len()))
                        .map_err(|m| {
                            self.record_library_error(
                                binding,
                                crate::LibraryCallError::new(
                                    crate::LibraryCallErrorKind::Budget,
                                    "cell.library.output_budget",
                                    m,
                                ),
                            )
                        })?;
                }
                output_precharged = true;
                changed = binding.is_write();
                values = outputs
                    .into_iter()
                    .map(|(id, v)| (id.to_string(), v))
                    .collect();
            }
            NodeKind::HostQuery {
                operation, outputs, ..
            }
            | NodeKind::HostCommand {
                operation, outputs, ..
            }
            | NodeKind::HostTask {
                operation, outputs, ..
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
                if spec.kind != expected || !self.prepared.accepts_host_spec(&spec) {
                    return Err(
                        "host operation is not declared with the frozen version and call mode"
                            .into(),
                    );
                }
                if !self
                    .prepared
                    .accepts_node_host_spec(&self.frames[index].graph, &node.id, &spec)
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
                    args.insert(port.id, cast(value.clone(), port.ty.clone())?);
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
                let directory = self.prepared.entry_directory(entry)?;
                let compiled = directory.entry.clone();
                let argument_text = compiled.inputs.iter().try_fold(0usize, |total, port| {
                    total
                        .checked_add(port.name.len())
                        .ok_or("execution retained data budget exhausted")
                })?;
                self.budget
                    .retain(crate::run_support::private_rows_bytes::<(PortId, Value)>(
                        compiled.inputs.len(),
                        argument_text,
                    )?)?;
                let mut args = NamedValues::new();
                for (port, key) in compiled.inputs.iter().zip(&directory.input_keys) {
                    let value = evaluation
                        .inputs
                        .get(key)
                        .or_else(|| evaluation.inputs.get(&port.name))
                        .ok_or("called argument is missing")?;
                    self.budget.retain(
                        value_bytes(value)
                            .checked_add(512)
                            .ok_or("execution retained data budget exhausted")?,
                    )?;
                    args.insert(port.id, cast(value.clone(), port.ty.clone())?);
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
                let mut child = Frame::new(
                    Some(entry),
                    graph,
                    compiled,
                    matches!(entry, EntryKey::Function(_)) || self.frames[index].function,
                    args,
                    self.budget.clone(),
                    &self.prepared,
                )?;
                let trace = self.trace_enabled().then(|| {
                    self.make_debug_cursor(
                        self.frames[index].id,
                        self.frames[index].graph_id,
                        &node.id,
                        evaluation.ordinal,
                        crate::DebugPhase::CallEnter,
                    )
                });
                child.return_evaluation = pending.take();
                self.frames.push(child);
                if let Some(cursor) = trace {
                    self.record_debug_trace(&cursor);
                }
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
                if input_map.len() > 256 {
                    return Err("legacy entry port budget exhausted".into());
                }
                let text = input_map.values().try_fold(
                    entry
                        .len()
                        .checked_add(output_pin.len())
                        .ok_or("execution retained data budget exhausted")?,
                    |total, name| {
                        total
                            .checked_add(name.len())
                            .ok_or("execution retained data budget exhausted")
                    },
                )?;
                let rows = crate::run_support::private_rows_bytes::<(EntryPort, PortId, Value)>(
                    input_map
                        .len()
                        .checked_add(1)
                        .ok_or("execution retained data budget exhausted")?,
                    text,
                )?;
                self.budget.retain(
                    rows.checked_add(std::mem::size_of::<CompiledEntry>() + 64)
                        .ok_or("execution retained data budget exhausted")?,
                )?;
                let mut args = NamedValues::new();
                let mut ports = Vec::new();
                for (local, remote) in input_map {
                    let id: PortId = cell_id::SystemIdGenerator.generate();
                    let value = evaluation
                        .inputs
                        .get(local)
                        .ok_or("subgraph argument is missing")?;
                    self.budget.retain(value_bytes(value))?;
                    args.insert(id, value.clone());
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
                        ty: output_ty.clone(),
                    }],
                };
                let mut child = Frame::new(
                    None,
                    graph.clone(),
                    Arc::new(compiled),
                    self.frames[index].function,
                    args,
                    self.budget.clone(),
                    &self.prepared,
                )?;
                let trace = self.trace_enabled().then(|| {
                    self.make_debug_cursor(
                        self.frames[index].id,
                        self.frames[index].graph_id,
                        &node.id,
                        evaluation.ordinal,
                        crate::DebugPhase::CallEnter,
                    )
                });
                child.return_evaluation = pending.take();
                self.frames.push(child);
                if let Some(cursor) = trace {
                    self.record_debug_trace(&cursor);
                }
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
                            ty.clone(),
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
                let value = crate::value_compute::compute_resolved(
                    node,
                    &mut frame.context,
                    &self.budget,
                    &evaluation.inputs,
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
                    &value.value_type(),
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
        let host_boundary = (matches!(node.kind, NodeKind::HostCommand { .. })
            || matches!(&node.kind, NodeKind::LibraryFunction { call } if call.is_write()))
            && host.safe_point_required();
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
        self.finish_evaluation(pending.take().unwrap(), values, next)?;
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
        let frame = self.frames.last().ok_or("completed frame is missing")?;
        let mut output = NamedValues::new();
        let mut values = HostValues::new();
        for (port, key) in frame
            .entry
            .outputs
            .iter()
            .zip(&frame.parameters.output_keys)
        {
            let value = frame
                .context
                .outputs
                .get(key)
                .or_else(|| frame.context.outputs.get(&port.name))
                .or_else(|| frame.latest_outputs.get(key))
                .or_else(|| frame.latest_outputs.get(&port.name))
                .cloned()
                .or_else(|| (frame.entry.outputs.len() == 1).then(|| frame.last_value.clone()))
                .ok_or("entry did not produce a declared output")?;
            let value = cast(value, port.ty.clone())?;
            validate_value(&value, self.limits.value_bytes)?;
            // Returning a frame delivers its declared outputs, not intermediate cache slots.
            self.budget.process_value(&value)?;
            output.insert(port.id, value.clone());
            values.insert(key.clone(), value.clone());
            // A canonical output always wins over an equal display-name alias,
            // regardless of declaration order.
            values.entry(port.name.clone()).or_insert(value);
        }
        let frame = self.frames.pop().unwrap();
        if let Some(debug) = &mut self.debug {
            debug
                .breakpoint_visits
                .retain(|(id, _, _), _| *id != frame.id);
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
    /// Invocation-private cumulative reservation only; shared prepared indexes
    /// are separately charged once by Runtime and never reset this budget.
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
pub(crate) fn node_bytes(node: &Node) -> usize {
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
            | NodeKind::LibraryTask { .. }
            | NodeKind::CallTask { .. }
            | NodeKind::PublicCall { .. }
            | NodeKind::SubscribePublicSignal { .. }
    )
}

fn synchronous_execution_error(
    lifecycle: bool,
    public: bool,
    kind: &NodeKind,
) -> Option<&'static str> {
    if !requires_asynchronous_execution(kind) {
        return None;
    }
    if lifecycle {
        Some("synchronous lifecycle forbids yielding, waiting or task calls")
    } else if public && !matches!(kind, NodeKind::PublicCall { .. }) {
        Some("public synchronous invocation forbids yielding, waiting or task calls")
    } else {
        None
    }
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
        cast(value.clone(), port.ty.clone())?;
        if matches!(port.ty, ValueType::Handle) && !matches!(value, Value::Handle(_))
            || matches!(port.ty, ValueType::Resource) && !matches!(value, Value::Resource(_))
        {
            return Err(
                "host reference parameter requires a non-null typed handle/resource".into(),
            );
        }
        if let Some(kind) = port.object_kind
            && !matches!(value,Value::Handle(RuntimeHandle::Object(object))if object.kind==kind)
        {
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
    Ok(())
}

#[cfg(test)]
#[path = "invocation_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "invocation/inspection_tests.rs"]
mod inspection_tests;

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

#[cfg(test)]
#[path = "invocation/prepared_tests.rs"]
mod prepared_tests;

fn library_named_values(values: HostValues) -> Result<NamedValues, crate::LibraryCallError> {
    values
        .into_iter()
        .map(|(key, value)| {
            key.parse().map(|id| (id, value)).map_err(|_| {
                crate::LibraryCallError::new(
                    crate::LibraryCallErrorKind::Protocol,
                    "cell.library.port",
                    "library value key is not a stable PortId",
                )
            })
        })
        .collect()
}
