//! Semantic extraction planner. This module owns no project state or history.
//!
//! Submit `plan.candidate()` through the owning Project Command as one replacement,
//! retaining its preparation revision. `plan.into_candidate(current)` additionally
//! rejects a stale definition. Undo belongs to the Project transaction.
use crate::behavior::author_identity::fresh;
use blueprint_definition::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExtractionMode {
    PureFunction,
    ImpureFunction,
    Task,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ExtractionSelection {
    Nodes(Vec<NodeId>),
    CollapsedGroup(PresentationId),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExtractionRequest {
    pub graph: GraphId,
    pub nodes: Vec<NodeId>,
    pub name: String,
    pub kind: InterfaceKind,
    pub pure: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ExtractionIdentityMap {
    pub nodes: BTreeMap<(GraphId, NodeId), (GraphId, NodeId)>,
    pub pins: BTreeMap<(GraphId, NodeId, BlueprintPinId), (GraphId, NodeId, BlueprintPinId)>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExtractionErrorCode {
    InvalidDefinition,
    InvalidSelection,
    InvalidName,
    Unsupported,
    RequiresTask,
    LocalCapture,
    EvaluationTiming,
    ControlBoundary,
    DataCycle,
    Signature,
    StaleBaseline,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExtractionError {
    pub code: ExtractionErrorCode,
    pub message: String,
    pub node: Option<NodeId>,
}
impl std::fmt::Display for ExtractionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} ({:?}, node {:?})",
            self.message, self.code, self.node
        )
    }
}
impl std::error::Error for ExtractionError {}
fn fail(code: ExtractionErrorCode, message: impl Into<String>) -> ExtractionError {
    ExtractionError {
        code,
        message: message.into(),
        node: None,
    }
}
fn at(node: NodeId, code: ExtractionErrorCode, message: &str) -> ExtractionError {
    ExtractionError {
        code,
        message: message.into(),
        node: Some(node),
    }
}

/// Boundary ports are grouped by source pin, preserving data fan-out.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExtractionPort {
    pub source_node: NodeId,
    pub source_pin: BlueprintPinId,
    pub port: PortId,
    pub caller_pin: BlueprintPinId,
    pub internal_node: NodeId,
    pub internal_pin: BlueprintPinId,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExtractionPlan {
    baseline: BlueprintDefinition,
    pub definition: BlueprintDefinition,
    pub source_graph: GraphId,
    pub extracted_graph: GraphId,
    pub interface: ExportId,
    pub call_node: NodeId,
    pub mode: ExtractionMode,
    /// Full reference mapping. Persistent node and pin identities are moved, not copied.
    pub id_map: ExtractionIdentityMap,
    pub inputs: Vec<ExtractionPort>,
    pub outputs: Vec<ExtractionPort>,
}
impl ExtractionPlan {
    pub fn candidate(&self) -> &BlueprintDefinition {
        &self.definition
    }
    pub fn baseline(&self) -> &BlueprintDefinition {
        &self.baseline
    }
    /// Pure preparation only; this method never publishes, saves or creates Undo.
    pub fn into_candidate(
        self,
        current: &BlueprintDefinition,
    ) -> Result<BlueprintDefinition, ExtractionError> {
        if current != &self.baseline {
            return Err(fail(
                ExtractionErrorCode::StaleBaseline,
                "extraction baseline changed; prepare a new plan",
            ));
        }
        self.definition
            .validate(Default::default())
            .map_err(|e| fail(ExtractionErrorCode::InvalidDefinition, e.to_string()))?;
        Ok(self.definition)
    }
}

type Endpoint = (NodeId, BlueprintPinId);
fn node(data: &GraphData, id: NodeId) -> &NodeData {
    data.nodes
        .iter()
        .find(|n| n.id == id)
        .expect("validated graph identity")
}
fn pin(data: &GraphData, endpoint: Endpoint) -> &PinDefinition {
    let n = node(data, endpoint.0);
    n.pin(n.pin_index(endpoint.1).expect("validated pin identity"))
        .unwrap()
}
fn named_pin(n: &NodeData, key: &str) -> BlueprintPinId {
    n.pins[(0..n.pin_count())
        .find(|i| n.pin(*i).unwrap().id.as_ref() == key)
        .expect("generated signature pin")]
}
fn edge(from: Endpoint, to: Endpoint) -> ConnectionData {
    ConnectionData {
        from_node: from.0,
        from_pin: from.1,
        to_node: to.0,
        to_pin: to.1,
    }
}
fn is_flow(data: &GraphData, e: &ConnectionData) -> bool {
    pin(data, (e.from_node, e.from_pin)).data_type == PinType::Flow
}
fn flow_nodes(data: &GraphData) -> BTreeSet<NodeId> {
    data.nodes
        .iter()
        .filter(|n| (0..n.pin_count()).any(|i| n.pin(i).unwrap().data_type == PinType::Flow))
        .map(|n| n.id)
        .collect()
}
fn reach(
    data: &GraphData,
    starts: impl IntoIterator<Item = NodeId>,
    blocked: &BTreeSet<NodeId>,
) -> BTreeSet<NodeId> {
    let mut seen = BTreeSet::new();
    let mut todo: Vec<_> = starts.into_iter().collect();
    let mut adjacency: BTreeMap<NodeId, Vec<NodeId>> = BTreeMap::new();
    for e in &data.connections {
        if is_flow(data, e) {
            adjacency.entry(e.from_node).or_default().push(e.to_node);
        }
    }
    while let Some(id) = todo.pop() {
        if blocked.contains(&id) || !seen.insert(id) {
            continue;
        }
        todo.extend(adjacency.get(&id).into_iter().flatten().copied());
    }
    seen
}
fn total_data_template(t: NodeTemplate) -> bool {
    matches!(
        t,
        NodeTemplate::Boolean
            | NodeTemplate::Integer
            | NodeTemplate::Float
            | NodeTemplate::String
            | NodeTemplate::Text
            | NodeTemplate::Name
            | NodeTemplate::Color
            | NodeTemplate::Vector
            | NodeTemplate::Add
            | NodeTemplate::Multiply
            | NodeTemplate::Subtract
            | NodeTemplate::Not
            | NodeTemplate::And
            | NodeTemplate::Or
            | NodeTemplate::NearlyEqual
            | NodeTemplate::Clamp
            | NodeTemplate::Select
            | NodeTemplate::SelectInt
            | NodeTemplate::Append
            | NodeTemplate::FormatText
    )
}
/// A value may cross an eager call boundary only if it cannot observe mutable state,
/// execute effects, suspend, or fail through a partial operation such as ArrayGet.
/// Library Compute/Function declarations do not prove totality: guest/native calls
/// may fail or exhaust budgets. They deliberately remain outside this whitelist,
/// even when declared pure, so extraction cannot move their evaluation boundary.
fn stable_value(
    data: &GraphData,
    id: NodeId,
    active: &mut BTreeSet<NodeId>,
    done: &mut BTreeSet<NodeId>,
) -> Result<bool, ExtractionError> {
    if done.contains(&id) {
        return Ok(true);
    }
    if active.len() >= 256 {
        return Err(at(
            id,
            ExtractionErrorCode::Unsupported,
            "data dependency depth exceeds extraction validation budget (256)",
        ));
    }
    if !active.insert(id) {
        return Err(at(
            id,
            ExtractionErrorCode::DataCycle,
            "data dependency cycle cannot be extracted",
        ));
    }
    let n = node(data, id);
    let stable = n.enabled
        && (total_data_template(n.template)
            || (n.template == NodeTemplate::EventParameter
                && (0..n.pin_count()).all(|i| n.pin(i).unwrap().data_type != PinType::Any)));
    if !stable {
        active.remove(&id);
        return Ok(false);
    }
    for e in data
        .connections
        .iter()
        .filter(|e| e.to_node == id && !is_flow(data, e))
    {
        if !stable_value(data, e.from_node, active, done)? {
            active.remove(&id);
            return Ok(false);
        }
    }
    active.remove(&id);
    done.insert(id);
    Ok(true)
}

fn configure(
    def: &BlueprintDefinition,
    graph: GraphId,
    n: &mut NodeData,
    host: &[HostSignature],
) -> Result<(), ExtractionError> {
    n.dynamic_pins = node_signature(def, graph, n, host)
        .map_err(|e| at(n.id, ExtractionErrorCode::Signature, &e.to_string()))?;
    n.pins = n
        .dynamic_pins
        .iter()
        .map(|_| fresh("extract/pin"))
        .collect();
    Ok(())
}

/// Stable command API for explicit selected nodes and a frozen Host catalog.
pub fn extract_function(
    definition: &BlueprintDefinition,
    request: &ExtractionRequest,
    specs: &[blueprint::HostOperationSpec],
) -> Result<ExtractionPlan, ExtractionError> {
    if request.nodes.len() > DefinitionLimits::default().nodes {
        return Err(fail(
            ExtractionErrorCode::InvalidSelection,
            "selection exceeds the definition node budget",
        ));
    }
    let mode = match (request.kind, request.pure) {
        (InterfaceKind::Function, true) => ExtractionMode::PureFunction,
        (InterfaceKind::Function, false) => ExtractionMode::ImpureFunction,
        (InterfaceKind::Task, false) => ExtractionMode::Task,
        _ => {
            return Err(fail(
                ExtractionErrorCode::Unsupported,
                "extraction kind must be Function or Task; Task cannot be pure",
            ));
        }
    };
    extract_selection(
        definition,
        request.graph,
        &ExtractionSelection::Nodes(request.nodes.clone()),
        &request.name,
        mode,
        specs,
    )
}

/// Prepare an all-or-nothing candidate using a frozen HostOperationSpec catalog.
/// Unsupported semantic shapes return diagnostics without touching `definition`.
pub fn extract_selection(
    definition: &BlueprintDefinition,
    graph: GraphId,
    selection: &ExtractionSelection,
    name: &str,
    mode: ExtractionMode,
    specs: &[blueprint::HostOperationSpec],
) -> Result<ExtractionPlan, ExtractionError> {
    definition
        .validate(Default::default())
        .map_err(|e| fail(ExtractionErrorCode::InvalidDefinition, e.to_string()))?;
    if name.trim().is_empty()
        || name.len() > 1024
        || definition.interfaces.iter().any(|i| i.name == name)
        || definition.graphs.iter().any(|g| g.name == name)
    {
        return Err(fail(
            ExtractionErrorCode::InvalidName,
            "extracted name must be nonempty and unique among graphs and interfaces",
        ));
    }
    let data = definition.graph(graph).ok_or_else(|| {
        fail(
            ExtractionErrorCode::InvalidSelection,
            "source graph does not exist",
        )
    })?;
    for owner in definition
        .interfaces
        .iter()
        .filter(|i| i.graph == Some(graph))
    {
        if owner.purity == FunctionPurity::Pure && mode != ExtractionMode::PureFunction {
            return Err(fail(
                ExtractionErrorCode::Unsupported,
                "a Pure caller cannot contain an Impure Function or Task call",
            ));
        }
        if matches!(owner.kind, InterfaceKind::Function | InterfaceKind::Command)
            && mode == ExtractionMode::Task
        {
            return Err(fail(
                ExtractionErrorCode::Unsupported,
                "a synchronous caller cannot start an extracted Task",
            ));
        }
    }
    let requested = match selection {
        ExtractionSelection::Nodes(ids) => ids,
        ExtractionSelection::CollapsedGroup(id) => {
            &data
                .presentation
                .groups
                .get(id)
                .ok_or_else(|| {
                    fail(
                        ExtractionErrorCode::InvalidSelection,
                        "collapsed group does not exist in source graph",
                    )
                })?
                .members
        }
    };
    if requested.len() > DefinitionLimits::default().nodes {
        return Err(fail(
            ExtractionErrorCode::InvalidSelection,
            "selection exceeds the definition node budget",
        ));
    }
    let selected: BTreeSet<_> = requested.iter().copied().collect();
    if selected.is_empty()
        || selected.len() != requested.len()
        || selected
            .iter()
            .any(|id| !data.nodes.iter().any(|n| n.id == *id))
    {
        return Err(fail(
            ExtractionErrorCode::InvalidSelection,
            "selection must contain distinct existing nodes in one graph",
        ));
    }
    let host = crate::program_compiler::host_signatures_for_definition(definition, specs)
        .map_err(|e| fail(ExtractionErrorCode::Signature, e.to_string()))?;
    for n in data.nodes.iter().filter(|n| selected.contains(&n.id)) {
        if !n.enabled {
            return Err(at(
                n.id,
                ExtractionErrorCode::Unsupported,
                "disabled nodes cannot be extracted",
            ));
        }
        if matches!(
            n.template,
            NodeTemplate::BeginPlay
                | NodeTemplate::InputEvent
                | NodeTemplate::Return
                | NodeTemplate::EventParameter
        ) {
            return Err(at(
                n.id,
                ExtractionErrorCode::Unsupported,
                "entry, Return and graph-scoped parameters must stay in their owning graph; select their consumers",
            ));
        }
        if matches!(n.template, NodeTemplate::GetLocal | NodeTemplate::SetLocal) {
            return Err(at(
                n.id,
                ExtractionErrorCode::LocalCapture,
                "local capture is unsupported: moving it changes frame lifetime; expose explicit values instead",
            ));
        }
        if mode != ExtractionMode::Task
            && matches!(
                n.template,
                NodeTemplate::Delay
                    | NodeTemplate::WaitEvent
                    | NodeTemplate::Yield
                    | NodeTemplate::HostTask
                    | NodeTemplate::CallTask
            )
        {
            return Err(at(
                n.id,
                ExtractionErrorCode::RequiresTask,
                "Function cannot wait or yield; extract as Task",
            ));
        }
        if matches!(
            n.template,
            NodeTemplate::CallFunction
                | NodeTemplate::CallTask
                | NodeTemplate::ForEach
                | NodeTemplate::PublicCall
                | NodeTemplate::GetPublicProperty
                | NodeTemplate::SetPublicProperty
                | NodeTemplate::SubscribePublicSignal
        ) {
            return Err(at(
                n.id,
                ExtractionErrorCode::Unsupported,
                "nested calls, imported interfaces and iteration need a transitive semantic proof before extraction",
            ));
        }
        // 提取器把每个选区出口接到 Return。隐式终止、多次执行及跨次状态
        // 都需要额外证明，不能把它们直接改写为一次函数返回。
        if matches!(
            n.template,
            NodeTemplate::DoN
                | NodeTemplate::DoOnce
                | NodeTemplate::FlipFlop
                | NodeTemplate::ForLoop
                | NodeTemplate::ForLoopWithBreak
                | NodeTemplate::Gate
                | NodeTemplate::MultiGate
                | NodeTemplate::Sequence
                | NodeTemplate::WhileLoop
        ) || (n.template.is_flow_switch()
            && matches!(&n.property, NodeProperty::FlowOutputs(layout) if !layout.has_default))
        {
            return Err(at(
                n.id,
                ExtractionErrorCode::Unsupported,
                "此流程节点需要保留隐式终止、多次执行或跨次状态，当前无法提取为函数或任务",
            ));
        }
        if n.template.has_dynamic_signature() {
            let signature = node_signature(definition, graph, n, &host)
                .map_err(|e| at(n.id, ExtractionErrorCode::Signature, &e.to_string()))?;
            if n.dynamic_pins != signature {
                return Err(at(
                    n.id,
                    ExtractionErrorCode::Signature,
                    "node signature NeedsRebind against the frozen host catalog",
                ));
            }
        }
        if mode == ExtractionMode::PureFunction && !total_data_template(n.template) {
            return Err(at(
                n.id,
                ExtractionErrorCode::EvaluationTiming,
                "Pure extraction requires a closed, total data slice without mutable reads or effects",
            ));
        }
    }
    let incoming: Vec<_> = data
        .connections
        .iter()
        .filter(|e| !selected.contains(&e.from_node) && selected.contains(&e.to_node))
        .collect();
    let outgoing: Vec<_> = data
        .connections
        .iter()
        .filter(|e| selected.contains(&e.from_node) && !selected.contains(&e.to_node))
        .collect();
    let incoming_flow: Vec<_> = incoming
        .iter()
        .copied()
        .filter(|e| is_flow(data, e))
        .collect();
    let outgoing_flow: Vec<_> = outgoing
        .iter()
        .copied()
        .filter(|e| is_flow(data, e))
        .collect();
    let mut input_sources = BTreeSet::new();
    let mut output_sources = BTreeSet::new();
    for e in &incoming {
        if is_flow(data, e) {
            continue;
        }
        if !stable_value(
            data,
            e.from_node,
            &mut BTreeSet::new(),
            &mut BTreeSet::new(),
        )? {
            return Err(at(
                e.from_node,
                ExtractionErrorCode::EvaluationTiming,
                "external input would be sampled at call entry instead of its original use; include the read and its consumers or expose an immutable parameter",
            ));
        }
        input_sources.insert((e.from_node, e.from_pin));
    }
    for e in &outgoing {
        if !is_flow(data, e) {
            output_sources.insert((e.from_node, e.from_pin));
        }
    }
    if input_sources.len() > 256 || output_sources.len() > 256 {
        return Err(fail(
            ExtractionErrorCode::Signature,
            "extraction exceeds 256 inputs or outputs",
        ));
    }
    let all_flow = flow_nodes(data);
    let selected_flow: BTreeSet<_> = all_flow.intersection(&selected).copied().collect();
    let mut exits: Vec<Endpoint> = Vec::new();
    let entry;
    let continuation;
    if mode == ExtractionMode::PureFunction {
        if !selected_flow.is_empty()
            || !incoming_flow.is_empty()
            || !outgoing_flow.is_empty()
            || output_sources.is_empty()
        {
            return Err(fail(
                ExtractionErrorCode::ControlBoundary,
                "Pure extraction needs data outputs and no execution boundary",
            ));
        }
        for id in &selected {
            if !stable_value(data, *id, &mut BTreeSet::new(), &mut BTreeSet::new())? {
                return Err(at(
                    *id,
                    ExtractionErrorCode::EvaluationTiming,
                    "Pure data dependencies are not closed over immutable values",
                ));
            }
        }
        // Return evaluates all outputs. Keep every selected node in an observable
        // output closure, so dead computations do not become eagerly evaluated.
        let mut needed = BTreeSet::new();
        let mut todo: Vec<_> = output_sources.iter().map(|p| p.0).collect();
        while let Some(id) = todo.pop() {
            if !selected.contains(&id) || !needed.insert(id) {
                continue;
            }
            todo.extend(
                data.connections
                    .iter()
                    .filter(|e| e.to_node == id && !is_flow(data, e))
                    .map(|e| e.from_node),
            );
        }
        if needed != selected {
            return Err(fail(
                ExtractionErrorCode::Unsupported,
                "Pure selection contains unused nodes; select the output dependency closure",
            ));
        }
        entry = None;
        continuation = None;
    } else {
        let entries: BTreeSet<_> = incoming_flow
            .iter()
            .map(|e| (e.to_node, e.to_pin))
            .collect();
        if entries.len() != 1 {
            return Err(fail(
                ExtractionErrorCode::ControlBoundary,
                "execution extraction requires exactly one entry pin (fan-in to that pin is allowed)",
            ));
        }
        entry = entries.iter().next().copied();
        let next: BTreeSet<_> = outgoing_flow
            .iter()
            .map(|e| (e.to_node, e.to_pin))
            .collect();
        if next.len() > 1 {
            return Err(fail(
                ExtractionErrorCode::ControlBoundary,
                "selection exits must have one uniform continuation",
            ));
        }
        continuation = next.iter().next().copied();
        let outside: BTreeSet<_> = data
            .nodes
            .iter()
            .map(|n| n.id)
            .filter(|id| !selected.contains(id))
            .collect();
        let reachable = reach(data, [entry.unwrap().0], &outside);
        if reachable != selected_flow {
            return Err(fail(
                ExtractionErrorCode::ControlBoundary,
                "every selected execution node must be reachable from the single entry",
            ));
        }
        // Reject cycles using iterative Kahn traversal; no recursive graph walk.
        let mut degrees: BTreeMap<_, usize> = selected_flow.iter().map(|id| (*id, 0)).collect();
        let mut adjacency: BTreeMap<NodeId, Vec<NodeId>> = BTreeMap::new();
        for e in &data.connections {
            if is_flow(data, e) && selected.contains(&e.from_node) && selected.contains(&e.to_node)
            {
                *degrees.get_mut(&e.to_node).unwrap() += 1;
                adjacency.entry(e.from_node).or_default().push(e.to_node);
            }
        }
        let mut ready: Vec<_> = degrees
            .iter()
            .filter(|(_, d)| **d == 0)
            .map(|(id, _)| *id)
            .collect();
        let mut count = 0;
        while let Some(id) = ready.pop() {
            count += 1;
            for next in adjacency.get(&id).into_iter().flatten() {
                let degree = degrees.get_mut(next).unwrap();
                *degree -= 1;
                if *degree == 0 {
                    ready.push(*next);
                }
            }
        }
        if count != selected_flow.len() {
            return Err(fail(
                ExtractionErrorCode::ControlBoundary,
                "internal control cycles require a separate loop extraction proof",
            ));
        }
        if let Some(next) = continuation
            && reach(data, [next.0], &BTreeSet::new())
                .iter()
                .any(|id| selected.contains(id))
        {
            return Err(fail(
                ExtractionErrorCode::ControlBoundary,
                "control cycle crosses the selection boundary",
            ));
        }
        for id in &selected_flow {
            let n = node(data, *id);
            let outputs: Vec<_> = (0..n.pin_count())
                .filter(|i| {
                    let p = n.pin(*i).unwrap();
                    p.data_type == PinType::Flow && p.direction == PinDirection::Output
                })
                .map(|i| n.pins[i])
                .collect();
            if outputs.is_empty() {
                return Err(at(
                    *id,
                    ExtractionErrorCode::ControlBoundary,
                    "selected control node has no supported exit",
                ));
            }
            for output in outputs {
                match data
                    .connections
                    .iter()
                    .find(|e| e.from_node == *id && e.from_pin == output)
                {
                    Some(e) if selected.contains(&e.to_node) => {}
                    Some(_) => exits.push((*id, output)),
                    None if continuation.is_none() => exits.push((*id, output)),
                    None => {
                        return Err(at(
                            *id,
                            ExtractionErrorCode::ControlBoundary,
                            "terminal and continuing paths cannot share one extracted call",
                        ));
                    }
                }
            }
        }
        if exits.is_empty() {
            return Err(fail(
                ExtractionErrorCode::ControlBoundary,
                "selection has no terminating exit",
            ));
        }
        // An effect output must execute on every path to Return. A pure output
        // must be immutable, because returning it freezes its later evaluation.
        for (id, _) in &output_sources {
            if selected_flow.contains(id) {
                let without = reach(
                    data,
                    [entry.unwrap().0],
                    &BTreeSet::from([*id]).union(&outside).copied().collect(),
                );
                if exits.iter().any(|(exit, _)| without.contains(exit)) {
                    return Err(at(
                        *id,
                        ExtractionErrorCode::EvaluationTiming,
                        "output effect is not defined on every return path",
                    ));
                }
            } else if !stable_value(data, *id, &mut BTreeSet::new(), &mut BTreeSet::new())? {
                return Err(at(
                    *id,
                    ExtractionErrorCode::EvaluationTiming,
                    "returning this data expression would freeze a mutable read at an earlier time",
                ));
            }
        }
        // A generated impure call output is only available after the call. Find
        // execution consumers through data edges and require call dominance.
        let roots: Vec<_> = all_flow
            .iter()
            .filter(|id| {
                node(data, **id).template == NodeTemplate::BeginPlay
                    || !data
                        .connections
                        .iter()
                        .any(|e| e.to_node == **id && is_flow(data, e))
            })
            .copied()
            .collect();
        let bypass = reach(data, roots, &selected);
        let mut seen = BTreeSet::new();
        let mut todo: Vec<_> = outgoing
            .iter()
            .filter(|e| !is_flow(data, e))
            .map(|e| e.to_node)
            .collect();
        while let Some(id) = todo.pop() {
            if !seen.insert(id) {
                continue;
            }
            if all_flow.contains(&id) {
                if bypass.contains(&id) {
                    return Err(at(
                        id,
                        ExtractionErrorCode::EvaluationTiming,
                        "an output consumer can execute before or without the extracted call",
                    ));
                }
            } else {
                todo.extend(
                    data.connections
                        .iter()
                        .filter(|e| e.from_node == id && !is_flow(data, e))
                        .map(|e| e.to_node),
                );
            }
        }
    }
    // Moving a data cycle into another frame must not make it newly executable.
    let mut done = BTreeSet::new();
    for id in &selected {
        let mut stack = vec![(*id, false)];
        let mut active = BTreeSet::new();
        while let Some((n, finish)) = stack.pop() {
            if finish {
                active.remove(&n);
                done.insert(n);
                continue;
            }
            if done.contains(&n) {
                continue;
            }
            if !active.insert(n) {
                return Err(at(
                    n,
                    ExtractionErrorCode::DataCycle,
                    "data cycle crosses or lies inside selection",
                ));
            }
            stack.push((n, true));
            stack.extend(
                data.connections
                    .iter()
                    .filter(|e| e.to_node == n && !is_flow(data, e))
                    .map(|e| (e.from_node, false)),
            );
        }
    }
    let extracted_graph = fresh("extract/graph");
    let export = fresh("extract/export");
    let ports = |sources: &BTreeSet<Endpoint>, prefix: &str| -> Vec<PortDeclaration> {
        sources
            .iter()
            .enumerate()
            .map(|(i, source)| PortDeclaration {
                id: fresh("extract/port"),
                name: format!("{prefix}{}", i + 1),
                data_type: pin(data, *source).data_type,
            })
            .collect()
    };
    let inputs = ports(&input_sources, "input");
    let outputs = ports(&output_sources, "output");
    let mut candidate = definition.clone();
    candidate.interfaces.push(InterfaceDeclaration {
        id: export,
        name: name.into(),
        kind: if mode == ExtractionMode::Task {
            InterfaceKind::Task
        } else {
            InterfaceKind::Function
        },
        purity: if mode == ExtractionMode::PureFunction {
            FunctionPurity::Pure
        } else {
            FunctionPurity::Impure
        },
        visibility: InterfaceVisibility::Private,
        inputs: inputs.clone(),
        outputs: outputs.clone(),
        graph: Some(extracted_graph),
        variable: None,
        event: None,
    });
    candidate.graphs.push(GraphDefinition {
        id: extracted_graph,
        name: name.into(),
        locals: vec![],
        data: GraphData::default(),
    });
    let mut caller = NodeData::new(
        fresh("extract/call"),
        if mode == ExtractionMode::Task {
            NodeTemplate::CallTask
        } else {
            NodeTemplate::CallFunction
        },
    );
    caller.title = name.into();
    caller.property = NodeProperty::Export(Some(export));
    configure(&candidate, graph, &mut caller, &host)?;
    let mut returned = NodeData::new(fresh("extract/return"), NodeTemplate::Return);
    returned.property = NodeProperty::Export(Some(export));
    configure(&candidate, extracted_graph, &mut returned, &host)?;
    let mut begin = NodeData::new(
        fresh("extract/entry"),
        if mode == ExtractionMode::Task {
            NodeTemplate::BeginPlay
        } else {
            NodeTemplate::FunctionEntry
        },
    );
    if mode != ExtractionMode::Task {
        begin.property = NodeProperty::Export(Some(export));
        begin.title = format!("函数入口：{name}");
        configure(&candidate, extracted_graph, &mut begin, &host)?;
        returned.title = format!("函数返回：{name}");
    }
    let mut extracted = GraphData::default();
    let mut node_refs = BTreeMap::new();
    let mut pin_refs = BTreeMap::new();
    let anchor = match selection {
        ExtractionSelection::CollapsedGroup(id) => data.presentation.groups[id].position,
        ExtractionSelection::Nodes(_) => {
            let mut p = [0.0f64; 2];
            for id in &selected {
                let position = data.node_presentation(node(data, *id)).position;
                p[0] += f64::from(position[0]);
                p[1] += f64::from(position[1]);
            }
            [
                (p[0] / selected.len() as f64) as f32,
                (p[1] / selected.len() as f64) as f32,
            ]
        }
    };
    for n in data.nodes.iter().filter(|n| selected.contains(&n.id)) {
        node_refs.insert((graph, n.id), (extracted_graph, n.id));
        for p in &n.pins {
            pin_refs.insert((graph, n.id, *p), (extracted_graph, n.id, *p));
        }
        extracted.nodes.push(n.clone());
        // Keep exact authored geometry in the independent callee canvas.
        extracted
            .presentation
            .nodes
            .insert(n.id, data.node_presentation(n));
    }
    extracted.connections = data
        .connections
        .iter()
        .filter(|e| selected.contains(&e.from_node) && selected.contains(&e.to_node))
        .cloned()
        .collect();
    let mut input_map = BTreeMap::new();
    let mut planned_inputs = Vec::new();
    for (i, (source, port)) in input_sources.iter().zip(&inputs).enumerate() {
        if mode != ExtractionMode::Task {
            let internal = (begin.id, named_pin(&begin, &port.id.to_string()));
            let caller_pin = named_pin(&caller, &port.id.to_string());
            input_map.insert(*source, (internal, caller_pin));
            planned_inputs.push(ExtractionPort {
                source_node: source.0,
                source_pin: source.1,
                port: port.id,
                caller_pin,
                internal_node: internal.0,
                internal_pin: internal.1,
            });
            continue;
        }
        let mut parameter = NodeData::new(fresh("extract/parameter"), NodeTemplate::EventParameter);
        parameter.property = NodeProperty::Parameter(Some(port.id));
        configure(&candidate, extracted_graph, &mut parameter, &host)?;
        let internal = (parameter.id, named_pin(&parameter, "out"));
        let caller_pin = named_pin(&caller, &port.id.to_string());
        input_map.insert(*source, (internal, caller_pin));
        planned_inputs.push(ExtractionPort {
            source_node: source.0,
            source_pin: source.1,
            port: port.id,
            caller_pin,
            internal_node: internal.0,
            internal_pin: internal.1,
        });
        extracted.push_node(parameter, [anchor[0] - 320., anchor[1] + i as f32 * 120.]);
    }
    let mut output_map = BTreeMap::new();
    let mut planned_outputs = Vec::new();
    for (source, port) in output_sources.iter().zip(&outputs) {
        let return_pin = named_pin(&returned, &port.id.to_string());
        let caller_pin = named_pin(&caller, &port.id.to_string());
        output_map.insert(*source, caller_pin);
        extracted
            .connections
            .push(edge(*source, (returned.id, return_pin)));
        planned_outputs.push(ExtractionPort {
            source_node: source.0,
            source_pin: source.1,
            port: port.id,
            caller_pin,
            internal_node: returned.id,
            internal_pin: return_pin,
        });
    }
    for e in &incoming {
        if !is_flow(data, e) {
            extracted.connections.push(edge(
                input_map[&(e.from_node, e.from_pin)].0,
                (e.to_node, e.to_pin),
            ));
        }
    }
    extracted.connections.push(edge(
        (begin.id, named_pin(&begin, "then")),
        entry.unwrap_or((returned.id, named_pin(&returned, "exec"))),
    ));
    for exit in exits {
        extracted
            .connections
            .push(edge(exit, (returned.id, named_pin(&returned, "exec"))));
    }
    extracted.push_node(begin, [anchor[0] - 320., anchor[1] - 180.]);
    extracted.push_node(returned, [anchor[0] + 320., anchor[1]]);
    let mut source = data.clone();
    source.nodes.retain(|n| !selected.contains(&n.id));
    source
        .connections
        .retain(|e| !selected.contains(&e.from_node) && !selected.contains(&e.to_node));
    for (endpoint, (_, caller_pin)) in &input_map {
        source
            .connections
            .push(edge(*endpoint, (caller.id, *caller_pin)));
    }
    for e in &outgoing {
        if !is_flow(data, e) {
            source.connections.push(edge(
                (caller.id, output_map[&(e.from_node, e.from_pin)]),
                (e.to_node, e.to_pin),
            ));
        }
    }
    if mode != ExtractionMode::PureFunction {
        for e in incoming_flow {
            source.connections.push(edge(
                (e.from_node, e.from_pin),
                (caller.id, named_pin(&caller, "exec")),
            ));
        }
        if let Some(next) = continuation {
            source.connections.push(edge(
                (
                    caller.id,
                    named_pin(
                        &caller,
                        if mode == ExtractionMode::Task {
                            "completed"
                        } else {
                            "then"
                        },
                    ),
                ),
                next,
            ));
        }
    }
    // Move complete annotations; partial annotations stay around the call.
    // Extracting a collapsed group removes that wrapper but retains its children.
    let wrapper = match selection {
        ExtractionSelection::CollapsedGroup(id) => Some(*id),
        _ => None,
    };
    let moved_groups: BTreeSet<_> = data
        .presentation
        .groups
        .iter()
        .filter(|(id, g)| Some(**id) != wrapper && g.members.iter().all(|n| selected.contains(n)))
        .map(|(id, _)| *id)
        .collect();
    for (id, g) in &data.presentation.groups {
        if moved_groups.contains(id) {
            let mut g = g.clone();
            if g.parent.is_some_and(|p| !moved_groups.contains(&p)) {
                g.parent = None;
            }
            extracted.presentation.groups.insert(*id, g);
            if let Some(pins) = data.presentation.group_pins.get(id) {
                extracted.presentation.group_pins.insert(*id, pins.clone());
            }
            source.presentation.groups.remove(id);
        } else if Some(*id) == wrapper {
            source.presentation.groups.remove(id);
        } else if g.members.iter().any(|n| selected.contains(n)) {
            let g = source.presentation.groups.get_mut(id).unwrap();
            g.members.retain(|n| !selected.contains(n));
            g.members.push(caller.id);
        }
    }
    for (id, c) in &data.presentation.comments {
        if !c.members.is_empty() && c.members.iter().all(|n| selected.contains(n)) {
            extracted.presentation.comments.insert(*id, c.clone());
            source.presentation.comments.remove(id);
        } else if c.members.iter().any(|n| selected.contains(n)) {
            let c = source.presentation.comments.get_mut(id).unwrap();
            c.members.retain(|n| !selected.contains(n));
            c.members.push(caller.id);
        }
    }
    for (id, r) in &data.presentation.routes {
        if selected.contains(&r.connection.from_node) && selected.contains(&r.connection.to_node) {
            extracted.presentation.routes.insert(*id, r.clone());
        }
    }
    let caller_id = caller.id;
    source.push_node(caller, anchor);
    source
        .presentation
        .retain_graph(&source.nodes, &source.connections);
    extracted
        .presentation
        .retain_graph(&extracted.nodes, &extracted.connections);
    candidate
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data = source;
    candidate
        .graphs
        .iter_mut()
        .find(|g| g.id == extracted_graph)
        .unwrap()
        .data = extracted;
    candidate.validate(Default::default()).map_err(|e| {
        fail(
            ExtractionErrorCode::InvalidDefinition,
            format!("extraction candidate rejected: {e}"),
        )
    })?;
    Ok(ExtractionPlan {
        baseline: definition.clone(),
        definition: candidate,
        source_graph: graph,
        extracted_graph,
        interface: export,
        call_node: caller_id,
        mode,
        id_map: ExtractionIdentityMap {
            nodes: node_refs,
            pins: pin_refs,
        },
        inputs: planned_inputs,
        outputs: planned_outputs,
    })
}

#[cfg(test)]
mod library_tests {
    use super::*;

    #[test]
    fn pure_library_value_is_not_assumed_total_or_safe_to_move_across_call_boundary() {
        let (definition, _, node) = crate::program_compiler::library_tests::fixture();
        let semantic =
            blueprint_definition::node_semantics(&definition, &definition.graphs[0].data.nodes[0])
                .unwrap();
        assert!(!semantic.has_external_effect);
        assert!(!semantic.may_suspend);
        assert!(
            !stable_value(
                &definition.graphs[0].data,
                node,
                &mut BTreeSet::new(),
                &mut BTreeSet::new()
            )
            .unwrap()
        );
    }
}
