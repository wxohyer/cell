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
    node_idx: usize,
    node: Arc<Node>,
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
    fn new(
        node_idx: usize,
        node: Arc<Node>,
        pin: String,
        flow: bool,
        ordinal: u64,
        keys: Arc<[String]>,
    ) -> Self {
        Self {
            node_idx,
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
    eval_active: Vec<bool>,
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
        let args = canonical_owned_arguments(
            &prepared.program().types,
            &entry.inputs,
            args,
            &budget,
            1024 * 1024,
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
            for local in declarations.values() {
                let rows = crate::run_support::private_rows_bytes::<(
                    blueprint_definition::LocalVariableId,
                    Value,
                )>(1, local.name.len())?;
                budget.retain(
                    rows.checked_add(value_bytes(&local.default))
                        .ok_or("execution retained data budget exhausted")?,
                )?;
            }
            let values = canonical_borrowed_inputs(
                &prepared.program().types,
                declarations
                    .values()
                    .map(|local| (&local.data_type, &local.default)),
                &budget,
                1024 * 1024,
            )?;
            locals.extend(declarations.keys().copied().zip(values));
        }
        let node = graph
            .nodes
            .get(&entry.node)
            .ok_or_else(|| "compiled entry node is missing".to_owned())?;
        let data_entry =
            !node.kind.has_execution_input() && !matches!(node.kind, NodeKind::BeginPlay);
        let node_count = layout.len();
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
            eval_active: vec![false; node_count],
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

    #[inline]
    fn push_eval(&mut self, evaluation: Evaluation) {
        if let Some(slot) = self.eval_active.get_mut(evaluation.node_idx) {
            *slot = true;
        }
        self.eval.push(evaluation);
    }

    #[inline]
    fn pop_eval(&mut self) -> Option<Evaluation> {
        let evaluation = self.eval.pop()?;
        if let Some(slot) = self.eval_active.get_mut(evaluation.node_idx) {
            *slot = false;
        }
        Some(evaluation)
    }

    #[inline]
    fn clear_eval(&mut self) {
        for evaluation in self.eval.drain(..) {
            if let Some(slot) = self.eval_active.get_mut(evaluation.node_idx) {
                *slot = false;
            }
        }
    }

    #[inline]
    fn is_eval_active(&self, node_idx: usize) -> bool {
        self.eval_active.get(node_idx).copied().unwrap_or(false)
    }
}
fn cast(value: Value, ty: ValueType) -> Result<Value, String> {
    if value.value_type() == ty {
        return Ok(value);
    }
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
    sync_tick_remaining: u32,
    sync_tick_used: u32,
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
        let args = canonical_owned_arguments(
            &program.types,
            &compiled.inputs,
            args,
            &budget,
            limits.value_bytes,
        )?;
        for value in args.values() {
            validate_value(value, limits.value_bytes)?;
            // Invocation ingress is one logical delivery, separate from reference retention.
            budget.process_value(value)?;
            // The sealed canonical ingress already checked the actual table
            // and recursive shape without allocating a second validation stack.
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
            sync_tick_remaining: 0,
            sync_tick_used: 0,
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
    fn capture_budget_result<T>(
        &mut self,
        call: &crate::CompiledLibraryCall,
        result: Result<T, String>,
    ) -> Result<T, String> {
        result.map_err(|message| {
            self.record_library_error(
                call,
                crate::LibraryCallError::new(
                    crate::LibraryCallErrorKind::Budget,
                    "cell.library.capture_budget",
                    message,
                ),
            )
        })
    }
    fn resume_budget_result<T>(
        &mut self,
        result: Result<T, String>,
        captured: bool,
    ) -> Result<T, String> {
        if !captured {
            return result;
        }
        let call = self
            .suspended_library
            .clone()
            .ok_or("captured resume has no frozen library binding")?;
        self.capture_budget_result(&call, result)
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
        let event_payload = matches!(&payload, ResumePayload::Event { .. });
        let mut captured_business = false;
        let mut failure_outputs = None;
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
                Err(error) => {
                    // Attribution validates the exact declared code and field before
                    // capture. Reserve its diagnostic/identity copies first.
                    self.capture_budget_result(
                        &call,
                        self.budget.retain(call.error_attribution_bytes()),
                    )?;
                    let error = error.attributed(&call, self.last_source.clone());
                    if call.error_mode() != blueprint_definition::LibraryErrorMode::CaptureBusiness
                        || error.kind != crate::LibraryCallErrorKind::Business
                    {
                        return Err(self.record_library_error(&call, error));
                    }
                    let text = error.code.len()
                        + error.message.len()
                        + error.field.as_ref().map_or(0, String::len);
                    if [&error.code, &error.message]
                        .into_iter()
                        .any(|s| s.len() > self.limits.value_bytes)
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
                    let reservation = (|| {
                        let bytes =
                            crate::run_support::private_rows_bytes::<(String, Value)>(
                                3,
                                3 * 64 + text,
                            )?
                            .checked_add(crate::run_support::private_rows_bytes::<(
                                String,
                                ValueType,
                            )>(3, 3 * 64)?)
                            .ok_or("captured business error budget reservation overflow")?;
                        self.budget.retain(bytes)
                    })();
                    self.capture_budget_result(&call, reservation)?;
                    // Copy only bounded logical text after preflight; transport
                    // String capacity is never retained as an uncharged value.
                    let values = [
                        ("code", error.code.clone()),
                        ("message", error.message.clone()),
                        ("field", error.field.as_ref().cloned().unwrap_or_default()),
                    ]
                    .into_iter()
                    .map(|(key, text)| {
                        (
                            blueprint_definition::library_error_port_id(key)
                                .expect("reserved error key")
                                .to_string(),
                            Value::Str(text),
                        )
                    })
                    .collect();
                    failure_outputs = Some(call.error_output_types());
                    captured_business = true;
                    ResumePayload::HostTask {
                        ticket,
                        result: Ok(values),
                    }
                }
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
                let values = canonical_owned_arguments(
                    &self.program.types,
                    schema,
                    values,
                    &self.budget,
                    self.limits.value_bytes,
                )?;
                let alias_copy = values.values().try_fold(0usize, |sum, value| {
                    sum.checked_add(
                        clone_payload_bytes(value)
                            .checked_mul(2)
                            .ok_or("event alias copy overflow")?,
                    )
                    .ok_or("event alias copy overflow")
                })?;
                self.budget.retain(
                    alias_copy
                        .checked_add(crate::run_support::private_rows_bytes::<(String, Value)>(
                            schema.len() * 2,
                            schema.iter().map(|p| p.name.len() + 64).sum(),
                        )?)
                        .ok_or("event alias reservation overflow")?,
                )?;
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
                let values = if captured_business {
                    values
                } else if let Some(call) = self.suspended_library.clone() {
                    self.budget.retain(
                        crate::run_support::private_rows_bytes::<(PortId, Value)>(values.len(), 0)?,
                    )?;
                    let named = library_named_values(values)
                        .map_err(|error| self.record_library_error(&call, error))?;
                    let checked = call
                        .validate_outputs_in(&self.program.types, named, self.limits.value_bytes)
                        .map_err(|error| self.record_library_error(&call, error))?;
                    self.budget.retain(
                        crate::run_support::private_rows_bytes::<(String, Value)>(
                            checked.len(),
                            checked.len() * 64,
                        )?,
                    )?;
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
                if !captured_business {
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
                }
                values
            }
            _ => {
                return Err("resume does not match the suspended invocation and generation".into());
            }
        };
        let values = if !event_payload
            && values
                .values()
                .any(|value| matches!(value, Value::Array(_) | Value::Struct(_) | Value::Enum(_)))
        {
            self.budget
                .retain(crate::run_support::private_rows_bytes::<(
                    String,
                    ValueType,
                    Value,
                )>(
                    values.len(), values.keys().map(String::len).sum()
                )?)?;
            let keys = values.keys().cloned().collect::<Vec<_>>();
            let expected = keys
                .iter()
                .map(|k| {
                    self.suspended_outputs
                        .get(k)
                        .cloned()
                        .unwrap_or_else(|| values[k].value_type())
                })
                .collect::<Vec<_>>();
            keys.into_iter()
                .zip(self.canonical_owned_values(&expected, values.into_values().collect())?)
                .collect()
        } else {
            values
        };
        for value in values.values() {
            self.resume_budget_result(
                validate_value(value, self.limits.value_bytes),
                captured_business,
            )?;
            // A completed host task delivers outputs once; cached aliases do not charge again.
            self.resume_budget_result(self.budget.process_value(value), captured_business)?;
            self.resume_budget_result(self.budget.retain(value_bytes(value)), captured_business)?;
        }
        if self.suspended_node.is_some() {
            let reservation = (|| {
                let resume_outputs = failure_outputs.as_ref().unwrap_or(&self.suspended_outputs);
                let payload_copy = resume_outputs.keys().try_fold(0usize, |sum, pin| {
                    sum.checked_add(
                        clone_payload_bytes(
                            values
                                .get(pin)
                                .ok_or("resume result is missing a declared output")?,
                        )
                        .checked_mul(3)
                        .ok_or("resume output copy overflow")?,
                    )
                    .ok_or("resume output copy overflow")
                })?;
                let rows = crate::run_support::private_rows_bytes::<(String, Value)>(
                    resume_outputs.len() * 2,
                    resume_outputs.keys().map(|s| s.len() * 2).sum(),
                )?;
                let bytes = payload_copy
                    .checked_add(rows)
                    .and_then(|n| n.checked_add(std::mem::size_of::<EffectResult>() + 256))
                    .ok_or("resume output reservation overflow")?;
                self.budget.retain(bytes)
            })();
            self.resume_budget_result(reservation, captured_business)?;
        }
        let resume_outputs = failure_outputs.as_ref().unwrap_or(&self.suspended_outputs);
        if let Some(node) = self.suspended_node.take() {
            let frame = self.frames.last_mut().ok_or("suspended frame is missing")?;
            let mut checked = HostValues::new();
            for (pin, ty) in resume_outputs {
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
            if captured_business {
                frame.next = frame.graph.nodes[&node]
                    .execution_outputs
                    .get("failed")
                    .cloned();
            }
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
                frame.clear_eval();
                frame.result = None;
                let trace_phases = root.trace_phases;
                let keys = frame.layout.indexed[root.node_idx].layout.keys.clone();
                let mut evaluation = Evaluation::new(
                    root.node_idx,
                    root.node,
                    root.pin,
                    root.flow,
                    root.ordinal,
                    keys,
                );
                evaluation.trace_phases = trace_phases;
                frame.push_eval(evaluation);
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
            self.sync_tick_remaining = slice_steps - consumed;
            self.sync_tick_used = 0;
            let result = self.tick(host);
            consumed = consumed.saturating_add(self.sync_tick_used);
            if let Err(error) = result {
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
                if matches!(
                    source.kind,
                    NodeKind::LibraryTask { .. } | NodeKind::LibraryFunction { .. }
                ) {
                    frame.effects.remove(&id);
                    frame.latest_outputs.clear();
                    frame.last_value = Value::None;
                    self.library_error = None;
                }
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
                let (node_idx, indexed) = frame
                    .layout
                    .get(&id)
                    .ok_or("prepared node layout is missing")?;
                let layout = &indexed.layout;
                self.budget.retain(layout.retained_bytes)?;
                let keys = layout.keys.clone();
                let node = Arc::clone(&indexed.node);
                frame.ordinal = frame
                    .ordinal
                    .checked_add(1)
                    .ok_or("execution ordinal overflow")?;
                let pin = node
                    .outputs
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "out".into());
                let mut evaluation =
                    Evaluation::new(node_idx, node, pin, true, frame.ordinal, keys);
                if let Some((ordinal, phases)) = &frame.trace_visit
                    && *ordinal == evaluation.ordinal
                {
                    evaluation.trace_phases = *phases;
                }
                frame.push_eval(evaluation);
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
            let (upstream_idx, indexed) =
                frame.layout.get(&source).ok_or("input source is missing")?;
            let layout = &indexed.layout;
            self.budget.retain(layout.retained_bytes)?;
            let keys = layout.keys.clone();
            let upstream = Arc::clone(&indexed.node);
            if upstream.kind.is_effect() {
                return Err(format!(
                    "effect {source} must execute through flow before its data output is read"
                ));
            }
            if frame.is_eval_active(upstream_idx) {
                return Err("data evaluation cycle".into());
            }
            let top = frame.eval.last_mut().unwrap();
            top.waiting = Some(pin);
            frame.ordinal = frame
                .ordinal
                .checked_add(1)
                .ok_or("execution ordinal overflow")?;
            frame.push_eval(Evaluation::new(
                upstream_idx,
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
        let mut evaluation = self.frames[index].pop_eval();
        match self.execute_evaluation(&mut evaluation, host) {
            Ok(()) => Ok(()),
            Err(error) => {
                if let Some(evaluation) = evaluation
                    && let Some(frame) = self.frames.get_mut(index)
                {
                    frame.push_eval(evaluation);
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
                || matches!(&node.kind, NodeKind::LibraryFunction { call }
                    if call.error_mode() == blueprint_definition::LibraryErrorMode::CaptureBusiness)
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
        let mut messages = Vec::new();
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
                let duration = crate::run_support::checked_duration(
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
                let value = self
                    .canonical_borrowed_values(&[(ty, &evaluation.inputs["value"])])?
                    .pop()
                    .expect("one value");
                let value = cast(value, ty.clone())?;
                if !self.frames[index].locals.contains_key(variable) {
                    return Err("local is outside current frame graph".into());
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
                let value = self
                    .canonical_borrowed_values(&[(ty, &evaluation.inputs["value"])])?
                    .pop()
                    .expect("one value");
                let value = cast(value, ty.clone())?;
                self.budget.retain(
                    clone_payload_bytes(&value)
                        .checked_add(std::mem::size_of::<Value>() + 64)
                        .ok_or("variable copy reservation overflow")?,
                )?;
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
                let public_arguments = &self.frames[index].layout.indexed[evaluation.node_idx]
                    .layout
                    .public_arguments;
                for (name, value) in &evaluation.inputs {
                    if name != "target" {
                        validate_public_value(value)?;
                        if !public_arguments.contains_key(name) {
                            return Err("public port must have stable PortId".into());
                        }
                    }
                }
                let args_values = self.canonical_borrowed_iter(
                    evaluation
                        .inputs
                        .iter()
                        .filter(|(name, _)| name.as_str() != "target")
                        .map(|(name, value)| {
                            (
                                node.input_types.get(name).expect("validated frozen input"),
                                value,
                            )
                        }),
                )?;
                let args = evaluation
                    .inputs
                    .keys()
                    .filter(|name| name.as_str() != "target")
                    .map(|name| {
                        self.frames[index].layout.indexed[evaluation.node_idx]
                            .layout
                            .public_arguments[name]
                    })
                    .zip(args_values)
                    .collect();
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
                self.library_error = None;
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
                let public_target = if binding.public_context_import().is_some() {
                    match evaluation
                        .inputs
                        .get(blueprint_definition::LIBRARY_PUBLIC_TARGET_PIN)
                    {
                        Some(Value::Handle(
                            target @ (RuntimeHandle::Owner(_) | RuntimeHandle::Instance(_)),
                        )) => Some(*target),
                        _ => {
                            return Err(self.record_library_error(
                                binding,
                                crate::LibraryCallError::new(
                                    crate::LibraryCallErrorKind::Input,
                                    "cell.library.public_target",
                                    "public_target requires an actual Owner or Instance handle",
                                ),
                            ));
                        }
                    }
                } else {
                    None
                };
                let business_inputs: std::collections::BTreeMap<_, _> = evaluation
                    .inputs
                    .iter()
                    .filter(|(key, _)| {
                        !(public_target.is_some()
                            && key.as_str() == blueprint_definition::LIBRARY_PUBLIC_TARGET_PIN)
                    })
                    .collect();
                if business_inputs.len() != binding.inputs().len() {
                    return Err("library input set differs from frozen ports".into());
                }
                for key in business_inputs.keys() {
                    let id = key
                        .parse::<PortId>()
                        .map_err(|_| "library input requires stable PortId")?;
                    if binding.input_value_type(&id).is_none() {
                        return Err("library input has unknown port".into());
                    }
                }
                for (key, value) in &business_inputs {
                    let id = key.parse::<PortId>().expect("validated stable port");
                    binding
                        .validate_input_ref_in(
                            &self.program.types,
                            id,
                            value,
                            self.limits.value_bytes,
                        )
                        .map_err(|e| self.record_library_error(binding, e))?;
                }
                binding
                    .preflight_parameter_projection(&self.program.types, Default::default())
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
                let args_values =
                    self.canonical_borrowed_iter(business_inputs.iter().map(|(&key, &value)| {
                        let id = key.parse::<PortId>().expect("validated stable port");
                        (
                            binding.input_value_type(&id).expect("validated port"),
                            value,
                        )
                    }))?;
                let args = business_inputs
                    .keys()
                    .map(|key| key.parse::<PortId>().expect("validated stable port"))
                    .zip(args_values)
                    .collect();
                let args = binding
                    .validate_inputs_in(&self.program.types, args, self.limits.value_bytes)
                    .map_err(|e| self.record_library_error(binding, e))?;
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
                    let ticket = match public_target {
                        Some(target) => host.begin_library_public_task(
                            &self.scope,
                            &call,
                            binding,
                            target,
                            args,
                        ),
                        None => host.begin_library_task(&self.scope, &call, binding, args),
                    }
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
                            .map(|(id, _p)| HostParameter {
                                name: id.to_string(),
                                ty: binding.output_types()[&id.to_string()].clone(),
                                object_kind: None,
                            })
                            .collect(),
                    );
                    self.suspended_library = Some(binding.clone());
                    self.state = InvocationState::Suspended(Suspension::HostTask { ticket });
                    self.capture_debug_wait(host, &call)?;
                    return Ok(());
                }
                let diagnostic_credit = binding.sync_error_capture_bytes();
                if diagnostic_credit != 0 {
                    self.capture_budget_result(binding, self.budget.retain(diagnostic_credit))?;
                }
                let outputs = if binding.is_sync_number_wasm() {
                    let input = match args.values().next() {
                        Some(Value::Float(input)) if args.len() == 1 => *input,
                        _ => {
                            return Err(self.record_library_error(
                                binding,
                                crate::LibraryCallError::new(
                                    crate::LibraryCallErrorKind::Input,
                                    "cell.library.sync_input",
                                    "direct Number input is absent",
                                ),
                            ));
                        }
                    };
                    let meter = crate::LibrarySyncMeter::new_with_slice(
                        self.budget.clone(),
                        self.sync_tick_remaining,
                    )
                    .map_err(|e| self.record_library_error(binding, e))?;
                    let result =
                        host.library_sync_number(&self.scope, &call, binding, input, meter.clone());
                    self.sync_tick_used =
                        self.sync_tick_used.saturating_add(meter.slice_steps_used());
                    self.sync_tick_remaining = self
                        .sync_tick_remaining
                        .saturating_sub(meter.slice_steps_used());
                    let result = match result {
                        Ok(value) => {
                            #[cfg(not(target_arch = "wasm32"))]
                            {
                                meter.complete().map(|_| value)
                            }
                            #[cfg(target_arch = "wasm32")]
                            {
                                meter.complete_after_sdk("ok").map(|_| value)
                            }
                        }
                        Err(error) => {
                            // A typed business signal cannot conceal an earlier
                            // meter failure or omit actual guest accounting.
                            let result = if error.kind == crate::LibraryCallErrorKind::Business {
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
                            result
                        }
                    };
                    result.and_then(|value| {
                        if !value.is_finite() {
                            return Err(crate::LibraryCallError::new(
                                crate::LibraryCallErrorKind::Output,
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
                match outputs {
                    Ok(outputs) => {
                        let outputs = binding
                            .validate_outputs_in(
                                &self.program.types,
                                outputs,
                                self.limits.value_bytes,
                            )
                            .map_err(|e| self.record_library_error(binding, e))?;
                        for value in outputs.values() {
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
                        values = outputs
                            .into_iter()
                            .map(|(id, v)| (id.to_string(), v))
                            .collect();
                    }
                    Err(error) => {
                        // Sync errors have their own frozen-catalogue credit,
                        // prepaid before Host/guest entry, never the scalar 8B.
                        if diagnostic_credit == 0 {
                            return Err(self.record_library_error(binding, error));
                        }
                        let error = error.attributed(binding, self.last_source.clone());
                        // Profile validation applies to ordinary propagation too.
                        // Attribution/system failures keep their original priority.
                        if error.kind != crate::LibraryCallErrorKind::Business {
                            return Err(self.record_library_error(binding, error));
                        }
                        if error.field.is_some()
                            || !binding.spec().errors.iter().any(|declared| {
                                declared.code == error.code && declared.description == error.message
                            })
                        {
                            return Err(self.record_library_error(
                                binding,
                                crate::LibraryCallError::new(
                                    crate::LibraryCallErrorKind::Protocol,
                                    "cell.library.sync_error_catalog",
                                    "synchronous business error differs from the frozen catalogue",
                                ),
                            ));
                        }
                        if binding.error_mode()
                            != blueprint_definition::LibraryErrorMode::CaptureBusiness
                        {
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
                        values = [
                            ("code", error.code),
                            ("message", error.message),
                            ("field", String::new()),
                        ]
                        .into_iter()
                        .map(|(key, text)| {
                            (
                                blueprint_definition::library_error_port_id(key)
                                    .expect("reserved error key")
                                    .to_string(),
                                Value::Str(text),
                            )
                        })
                        .collect();
                        next = "failed";
                    }
                }
                output_precharged = true;
                changed = binding.is_write();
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
                if evaluation.inputs.len() != spec.inputs.len() {
                    return Err("host input set differs from frozen schema".into());
                }
                for port in &spec.inputs {
                    if !evaluation.inputs.contains_key(&port.name) {
                        return Err("host input missing declared field".into());
                    }
                }
                let args_values = self.canonical_borrowed_iter(
                    spec.inputs
                        .iter()
                        .map(|port| (&port.ty, &evaluation.inputs[&port.name])),
                )?;
                let args: HostValues = spec
                    .inputs
                    .iter()
                    .map(|port| port.name.clone())
                    .zip(args_values)
                    .collect();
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
                for port in schema {
                    if event_input(&evaluation.inputs, port).is_none() {
                        return Err("emitted event argument missing".into());
                    }
                }
                let args_values = self.canonical_borrowed_iter(schema.iter().map(|port| {
                    (
                        &port.ty,
                        event_input(&evaluation.inputs, port).expect("validated event input"),
                    )
                }))?;
                let args = schema.iter().map(|port| port.id).zip(args_values).collect();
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
                messages.reserve_exact(screens.len() + consoles.len());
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
                let pin = node
                    .outputs
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "out".into());
                values.insert(pin, value);
            }
        }
        let values = if values
            .values()
            .any(|value| matches!(value, Value::Array(_) | Value::Struct(_) | Value::Enum(_)))
        {
            self.budget
                .retain(crate::run_support::private_rows_bytes::<(
                    String,
                    ValueType,
                    Value,
                )>(
                    values.len(), values.keys().map(String::len).sum()
                )?)?;
            let keys = values.keys().cloned().collect::<Vec<_>>();
            let expected = keys
                .iter()
                .map(|k| {
                    node.output_types
                        .get(k)
                        .cloned()
                        .unwrap_or_else(|| values[k].value_type())
                })
                .collect::<Vec<_>>();
            keys.into_iter()
                .zip(self.canonical_owned_values(&expected, values.into_values().collect())?)
                .collect()
        } else {
            values
        };
        for value in values.values() {
            validate_value(value, self.limits.value_bytes)?;
            if !output_precharged {
                self.budget
                    .retain(value_bytes(value).saturating_add(node.id.len()))?;
            }
        }
        if changed {
            self.invalidate();
            self.host_epoch = Some(host.state_epoch(&self.scope));
        }
        self.reserve_evaluation_aliases(&values)?;
        if !messages.is_empty() {
            let count = messages.len();
            if count > 2 || self.emitted_messages.saturating_add(count) > 4096 {
                return Err("runtime message count budget exhausted".into());
            }
            for message in &messages {
                message.validate()?;
            }
            // The visible effect and its data outputs share this acceptance boundary.
            host.invocation_retained_bytes(&self.scope, self.retained_bytes());
            host.publish_messages(&self.scope, &call, messages)?;
            self.emitted_messages += count;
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
        Self::finish_evaluation(
            &mut self.frames[index],
            pending.take().unwrap(),
            values,
            next,
        );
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
    fn reserve_evaluation_aliases(&self, values: &HostValues) -> Result<(), String> {
        let copy = values.values().try_fold(0usize, |sum, value| {
            sum.checked_add(
                clone_payload_bytes(value)
                    .checked_mul(3)
                    .ok_or("evaluation alias copy overflow")?,
            )
            .ok_or("evaluation alias copy overflow")
        })?;
        // Existing evaluation/layout reservations already cover these slots;
        // only actual additional String payload copies belong to this delta.
        self.budget.retain(copy)
    }
    fn finish_evaluation(
        frame: &mut Frame,
        evaluation: Evaluation,
        values: HostValues,
        next: &str,
    ) {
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
    }
    fn complete_frame(&mut self) -> Result<(), String> {
        let frame = self.frames.last().ok_or("completed frame is missing")?;
        for (port, key) in frame
            .entry
            .outputs
            .iter()
            .zip(&frame.parameters.output_keys)
        {
            if frame
                .context
                .outputs
                .get(key)
                .or_else(|| frame.context.outputs.get(&port.name))
                .or_else(|| frame.latest_outputs.get(key))
                .or_else(|| frame.latest_outputs.get(&port.name))
                .or_else(|| (frame.entry.outputs.len() == 1).then_some(&frame.last_value))
                .is_none()
            {
                return Err("entry did not produce a declared output".into());
            }
        }
        let snapshot = frame
            .entry
            .outputs
            .iter()
            .zip(&frame.parameters.output_keys)
            .map(|(port, key)| {
                (
                    &port.ty,
                    frame
                        .context
                        .outputs
                        .get(key)
                        .or_else(|| frame.context.outputs.get(&port.name))
                        .or_else(|| frame.latest_outputs.get(key))
                        .or_else(|| frame.latest_outputs.get(&port.name))
                        .or_else(|| (frame.entry.outputs.len() == 1).then_some(&frame.last_value))
                        .expect("validated output"),
                )
            });
        let alias_copy = snapshot.clone().try_fold(0usize, |sum, (_, value)| {
            sum.checked_add(
                clone_payload_bytes(value)
                    .checked_mul(2)
                    .ok_or("return alias copy overflow")?,
            )
            .ok_or("return alias copy overflow")
        })?;
        self.budget.retain(
            alias_copy
                .checked_add(crate::run_support::private_rows_bytes::<(
                    PortId,
                    String,
                    Value,
                )>(
                    frame.entry.outputs.len() * 3,
                    frame.entry.outputs.iter().map(|p| p.name.len() + 64).sum(),
                )?)
                .ok_or("return alias reservation overflow")?,
        )?;
        let canonical = self.canonical_borrowed_iter(snapshot)?;
        let mut canonical = canonical.into_iter();
        let mut output = NamedValues::new();
        let mut values = HostValues::new();
        for (port, key) in frame
            .entry
            .outputs
            .iter()
            .zip(&frame.parameters.output_keys)
        {
            let value = canonical.next().expect("declared output snapshot");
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
        if let Some(evaluation) = &frame.return_evaluation
            && !(evaluation.flow && evaluation.node.kind.is_effect())
        {
            // Keep the returning frame and its evaluation available on a budget fault.
            for value in values.values() {
                self.budget.retain(value_bytes(value))?;
            }
            self.reserve_evaluation_aliases(&values)?;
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
                Self::finish_evaluation(parent, evaluation, values, "then");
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
        if !port.ty.can_cast_from(&value.value_type()) {
            return Err("host parameter type is incompatible".into());
        }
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

impl ProgramInvocation {
    fn canonical_owned_values(
        &self,
        expected: &[ValueType],
        values: Vec<Value>,
    ) -> Result<Vec<Value>, String> {
        let mut limits = crate::CanonicalLimits {
            value: crate::ValueVisitLimits {
                bytes: self.limits.value_bytes,
                ..Default::default()
            },
            ..Default::default()
        };
        let cost = crate::estimate_canonical_cost(
            &self.program.types,
            expected.iter().zip(values.iter()),
            limits,
            false,
        )?;
        reserve_canonical_cost(&self.budget, cost, values.iter().map(value_bytes).sum(), 0)?;
        limits.copy_bytes = cost.copy_bytes;
        limits.temporary_bytes = cost.temporary_bytes;
        let candidate =
            crate::prepare_canonical_owned(&self.program.types, expected, values, limits)
                .map_err(|e| e.message)?;
        candidate.materialize().map_err(|e| e.message)
    }
    fn canonical_borrowed_values(
        &self,
        inputs: &[(&ValueType, &Value)],
    ) -> Result<Vec<Value>, String> {
        self.canonical_borrowed_iter(inputs.iter().copied())
    }
    fn canonical_borrowed_iter<'a, I>(&self, inputs: I) -> Result<Vec<Value>, String>
    where
        I: Iterator<Item = (&'a ValueType, &'a Value)> + Clone,
    {
        canonical_borrowed_inputs(
            &self.program.types,
            inputs,
            &self.budget,
            self.limits.value_bytes,
        )
    }
}
// Private callers use immutable standard slice/map iterators. Public preflight
// consumes a single iterator pass and never relies on Clone stability.
fn canonical_borrowed_inputs<'a, I>(
    table: &crate::TypeTable,
    inputs: I,
    budget: &RunBudget,
    value_limit: usize,
) -> Result<Vec<Value>, String>
where
    I: Iterator<Item = (&'a ValueType, &'a Value)> + Clone,
{
    let mut limits = crate::CanonicalLimits {
        value: crate::ValueVisitLimits {
            bytes: value_limit,
            ..Default::default()
        },
        ..Default::default()
    };
    let cost = crate::estimate_canonical_cost(table, inputs.clone(), limits, true)?;
    let roots = inputs.clone().count();
    let projection = crate::run_support::private_rows_bytes::<(&ValueType, &Value)>(roots, 0)?;
    reserve_canonical_cost(
        budget,
        cost,
        inputs.clone().map(|(_, value)| value_bytes(value)).sum(),
        projection,
    )?;
    let mut expected = Vec::new();
    expected
        .try_reserve_exact(roots)
        .map_err(|_| "canonical expected allocation failed")?;
    let mut values = Vec::new();
    values
        .try_reserve_exact(roots)
        .map_err(|_| "canonical references allocation failed")?;
    for (ty, value) in inputs {
        expected.push(ty.clone());
        values.push(value);
    }
    limits.copy_bytes = cost.copy_bytes;
    limits.temporary_bytes = cost.temporary_bytes;
    let candidate = crate::prepare_canonical_borrowed(table, &expected, &values, limits)?;
    candidate.materialize()
}
fn canonical_owned_arguments(
    table: &crate::TypeTable,
    schema: &[EntryPort],
    mut args: NamedValues,
    budget: &RunBudget,
    limit: usize,
) -> Result<NamedValues, String> {
    if args.len() != schema.len()
        || args
            .keys()
            .any(|id| !schema.iter().any(|port| port.id == *id))
    {
        return Err("canonical argument set differs from declared ports".into());
    }
    let mut limits = crate::CanonicalLimits {
        value: crate::ValueVisitLimits {
            bytes: limit,
            ..Default::default()
        },
        ..Default::default()
    };
    let cost = crate::estimate_canonical_cost(
        table,
        schema.iter().map(|port| (&port.ty, &args[&port.id])),
        limits,
        false,
    )?;
    let wrappers =
        crate::run_support::private_rows_bytes::<(PortId, ValueType, Value)>(schema.len(), 0)?;
    reserve_canonical_cost(budget, cost, args.values().map(value_bytes).sum(), wrappers)?;
    let expected = schema.iter().map(|p| p.ty.clone()).collect::<Vec<_>>();
    let values = schema
        .iter()
        .map(|p| args.remove(&p.id).expect("validated port"))
        .collect::<Vec<_>>();
    limits.copy_bytes = cost.copy_bytes;
    limits.temporary_bytes = cost.temporary_bytes;
    let output = crate::prepare_canonical_owned(table, &expected, values, limits)
        .map_err(|e| e.message)?
        .materialize()
        .map_err(|e| e.message)?;
    Ok(schema.iter().map(|p| p.id).zip(output).collect())
}

// Existing boundary callers separately retain value_bytes after normalization.
// Gate the full resulting capacity before creating recipes or copying payload,
// and charge the additional capacity now so that later logical retention does
// not omit spare String capacity or charge its existing logical bytes twice.
fn reserve_canonical_cost(
    budget: &RunBudget,
    cost: crate::CanonicalCost,
    logical_retained: usize,
    projection: usize,
) -> Result<(), String> {
    let allocation = cost
        .copy_bytes
        .checked_add(cost.temporary_bytes)
        .and_then(|n| n.checked_add(projection))
        .ok_or("canonical reservation overflow")?;
    let capacity_delta = cost.retained_bytes.saturating_sub(logical_retained);
    let reservation = allocation
        .checked_add(capacity_delta)
        .ok_or("canonical capacity reservation overflow")?;
    let complete = allocation
        .checked_add(cost.retained_bytes.max(logical_retained))
        .ok_or("canonical retained reservation overflow")?;
    if complete > budget.remaining_bytes() {
        return Err("execution retained data budget exhausted".into());
    }
    budget.retain(reservation)
}

fn clone_payload_bytes(value: &Value) -> usize {
    match value {
        Value::Str(v) | Value::Text(v) | Value::Name(v) | Value::Object(v) => v.len(),
        _ => 0,
    }
}

fn event_input<'a>(inputs: &'a HashMap<String, Value>, port: &EntryPort) -> Option<&'a Value> {
    inputs
        .iter()
        .find(|(key, _)| key.parse::<PortId>().ok() == Some(port.id))
        .map(|(_, value)| value)
        .or_else(|| inputs.get(&port.name))
}
