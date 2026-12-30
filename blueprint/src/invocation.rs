//! 蓝图程序执行调用（`ProgramInvocation`）门面：整合生命周期、步进恢复、节点求值与参数校验子模块。

//! Resumable frames and heap evaluation stack over the existing node semantics.
mod collections;
mod flow;
use flow::{Continuation, DelayedPath, FlowInput};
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
    pure_context: bool,
    next: Option<NodeId>,
    flow_input: FlowInput,
    continuations: Vec<Continuation>,
    flow_states: HashMap<usize, crate::FlowNodeState>,
    delayed_paths: std::collections::BinaryHeap<std::cmp::Reverse<DelayedPath>>,
    delay_clock: std::time::Duration,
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

    #[allow(clippy::too_many_arguments)]
    fn new(
        entry_key: Option<EntryKey>,
        graph: Arc<Graph>,
        entry: Arc<CompiledEntry>,
        function: bool,
        parent_pure: bool,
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
        let pure_context = parent_pure
            || matches!(
                entry_key,
                Some(EntryKey::Function(id))
                    if prepared.program().function_purity(id) == FunctionPurity::Pure
            );
        Ok(Self {
            id: cell_id::SystemIdGenerator.generate(),
            graph_id: entry.graph,
            graph,
            entry: entry.clone(),
            entry_key,
            function,
            pure_context,
            next: Some(entry.node.clone()),
            flow_input: FlowInput::Main,
            continuations: Vec::new(),
            flow_states: HashMap::new(),
            delayed_paths: Default::default(),
            delay_clock: Default::default(),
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

    // Charge the full new allocation before growing a reusable frame buffer.
    // Popping never refunds the budget. Payload copies are charged separately.
    fn reserve_growth<T>(len: usize, budget: &RunBudget) -> Result<usize, String> {
        let growth = len.max(4);
        let capacity = len.saturating_add(growth);
        budget.retain(capacity.saturating_mul(std::mem::size_of::<T>()))?;
        Ok(growth)
    }

    fn reserve_push<T>(stack: &mut Vec<T>, budget: &RunBudget) -> Result<(), String> {
        if stack.len() == stack.capacity() {
            let growth = Self::reserve_growth::<T>(stack.len(), budget)?;
            stack
                .try_reserve_exact(growth)
                .map_err(|_| "execution stack allocation failed")?;
        }
        Ok(())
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
    // Only deferred waits can outlive a later visit in the same frame.
    deferred_wait_ordinal: Option<u64>,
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
    /// 入口标识（供快速 VM 延迟回退旧帧时重建使用）。
    entry_key: EntryKey,
    /// 非调试高速寄存器字节码 VM 实例；开启调试或运行不支持的节点时为 `None`。
    fast_vm: Option<crate::vm::FastVm>,
}

mod eval_and_frames;
pub(crate) mod helpers;
mod lifecycle_and_debug;
mod step_and_resume;

#[allow(unused_imports)]
use helpers::{
    canonical_borrowed_inputs, canonical_owned_arguments, clone_payload_bytes, event_input,
    event_target, library_named_values, public_target, requires_asynchronous_execution,
    reserve_canonical_cost, synchronous_execution_error, validate_parameters,
};

pub(crate) use helpers::node_bytes;
pub use helpers::validate_public_value;

#[cfg(test)]
#[path = "invocation_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "invocation/inspection_tests.rs"]
mod inspection_tests;


#[cfg(test)]
#[path = "invocation/prepared_tests.rs"]
mod prepared_tests;

