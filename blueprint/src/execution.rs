use std::collections::{HashMap, HashSet};
use std::io::{self, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;
use web_time::SystemTime;

use crate::graph::{Graph, Node, NodeId, NodeKind};
use crate::value::{Value, ValueType};

static NEXT_RUN_ID: AtomicU64 = AtomicU64::new(1);

/// Shared author/runtime duration validation; finite values can still overflow Duration.
pub fn checked_duration(seconds: f64) -> Result<Duration, String> {
    Duration::try_from_secs_f64(seconds)
        .map_err(|_| "duration must be non-negative, finite and representable".to_owned())
}

/// 记录一次节点执行，用于时间旅行调试。
#[derive(Clone, Debug)]
pub struct ExecutionRecord {
    pub timestamp: SystemTime,
    pub node_id: NodeId,
    pub inputs: HashMap<String, Value>,
    pub output_pin: String,
    pub output: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScreenMessage {
    pub text: String,
    pub color: [f32; 4],
    pub duration: Duration,
    pub key: Option<String>,
}

/// 运行时值推送接口，供编辑器显示 Live Values。
pub trait LiveValueListener: Send + Sync {
    fn on_value(&self, run_id: u64, node_id: &NodeId, pin: &str, value: &Value);
}

pub(crate) const MAX_RUN_STEPS: usize = 100_000;
pub(crate) const MAX_RETAINED_BYTES: usize = 16 * 1024 * 1024;
pub(crate) const MAX_VALUE_BYTES: usize = 1024 * 1024;
const MAX_RECORDS: usize = 4096;

/// Clones and nested graphs share cancellation and resource accounting.
#[derive(Clone, Debug)]
pub struct RunBudget {
    steps: Arc<AtomicUsize>,
    bytes: Arc<AtomicUsize>,
    cancelled: Arc<AtomicBool>,
    depth: usize,
}
impl Default for RunBudget {
    fn default() -> Self {
        Self {
            steps: Arc::new(AtomicUsize::new(MAX_RUN_STEPS)),
            bytes: Arc::new(AtomicUsize::new(MAX_RETAINED_BYTES)),
            cancelled: Arc::new(AtomicBool::new(false)),
            depth: 0,
        }
    }
}
impl RunBudget {
    pub fn with_limits(limits: crate::ExecutionLimits) -> Self {
        Self {
            steps: Arc::new(AtomicUsize::new(
                limits.steps.min(usize::MAX as u64) as usize
            )),
            bytes: Arc::new(AtomicUsize::new(limits.retained_bytes)),
            cancelled: Arc::new(AtomicBool::new(false)),
            depth: 0,
        }
    }
    pub fn remaining_steps(&self) -> usize {
        self.steps.load(Ordering::Relaxed)
    }
    pub fn remaining_bytes(&self) -> usize {
        self.bytes.load(Ordering::Relaxed)
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
    pub(crate) fn step(&self) -> Result<(), String> {
        if self.cancelled.load(Ordering::Relaxed) {
            return Err("execution cancelled".into());
        }
        self.steps
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
            .map(|_| ())
            .map_err(|_| "execution step budget exhausted".into())
    }
    pub(crate) fn retain(&self, bytes: usize) -> Result<(), String> {
        self.bytes
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                n.checked_sub(bytes)
            })
            .map(|_| ())
            .map_err(|_| "execution retained data budget exhausted".into())
    }
}
pub(crate) fn value_bytes(value: &Value) -> usize {
    match value {
        Value::Str(s) | Value::Text(s) | Value::Name(s) | Value::Object(s) => s.len(),
        Value::Array(value) => value.cost().bytes,
        Value::Struct(value) => value.cost().bytes,
        Value::Enum(value) => value.cost().bytes,
        _ => std::mem::size_of::<Value>(),
    }
}
fn check_value_size(bytes: usize) -> Result<(), String> {
    if bytes > MAX_VALUE_BYTES {
        Err("execution value size budget exhausted".into())
    } else {
        Ok(())
    }
}

fn cacheable_nodes(graph: &Graph) -> HashSet<NodeId> {
    let mut pending: HashMap<NodeId, usize> = graph
        .nodes
        .iter()
        .map(|(id, n)| (id.clone(), n.inputs.len()))
        .collect();
    let mut dependents: HashMap<&NodeId, Vec<&NodeId>> = HashMap::new();
    for (id, node) in &graph.nodes {
        for (source, _) in node.inputs.values() {
            dependents.entry(source).or_default().push(id);
        }
    }
    let mut ready: Vec<NodeId> = pending
        .iter()
        .filter(|(_, n)| **n == 0)
        .map(|(id, _)| id.clone())
        .collect();
    let mut pure = HashSet::new();
    while let Some(id) = ready.pop() {
        let node = &graph.nodes[&id];
        if matches!(
            node.kind,
            NodeKind::Const { .. }
                | NodeKind::Add
                | NodeKind::Mul
                | NodeKind::Conditional
                | NodeKind::FormatText { .. }
                | NodeKind::Append
        ) && node
            .inputs
            .values()
            .all(|(source, _)| pure.contains(source))
        {
            pure.insert(id.clone());
        }
        if let Some(children) = dependents.get(&id) {
            for child in children {
                if let Some(count) = pending.get_mut(*child) {
                    *count -= 1;
                    if *count == 0 {
                        ready.push((*child).clone());
                    }
                }
            }
        }
    }
    pure
}

/// Holds state for a single execution run.
#[derive(Clone, Debug)]
pub struct ExecutionContext {
    pub run_id: u64,
    pub budget: RunBudget,
    pub inputs: HashMap<String, Value>,
    pub outputs: HashMap<String, Value>,
    pub cache: HashMap<(NodeId, String), Value>,
    pub call_stack: Vec<NodeId>,
    pub breakpoints: HashSet<NodeId>,
    pub debug_mode: bool,
    pub event_inbox: HashMap<String, Value>,
    pub async_inbox: HashMap<String, Value>,
    pub log: Vec<ExecutionRecord>,
    pub console_messages: Vec<String>,
    /// Control-flow nodes visited in execution order.
    pub flow_trace: Vec<NodeId>,
    /// Delays requested by the graph, retained for diagnostics and tests.
    pub scheduled_delays: Vec<Duration>,
    pub screen_messages: Vec<ScreenMessage>,
    /// ProgramInvocation routes messages through typed Host; the legacy
    /// Executor retains its original stdout behavior by default.
    #[doc(hidden)]
    pub route_runtime_messages: bool,
    #[doc(hidden)]
    pub resolved_inputs: Option<(NodeId, HashMap<String, Value>)>,
}

impl ExecutionContext {
    pub fn new() -> Self {
        Self {
            run_id: NEXT_RUN_ID.fetch_add(1, Ordering::Relaxed),
            budget: RunBudget::default(),
            inputs: HashMap::new(),
            outputs: HashMap::new(),
            cache: HashMap::new(),
            call_stack: Vec::new(),
            breakpoints: HashSet::new(),
            debug_mode: false,
            event_inbox: HashMap::new(),
            async_inbox: HashMap::new(),
            log: Vec::new(),
            console_messages: Vec::new(),
            flow_trace: Vec::new(),
            scheduled_delays: Vec::new(),
            screen_messages: Vec::new(),
            route_runtime_messages: false,
            resolved_inputs: None,
        }
    }

    pub fn push_event(&mut self, name: impl Into<String>, value: Value) {
        self.event_inbox.insert(name.into(), value);
    }

    pub fn push_async_result(&mut self, key: impl Into<String>, value: Value) {
        self.async_inbox.insert(key.into(), value);
    }

    fn push_screen_message(&mut self, message: ScreenMessage) {
        if let Some(key) = message.key.as_deref()
            && let Some(existing) = self
                .screen_messages
                .iter_mut()
                .find(|existing| existing.key.as_deref() == Some(key))
        {
            *existing = message;
            return;
        }
        if self.screen_messages.len() < MAX_RECORDS {
            self.screen_messages.push(message);
        }
    }
}

/// Resumable state for execution-pin-driven graphs.
#[derive(Clone, Debug, PartialEq)]
pub struct FlowExecution {
    next_node: Option<NodeId>,
    delay_remaining: Option<Duration>,
    last_value: Value,
    steps: usize,
}

impl FlowExecution {
    pub fn new(entry: impl Into<NodeId>) -> Self {
        Self {
            next_node: Some(entry.into()),
            delay_remaining: None,
            last_value: Value::None,
            steps: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum FlowStatus {
    Delayed(Duration),
    Complete(Value),
}

impl Default for ExecutionContext {
    fn default() -> Self {
        Self::new()
    }
}

/// Decision returned by a debugger when execution pauses at a node.
#[derive(Debug, PartialEq)]
pub enum DebugDecision {
    Continue,
    StepInto,
    StepOver,
    StepOut,
    Quit,
    PrintLocals,
}

#[derive(Debug, Clone)]
enum StepAction {
    PauseNext,
    Over(usize),
    Out(usize),
}

/// Debugger interface so different front-ends can control execution.
pub trait Debugger: Send + Sync {
    fn on_paused(&self, node_id: &NodeId, ctx: &ExecutionContext) -> DebugDecision;
    fn on_node_executed(&self, node_id: &NodeId, value: &Value);
}

/// Core interpreter capable of running a graph and honoring debugger requests.
pub struct Executor<'a> {
    graph: &'a Graph,
    debugger: Option<&'a dyn Debugger>,
    listeners: Vec<&'a dyn LiveValueListener>,
    step_action: Option<StepAction>,
    pub want_quit: bool,
    cacheable: HashSet<NodeId>,
}

impl<'a> Executor<'a> {
    pub fn new(graph: &'a Graph) -> Self {
        Self {
            graph,
            debugger: None,
            listeners: Vec::new(),
            step_action: None,
            want_quit: false,
            cacheable: cacheable_nodes(graph),
        }
    }

    pub fn with_debugger(mut self, dbg: &'a dyn Debugger) -> Self {
        self.debugger = Some(dbg);
        self
    }

    pub fn with_live_listener(mut self, listener: &'a dyn LiveValueListener) -> Self {
        self.listeners.push(listener);
        self
    }

    pub fn request_step_into(&mut self) {
        self.step_action = Some(StepAction::PauseNext);
    }

    pub fn request_step_over(&mut self, current_depth: usize) {
        self.step_action = Some(StepAction::Over(current_depth));
    }

    pub fn request_step_out(&mut self, current_depth: usize) {
        self.step_action = Some(StepAction::Out(current_depth));
    }

    /// Advances an execution-pin graph without blocking the caller. A Delay
    /// returns `Delayed`; call this method again with elapsed time to resume.
    pub fn advance_flow(
        &mut self,
        execution: &mut FlowExecution,
        ctx: &mut ExecutionContext,
        elapsed: Duration,
    ) -> Result<FlowStatus, String> {
        self.graph.validate()?;
        ctx.budget.step()?;
        ctx.cache.clear();
        if let Some(remaining) = execution.delay_remaining {
            if elapsed < remaining {
                let remaining = remaining - elapsed;
                execution.delay_remaining = Some(remaining);
                return Ok(FlowStatus::Delayed(remaining));
            }
            execution.delay_remaining = None;
        }

        while let Some(node_id) = execution.next_node.take() {
            ctx.budget.step()?;
            execution.steps += 1;
            let node = self
                .graph
                .nodes
                .get(&node_id)
                .ok_or_else(|| format!("control-flow node not found: {node_id}"))?;
            if ctx.flow_trace.len() < MAX_RECORDS {
                ctx.budget.retain(node_id.len())?;
                ctx.flow_trace.push(node_id.clone());
            }

            let next_pin = match &node.kind {
                NodeKind::BeginPlay => "then",
                NodeKind::Branch => {
                    let mut inputs = HashMap::new();
                    let condition = self.read_input(node, "condition", ctx, &mut inputs)?;
                    match condition.cast_to(ValueType::Bool) {
                        Some(Value::Bool(true)) => "true",
                        Some(Value::Bool(false)) => "false",
                        _ => return Err(format!("Branch expects bool on {}.condition", node.id)),
                    }
                }
                NodeKind::Delay => {
                    let mut inputs = HashMap::new();
                    let duration = self
                        .read_input(node, "duration", ctx, &mut inputs)?
                        .as_f64()
                        .ok_or_else(|| format!("Delay expects number on {}.duration", node.id))?;
                    if !duration.is_finite() || duration < 0.0 {
                        return Err(format!(
                            "Delay duration must be finite and non-negative on {}",
                            node.id
                        ));
                    }
                    execution.next_node = node.execution_outputs.get("completed").cloned();
                    let duration = checked_duration(duration)?;
                    if !duration.is_zero() {
                        execution.delay_remaining = Some(duration);
                        if ctx.scheduled_delays.len() < MAX_RECORDS {
                            ctx.scheduled_delays.push(duration);
                        }
                        return Ok(FlowStatus::Delayed(duration));
                    }
                    continue;
                }
                NodeKind::ConsoleLog { .. } | NodeKind::PrintString => {
                    execution.last_value = self.eval_node(&node_id, ctx)?;
                    "then"
                }
                _ => return Err(format!("node {} cannot execute through flow pins", node.id)),
            };
            execution.next_node = node.execution_outputs.get(next_pin).cloned();
        }

        Ok(FlowStatus::Complete(execution.last_value.clone()))
    }

    pub fn eval_node(
        &mut self,
        node_id: &NodeId,
        ctx: &mut ExecutionContext,
    ) -> Result<Value, String> {
        ctx.budget.step()?;
        if ctx.call_stack.is_empty() {
            self.graph.validate()?;
            ctx.cache.clear();
        }
        if ctx.budget.depth >= 64 || ctx.call_stack.contains(node_id) {
            return Err("data evaluation cycle or depth limit exceeded".into());
        }
        let node = self
            .graph
            .nodes
            .get(node_id)
            .ok_or_else(|| format!("node not found: {}", node_id))?;
        let out_pin = node
            .outputs
            .first()
            .cloned()
            .unwrap_or_else(|| "out".into());

        if self.cacheable.contains(node_id)
            && let Some(v) = ctx.cache.get(&(node_id.clone(), out_pin.clone()))
        {
            return Ok(v.clone());
        }

        let depth_before = ctx.call_stack.len();

        if ctx.debug_mode {
            let mut should_pause = false;
            if ctx.breakpoints.contains(node_id) {
                should_pause = true;
            } else if let Some(action) = &self.step_action {
                should_pause = match action {
                    StepAction::PauseNext => true,
                    StepAction::Over(target) => depth_before <= *target,
                    StepAction::Out(target) => depth_before < *target,
                };
            }
            if should_pause && let Some(dbg) = self.debugger {
                loop {
                    match dbg.on_paused(node_id, ctx) {
                        DebugDecision::Continue => {
                            self.step_action = None;
                            break;
                        }
                        DebugDecision::StepInto => {
                            self.step_action = Some(StepAction::PauseNext);
                            break;
                        }
                        DebugDecision::StepOver => {
                            self.step_action = Some(StepAction::Over(depth_before));
                            break;
                        }
                        DebugDecision::StepOut => {
                            self.step_action = Some(StepAction::Out(depth_before));
                            break;
                        }
                        DebugDecision::PrintLocals => continue,
                        DebugDecision::Quit => {
                            self.want_quit = true;
                            return Err("user quit".into());
                        }
                    }
                }
            }
        }

        ctx.call_stack.push(node_id.clone());
        let mut inspected_inputs: HashMap<String, Value> = HashMap::new();

        ctx.budget.depth += 1;
        let result = self.eval_node_inner(node, ctx, &mut inspected_inputs);
        ctx.budget.depth -= 1;

        ctx.call_stack.pop();

        if let Ok(ref val) = result {
            check_value_size(value_bytes(val))?;
            if self.cacheable.contains(node_id) {
                ctx.budget.retain(
                    value_bytes(val)
                        .saturating_add(node_id.len())
                        .saturating_add(out_pin.len()),
                )?;
                ctx.cache
                    .insert((node_id.clone(), out_pin.clone()), val.clone());
            }
            if ctx.log.len() < MAX_RECORDS {
                let bytes = inspected_inputs.iter().fold(
                    value_bytes(val)
                        .saturating_add(node_id.len())
                        .saturating_add(out_pin.len()),
                    |n, (key, v)| n.saturating_add(key.len()).saturating_add(value_bytes(v)),
                );
                ctx.budget.retain(bytes)?;
                ctx.log.push(ExecutionRecord {
                    timestamp: SystemTime::now(),
                    node_id: node_id.clone(),
                    inputs: inspected_inputs.clone(),
                    output_pin: out_pin.clone(),
                    output: val.clone(),
                });
            }
            if let Some(dbg) = self.debugger {
                dbg.on_node_executed(node_id, val);
            }
            for listener in &self.listeners {
                listener.on_value(ctx.run_id, node_id, &out_pin, val);
            }
        }

        result
    }

    /// Shared node semantics for the resumable interpreter after iterative input resolution.
    pub(crate) fn compute_resolved(
        graph: &'a Graph,
        node: &Node,
        ctx: &mut ExecutionContext,
        inputs: HashMap<String, Value>,
    ) -> Result<Value, String> {
        ctx.resolved_inputs = Some((node.id.clone(), inputs));
        let mut executor = Self {
            graph,
            debugger: None,
            listeners: Vec::new(),
            step_action: None,
            want_quit: false,
            cacheable: HashSet::new(),
        };
        let result = executor.eval_node_inner(node, ctx, &mut HashMap::new());
        ctx.resolved_inputs = None;
        result
    }
    #[inline(never)]
    pub(crate) fn eval_node_inner(
        &mut self,
        node: &Node,
        ctx: &mut ExecutionContext,
        inspected_inputs: &mut HashMap<String, Value>,
    ) -> Result<Value, String> {
        if matches!(
            node.kind,
            NodeKind::Add
                | NodeKind::Mul
                | NodeKind::Compare { .. }
                | NodeKind::Subtract
                | NodeKind::Divide
                | NodeKind::Equal
                | NodeKind::Less
        ) {
            self.eval_numeric_inner(node, ctx, inspected_inputs)
        } else {
            self.eval_node_other_inner(node, ctx, inspected_inputs)
        }
    }
    #[inline(never)]
    fn eval_numeric_inner(
        &mut self,
        node: &Node,
        ctx: &mut ExecutionContext,
        inspected_inputs: &mut HashMap<String, Value>,
    ) -> Result<Value, String> {
        match &node.kind {
            NodeKind::Add => {
                let lhs = self.read_input(node, "lhs", ctx, inspected_inputs)?;
                let rhs = self.read_input(node, "rhs", ctx, inspected_inputs)?;
                if let (Some(a), Some(b)) = (lhs.as_i64(), rhs.as_i64()) {
                    a.checked_add(b)
                        .map(Value::Int)
                        .ok_or_else(|| "integer addition overflow".into())
                } else if let (Some(a), Some(b)) = (lhs.as_f64(), rhs.as_f64()) {
                    Ok(Value::Float(a + b))
                } else {
                    Err("Add expects numeric inputs".into())
                }
            }
            NodeKind::Mul => {
                let lhs = self.read_input(node, "lhs", ctx, inspected_inputs)?;
                let rhs = self.read_input(node, "rhs", ctx, inspected_inputs)?;
                if let (Some(a), Some(b)) = (lhs.as_i64(), rhs.as_i64()) {
                    a.checked_mul(b)
                        .map(Value::Int)
                        .ok_or_else(|| "integer multiplication overflow".into())
                } else if let (Some(a), Some(b)) = (lhs.as_f64(), rhs.as_f64()) {
                    Ok(Value::Float(a * b))
                } else {
                    Err("Mul expects numeric inputs".into())
                }
            }
            NodeKind::Compare { mode } => {
                let lhs = self.read_input(node, "lhs", ctx, inspected_inputs)?;
                let rhs = self.read_input(node, "rhs", ctx, inspected_inputs)?;
                let order = match (&lhs, &rhs) {
                    (Value::Int(a), Value::Int(b)) => Some(a.cmp(b)),
                    _ => match (lhs.as_f64(), rhs.as_f64()) {
                        (Some(a), Some(b)) if a.is_finite() && b.is_finite() => a.partial_cmp(&b),
                        _ => None,
                    },
                };
                use blueprint_definition::CompareMode::*;
                let equality =
                    order.map_or_else(|| lhs == rhs, |order| order == std::cmp::Ordering::Equal);
                let result = match mode {
                    Equal => equality,
                    NotEqual => !equality,
                    Less => {
                        order.ok_or("Compare order expects finite compatible numbers")?
                            == std::cmp::Ordering::Less
                    }
                    LessEqual => {
                        order.ok_or("Compare order expects finite compatible numbers")?
                            != std::cmp::Ordering::Greater
                    }
                    Greater => {
                        order.ok_or("Compare order expects finite compatible numbers")?
                            == std::cmp::Ordering::Greater
                    }
                    GreaterEqual => {
                        order.ok_or("Compare order expects finite compatible numbers")?
                            != std::cmp::Ordering::Less
                    }
                };
                Ok(Value::Bool(result))
            }
            NodeKind::Subtract | NodeKind::Divide | NodeKind::Equal | NodeKind::Less => {
                let lhs = self.read_input(node, "lhs", ctx, inspected_inputs)?;
                let rhs = self.read_input(node, "rhs", ctx, inspected_inputs)?;
                match node.kind {
                    NodeKind::Equal => Ok(Value::Bool(lhs == rhs)),
                    NodeKind::Less => Ok(Value::Bool(
                        lhs.as_f64().ok_or("Less expects numeric lhs")?
                            < rhs.as_f64().ok_or("Less expects numeric rhs")?,
                    )),
                    NodeKind::Subtract => {
                        if let (Some(a), Some(b)) = (lhs.as_i64(), rhs.as_i64()) {
                            a.checked_sub(b)
                                .map(Value::Int)
                                .ok_or("integer subtraction overflow".into())
                        } else {
                            let value = lhs.as_f64().ok_or("Subtract expects numeric lhs")?
                                - rhs.as_f64().ok_or("Subtract expects numeric rhs")?;
                            if !value.is_finite() {
                                return Err("nonfinite subtraction".into());
                            }
                            Ok(Value::Float(value))
                        }
                    }
                    _ => {
                        let denominator = rhs.as_f64().ok_or("Divide expects numeric rhs")?;
                        if denominator == 0.0 {
                            return Err("division by zero".into());
                        }
                        let value = lhs.as_f64().ok_or("Divide expects numeric lhs")? / denominator;
                        if !value.is_finite() {
                            return Err("nonfinite division".into());
                        }
                        Ok(Value::Float(value))
                    }
                }
            }
            _ => Err("node is not a numeric operation".into()),
        }
    }
    #[inline(never)]
    fn eval_node_other_inner(
        &mut self,
        node: &Node,
        ctx: &mut ExecutionContext,
        inspected_inputs: &mut HashMap<String, Value>,
    ) -> Result<Value, String> {
        match &node.kind {
            NodeKind::GetLocal { .. } | NodeKind::SetLocal { .. } => {
                Err("lexical locals require ProgramInvocation frames".into())
            }
            NodeKind::ArrayMake { .. }
            | NodeKind::ArrayGet { .. }
            | NodeKind::ArraySet { .. }
            | NodeKind::StructMake { .. }
            | NodeKind::StructGet { .. }
            | NodeKind::StructSet { .. }
            | NodeKind::EnumConst { .. }
            | NodeKind::EnumIs { .. }
            | NodeKind::ForEach { .. } => {
                Err("controlled collection operations require ProgramInvocation/type table".into())
            }

            NodeKind::BeginPlay | NodeKind::Branch | NodeKind::Delay => Err(format!(
                "node {} requires execution-pin evaluation",
                node.id
            )),
            NodeKind::Input { name, .. } => ctx
                .inputs
                .get(name)
                .cloned()
                .ok_or_else(|| format!("missing input {}", name)),
            NodeKind::Const { value } => Ok(value.clone()),
            NodeKind::Add
            | NodeKind::Mul
            | NodeKind::Compare { .. }
            | NodeKind::Subtract
            | NodeKind::Divide
            | NodeKind::Equal
            | NodeKind::Less => Err("numeric dispatch requires narrow helper".into()),
            NodeKind::Not => {
                let value = self.read_input(node, "in", ctx, inspected_inputs)?;
                let Some(Value::Bool(value)) = value.cast_to(ValueType::Bool) else {
                    return Err("Not expects boolean".into());
                };
                Ok(Value::Bool(!value))
            }
            NodeKind::Cast { ty } => {
                let value = self.read_input(node, "in", ctx, inspected_inputs)?;
                value
                    .cast_to(*ty)
                    .ok_or_else(|| "conversion is incompatible".into())
            }
            NodeKind::GetVariable { .. }
            | NodeKind::SetVariable { .. }
            | NodeKind::SelfValue
            | NodeKind::OwnerValue
            | NodeKind::GetBinding { .. }
            | NodeKind::HostQuery { .. }
            | NodeKind::HostCommand { .. }
            | NodeKind::HostTask { .. }
            | NodeKind::EmitEvent { .. }
            | NodeKind::WaitEvent { .. }
            | NodeKind::Yield
            | NodeKind::CallFunction { .. }
            | NodeKind::CallTask { .. }
            | NodeKind::PublicCall { .. }
            | NodeKind::GetPublicProperty { .. }
            | NodeKind::SubscribePublicSignal { .. }
            | NodeKind::Return { .. } => {
                Err("typed program node requires ProgramInvocation and Host".into())
            }
            NodeKind::Conditional => {
                let cond = self.read_input(node, "condition", ctx, inspected_inputs)?;
                let cond_bool = cond.cast_to(ValueType::Bool).ok_or_else(|| {
                    format!("Conditional expects bool, got {:?}", cond.value_type())
                })?;
                let branch_pin = match cond_bool {
                    Value::Bool(true) => "true",
                    Value::Bool(false) => "false",
                    _ => unreachable!(),
                };
                self.read_input(node, branch_pin, ctx, inspected_inputs)
            }
            NodeKind::Loop => {
                let count_value = self.read_input(node, "count", ctx, inspected_inputs)?;
                let iterations = count_value
                    .cast_to(ValueType::Int)
                    .and_then(|v| v.as_i64())
                    .ok_or_else(|| "Loop count must be int".to_string())?;
                let mut last = Value::None;
                for _ in 0..iterations {
                    ctx.budget.step()?;
                    ctx.cache.clear();
                    last = self.read_input(node, "body", ctx, inspected_inputs)?;
                }
                Ok(last)
            }
            NodeKind::Event { name, .. } => ctx
                .event_inbox
                .remove(name)
                .ok_or_else(|| format!("event {} not available", name)),
            NodeKind::AsyncWait { key, .. } => ctx
                .async_inbox
                .remove(key)
                .ok_or_else(|| format!("async result {} not ready", key)),
            NodeKind::SubGraph {
                graph,
                entry,
                input_map,
                ..
            } => {
                let mut sub_ctx = ExecutionContext::new();
                sub_ctx.run_id = ctx.run_id;
                sub_ctx.budget = ctx.budget.clone();
                for (local_pin, remote_input) in input_map.iter() {
                    let value = self.read_input(node, local_pin, ctx, inspected_inputs)?;
                    sub_ctx.inputs.insert(remote_input.clone(), value);
                }
                let mut sub_executor = Executor::new(graph.as_ref());
                let value = sub_executor.eval_node(entry, &mut sub_ctx)?;
                // Propagate log for replay
                ctx.log.extend(
                    sub_ctx
                        .log
                        .into_iter()
                        .take(MAX_RECORDS.saturating_sub(ctx.log.len())),
                );
                ctx.console_messages.extend(
                    sub_ctx
                        .console_messages
                        .into_iter()
                        .take(MAX_RECORDS.saturating_sub(ctx.console_messages.len())),
                );
                ctx.screen_messages.extend(
                    sub_ctx
                        .screen_messages
                        .into_iter()
                        .take(MAX_RECORDS.saturating_sub(ctx.screen_messages.len())),
                );
                Ok(value)
            }
            NodeKind::Output { name, .. } => {
                let value = self.read_input(node, "in", ctx, inspected_inputs)?;
                check_value_size(value_bytes(&value))?;
                ctx.budget
                    .retain(value_bytes(&value).saturating_add(name.len()))?;
                ctx.outputs.insert(name.clone(), value.clone());
                Ok(value)
            }
            NodeKind::ConsoleLog { prefix } => {
                let value = self.read_input(node, "in", ctx, inspected_inputs)?;
                check_value_size(
                    value_bytes(&value).saturating_add(prefix.as_ref().map_or(0, String::len)),
                )?;
                let msg = match prefix {
                    Some(prefix) => format!("{}{}", prefix, value.to_string_lossy()),
                    None => value.to_string_lossy(),
                };
                ctx.budget.retain(msg.len())?;
                if !ctx.route_runtime_messages {
                    let mut stdout = io::stdout();
                    writeln!(stdout, "{}", msg).ok();
                    stdout.flush().ok();
                }
                if ctx.console_messages.len() < MAX_RECORDS {
                    ctx.console_messages.push(msg);
                }
                Ok(value)
            }
            NodeKind::PrintString => {
                let value = self.read_input(node, "in", ctx, inspected_inputs)?;
                check_value_size(value_bytes(&value))?;
                let message = value.to_string_lossy();
                let print_to_screen = self
                    .read_input(node, "print_to_screen", ctx, inspected_inputs)?
                    .cast_to(ValueType::Bool);
                let print_to_log = self
                    .read_input(node, "print_to_log", ctx, inspected_inputs)?
                    .cast_to(ValueType::Bool);
                let text_color = self.read_input(node, "text_color", ctx, inspected_inputs)?;
                let duration = self
                    .read_input(node, "duration", ctx, inspected_inputs)?
                    .as_f64()
                    .ok_or_else(|| {
                        format!("Print String expects number on {}.duration", node.id)
                    })?;
                let key = self.read_input(node, "key", ctx, inspected_inputs)?;
                let print_to_screen = matches!(print_to_screen, Some(Value::Bool(true)));
                let print_to_log = matches!(print_to_log, Some(Value::Bool(true)));
                let Value::Color(text_color) = text_color else {
                    return Err(format!(
                        "Print String expects color on {}.text_color",
                        node.id
                    ));
                };
                let key = match key {
                    Value::Name(key) | Value::Str(key) if !key.is_empty() => Some(key),
                    Value::Name(_) | Value::Str(_) => None,
                    _ => return Err(format!("Print String expects name on {}.key", node.id)),
                };
                let duration = checked_duration(duration)?;
                ctx.budget.retain(message.len().saturating_mul(2))?;
                if print_to_log {
                    if !ctx.route_runtime_messages {
                        let mut stdout = io::stdout();
                        writeln!(stdout, "{}", message).ok();
                        stdout.flush().ok();
                    }
                    if ctx.console_messages.len() < MAX_RECORDS {
                        ctx.console_messages.push(message.clone());
                    }
                }
                if print_to_screen {
                    ctx.push_screen_message(ScreenMessage {
                        text: message,
                        color: text_color,
                        duration,
                        key,
                    });
                }
                Ok(value)
            }
            NodeKind::FormatText { arguments } => {
                let mut text = self
                    .read_input(node, "format", ctx, inspected_inputs)?
                    .to_string_lossy();
                check_value_size(text.len())?;
                for index in 0..*arguments {
                    ctx.budget.step()?;
                    let value = self
                        .read_input(node, &format!("arg{index}"), ctx, inspected_inputs)?
                        .to_string_lossy();
                    let placeholder = format!("{{{index}}}");
                    check_value_size(
                        text.len().saturating_add(
                            text.matches(&placeholder)
                                .count()
                                .saturating_mul(value.len()),
                        ),
                    )?;
                    text = text.replace(&placeholder, &value);
                }
                Ok(Value::Str(text))
            }
            NodeKind::Append => {
                let a = self
                    .read_input(node, "a", ctx, inspected_inputs)?
                    .to_string_lossy();
                let b = self
                    .read_input(node, "b", ctx, inspected_inputs)?
                    .to_string_lossy();
                check_value_size(a.len().saturating_add(b.len()))?;
                Ok(Value::Str(format!("{a}{b}")))
            }
        }
    }

    fn read_input(
        &mut self,
        node: &Node,
        pin: &str,
        ctx: &mut ExecutionContext,
        inspected_inputs: &mut HashMap<String, Value>,
    ) -> Result<Value, String> {
        let expected = node.input_type(pin);
        if let Some((owner, inputs)) = &ctx.resolved_inputs {
            if owner == &node.id {
                let value = inputs
                    .get(pin)
                    .cloned()
                    .ok_or_else(|| format!("resolved input missing {}.{pin}", node.id))?;
                inspected_inputs.insert(pin.into(), value.clone());
                return Ok(value);
            }
        }
        let value = if let Some((from_node, from_pin)) = node.inputs.get(pin) {
            if self
                .graph
                .nodes
                .get(from_node)
                .is_none_or(|source| !source.outputs.contains(from_pin))
            {
                return Err(format!("unsupported value output {from_node}.{from_pin}"));
            }
            let upstream = self.eval_node(from_node, ctx)?;
            self.cast_value(upstream, expected).ok_or_else(|| {
                format!(
                    "failed to cast value into {:?} for {}.{}",
                    expected, node.id, pin
                )
            })?
        } else if expected == ValueType::Any {
            Value::None
        } else {
            return Err(format!("pin '{}' not connected on node {}", pin, node.id));
        };
        check_value_size(value_bytes(&value))?;
        inspected_inputs.insert(pin.to_string(), value.clone());
        Ok(value)
    }

    fn cast_value(&self, value: Value, target: ValueType) -> Option<Value> {
        if target == ValueType::Any {
            Some(value)
        } else if target.can_cast_from(value.value_type()) {
            value.cast_to(target)
        } else {
            None
        }
    }
}

/// Utility to build a demo graph: (a + b) -> result output.
pub fn build_sample_graph() -> Graph {
    let mut g = Graph::new();

    let mut n1 = Node::new(
        "n1",
        NodeKind::Input {
            name: "a".into(),
            ty: ValueType::Int,
        },
    );
    n1.label = Some("Input a".into());

    let mut n2 = Node::new(
        "n2",
        NodeKind::Input {
            name: "b".into(),
            ty: ValueType::Int,
        },
    );
    n2.label = Some("Input b".into());

    let mut n3 = Node::new("n3", NodeKind::Add);
    n3.label = Some("Add".into());

    let mut n4 = Node::new(
        "n4",
        NodeKind::Output {
            name: "result".into(),
            expected: ValueType::Any,
        },
    );
    n4.label = Some("Output".into());

    g.add_node(n1);
    g.add_node(n2);
    g.add_node(n3);
    g.add_node(n4);

    g.connect("n1", "out", "n3", "lhs").unwrap();
    g.connect("n2", "out", "n3", "rhs").unwrap();
    g.connect("n3", "sum", "n4", "in").unwrap();

    g
}

#[cfg(test)]
mod tests {
    use super::*;

    struct StepDebugger {
        steps: std::sync::Mutex<Vec<NodeId>>,
    }

    impl Debugger for StepDebugger {
        fn on_paused(&self, node_id: &NodeId, _ctx: &ExecutionContext) -> DebugDecision {
            self.steps.lock().unwrap().push(node_id.clone());
            DebugDecision::StepInto
        }

        fn on_node_executed(&self, _node_id: &NodeId, _value: &Value) {}
    }

    #[test]
    fn evaluates_add_graph() {
        let graph = build_sample_graph();
        let mut ctx = ExecutionContext::default();
        ctx.inputs.insert("a".into(), Value::Int(3));
        ctx.inputs.insert("b".into(), Value::Int(7));

        let mut executor = Executor::new(&graph);
        let result = executor.eval_node(&"n4".into(), &mut ctx).unwrap();
        assert_eq!(result, Value::Int(10));
        assert_eq!(ctx.outputs.get("result"), Some(&Value::Int(10)));
        assert_eq!(ctx.log.len(), 4);
    }

    #[test]
    fn honors_breakpoints() {
        let graph = build_sample_graph();
        let mut ctx = ExecutionContext::default();
        ctx.inputs.insert("a".into(), Value::Int(2));
        ctx.inputs.insert("b".into(), Value::Int(5));
        ctx.debug_mode = true;
        ctx.breakpoints.insert("n3".into());

        struct BreakpointDebugger;
        impl Debugger for BreakpointDebugger {
            fn on_paused(&self, node_id: &NodeId, _ctx: &ExecutionContext) -> DebugDecision {
                assert_eq!(node_id, "n3");
                DebugDecision::Continue
            }

            fn on_node_executed(&self, _node_id: &NodeId, _value: &Value) {}
        }

        let dbg = BreakpointDebugger;
        let mut executor = Executor::new(&graph).with_debugger(&dbg);
        let result = executor.eval_node(&"n4".into(), &mut ctx).unwrap();
        assert_eq!(result, Value::Int(7));
    }

    #[test]
    fn supports_step_into() {
        let graph = build_sample_graph();
        let mut ctx = ExecutionContext::default();
        ctx.inputs.insert("a".into(), Value::Int(1));
        ctx.inputs.insert("b".into(), Value::Int(4));
        ctx.debug_mode = true;

        let dbg = StepDebugger {
            steps: std::sync::Mutex::new(Vec::new()),
        };

        let mut executor = Executor::new(&graph).with_debugger(&dbg);
        executor.request_step_into();
        assert_eq!(
            executor.eval_node(&"n4".into(), &mut ctx).unwrap(),
            Value::Int(5)
        );
        let steps = dbg.steps.lock().unwrap();
        assert!(steps.contains(&"n4".into()));
        assert!(steps.contains(&"n1".into()));
        assert!(steps.contains(&"n2".into()));
        assert!(steps.contains(&"n3".into()));
    }

    #[test]
    fn conditional_node_selects_branch() {
        let mut graph = Graph::new();
        graph.add_node(Node::new(
            "input",
            NodeKind::Input {
                name: "flag".into(),
                ty: ValueType::Bool,
            },
        ));
        graph.add_node(Node::new(
            "true",
            NodeKind::Const {
                value: Value::Int(10),
            },
        ));
        graph.add_node(Node::new(
            "false",
            NodeKind::Const {
                value: Value::Int(20),
            },
        ));
        graph.add_node(Node::new("cond", NodeKind::Conditional));
        graph.add_node(Node::new(
            "out",
            NodeKind::Output {
                name: "result".into(),
                expected: ValueType::Any,
            },
        ));

        graph.connect("input", "out", "cond", "condition").unwrap();
        graph.connect("true", "out", "cond", "true").unwrap();
        graph.connect("false", "out", "cond", "false").unwrap();
        graph.connect("cond", "out", "out", "in").unwrap();

        let mut ctx = ExecutionContext::default();
        ctx.inputs.insert("flag".into(), Value::Bool(true));
        let mut executor = Executor::new(&graph);
        let value = executor.eval_node(&"out".into(), &mut ctx).unwrap();
        assert_eq!(value, Value::Int(10));

        let mut ctx_false = ExecutionContext::default();
        ctx_false.inputs.insert("flag".into(), Value::Bool(false));
        let mut executor = Executor::new(&graph);
        let value = executor.eval_node(&"out".into(), &mut ctx_false).unwrap();
        assert_eq!(value, Value::Int(20));
    }

    #[test]
    fn loop_node_repeats_body() {
        let mut graph = Graph::new();
        graph.add_node(Node::new(
            "count",
            NodeKind::Const {
                value: Value::Int(3),
            },
        ));
        graph.add_node(Node::new(
            "value",
            NodeKind::Const {
                value: Value::Int(7),
            },
        ));
        graph.add_node(Node::new("loop", NodeKind::Loop));
        graph.add_node(Node::new(
            "out",
            NodeKind::Output {
                name: "result".into(),
                expected: ValueType::Any,
            },
        ));

        graph.connect("count", "out", "loop", "count").unwrap();
        graph.connect("value", "out", "loop", "body").unwrap();
        graph.connect("loop", "out", "out", "in").unwrap();

        let mut executor = Executor::new(&graph);
        let mut ctx = ExecutionContext::default();
        let result = executor.eval_node(&"out".into(), &mut ctx).unwrap();
        assert_eq!(result, Value::Int(7));
        assert_eq!(ctx.log.iter().filter(|r| r.node_id == "loop").count(), 1);
    }

    #[test]
    fn event_node_reads_inbox() {
        let mut graph = Graph::new();
        graph.add_node(Node::new(
            "event",
            NodeKind::Event {
                name: "tick".into(),
                ty: ValueType::Int,
            },
        ));
        graph.add_node(Node::new(
            "out",
            NodeKind::Output {
                name: "result".into(),
                expected: ValueType::Any,
            },
        ));
        graph.connect("event", "out", "out", "in").unwrap();

        let mut ctx = ExecutionContext::default();
        ctx.push_event("tick", Value::Int(42));
        let mut executor = Executor::new(&graph);
        let result = executor.eval_node(&"out".into(), &mut ctx).unwrap();
        assert_eq!(result, Value::Int(42));
    }

    #[test]
    fn console_log_node_records_message() {
        let mut graph = Graph::new();
        graph.add_node(Node::new(
            "value",
            NodeKind::Const {
                value: Value::Int(11),
            },
        ));
        graph.add_node(Node::new(
            "log",
            NodeKind::ConsoleLog {
                prefix: Some("Value: ".into()),
            },
        ));
        graph.add_node(Node::new(
            "out",
            NodeKind::Output {
                name: "result".into(),
                expected: ValueType::Any,
            },
        ));

        graph.connect("value", "out", "log", "in").unwrap();
        graph.connect("log", "out", "out", "in").unwrap();

        let mut ctx = ExecutionContext::default();
        let mut executor = Executor::new(&graph);
        let value = executor.eval_node(&"out".into(), &mut ctx).unwrap();

        assert_eq!(value, Value::Int(11));
        assert_eq!(ctx.outputs.get("result"), Some(&Value::Int(11)));
        assert_eq!(ctx.console_messages, vec!["Value: 11".to_string()]);
    }

    #[test]
    fn print_string_routes_log_and_replaces_screen_message_by_key() {
        let mut graph = Graph::new();
        for (id, text) in [("first", "Health: 100"), ("second", "Health: 90")] {
            let value_id = format!("{id}_value");
            graph.add_node(Node::new(
                &value_id,
                NodeKind::Const {
                    value: Value::Str(text.into()),
                },
            ));
            graph.add_node(Node::new(id, NodeKind::PrintString));
            graph.connect(&value_id, "out", id, "in").unwrap();
            for (pin, suffix, value) in [
                ("print_to_screen", "screen", Value::Bool(true)),
                ("print_to_log", "log", Value::Bool(false)),
                ("text_color", "color", Value::Color([1.0, 0.2, 0.1, 1.0])),
                ("duration", "duration", Value::Float(3.0)),
                ("key", "key", Value::Name("Health".into())),
            ] {
                let default_id = format!("{id}_{suffix}");
                graph.add_node(Node::new(&default_id, NodeKind::Const { value }));
                graph.connect(&default_id, "out", id, pin).unwrap();
            }
        }

        let mut context = ExecutionContext::default();
        let mut executor = Executor::new(&graph);
        executor.eval_node(&"first".into(), &mut context).unwrap();
        executor.eval_node(&"second".into(), &mut context).unwrap();

        assert!(context.console_messages.is_empty());
        assert_eq!(context.screen_messages.len(), 1);
        assert_eq!(context.screen_messages[0].text, "Health: 90");
        assert_eq!(context.screen_messages[0].duration, Duration::from_secs(3));
        assert_eq!(context.screen_messages[0].key.as_deref(), Some("Health"));
    }

    #[test]
    fn format_text_substitutes_each_connected_argument() {
        let mut graph = Graph::new();
        for (id, value) in [
            ("format", "Hello {0}, {1}!"),
            ("first", "Cell"),
            ("second", "Blueprint"),
        ] {
            graph.add_node(Node::new(
                id,
                NodeKind::Const {
                    value: Value::Str(value.into()),
                },
            ));
        }
        graph.add_node(Node::new(
            "format_text",
            NodeKind::FormatText { arguments: 2 },
        ));
        graph
            .connect("format", "out", "format_text", "format")
            .unwrap();
        graph
            .connect("first", "out", "format_text", "arg0")
            .unwrap();
        graph
            .connect("second", "out", "format_text", "arg1")
            .unwrap();

        let mut executor = Executor::new(&graph);
        let value = executor
            .eval_node(&"format_text".into(), &mut ExecutionContext::default())
            .unwrap();
        assert_eq!(value, Value::Str("Hello Cell, Blueprint!".into()));
    }

    #[test]
    fn append_concatenates_two_strings() {
        let mut graph = Graph::new();
        for (id, value) in [("a", "Hello, "), ("b", "Cell!")] {
            graph.add_node(Node::new(
                id,
                NodeKind::Const {
                    value: Value::Str(value.into()),
                },
            ));
        }
        graph.add_node(Node::new("append", NodeKind::Append));
        graph.connect("a", "out", "append", "a").unwrap();
        graph.connect("b", "out", "append", "b").unwrap();

        let mut executor = Executor::new(&graph);
        let value = executor
            .eval_node(&"append".into(), &mut ExecutionContext::default())
            .unwrap();
        assert_eq!(value, Value::Str("Hello, Cell!".into()));
    }
}
