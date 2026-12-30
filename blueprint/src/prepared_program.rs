//! Immutable, bounded execution directories derived from one frozen program payload.
use crate::*;
use blueprint_definition::{GraphId, NodeId as AuthorNodeId, PortId};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
mod cost;
mod scratch;
pub use cost::PreparedProgramCost;


pub const MAX_PREPARED_INDEX_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_PREPARED_SCRATCH_BYTES: usize = 32 * 1024 * 1024;

pub(crate) struct NodeLayout {
    pub keys: Arc<[String]>,
    pub retained_bytes: usize,
    host_specs: Arc<[usize]>,
    pub public_arguments: HashMap<String, PortId>,
}
pub(crate) struct IndexedNode {
    pub node: Arc<Node>,
    pub layout: NodeLayout,
}
pub(crate) struct GraphLayout {
    pub indexed: Box<[IndexedNode]>,
    pub indices: HashMap<NodeId, usize>,
}
impl GraphLayout {
    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.indexed.len()
    }
    #[inline]
    pub(crate) fn index_of(&self, id: &str) -> Option<usize> {
        self.indices.get(id).copied()
    }
    #[inline]
    pub(crate) fn get(&self, id: &str) -> Option<(usize, &IndexedNode)> {
        let index = self.index_of(id)?;
        Some((index, &self.indexed[index]))
    }
}
pub(crate) struct EntryDirectory {
    pub entry: Arc<CompiledEntry>,
    pub input_ids: HashSet<PortId>,
    pub input_keys: Vec<String>,
    pub output_keys: Vec<String>,
}
impl EntryDirectory {
    fn new(entry: CompiledEntry) -> Self {
        Self::from_arc(Arc::new(entry))
    }
    fn from_arc(entry: Arc<CompiledEntry>) -> Self {
        Self {
            input_ids: entry.inputs.iter().map(|port| port.id).collect(),
            input_keys: entry
                .inputs
                .iter()
                .map(|port| port.id.to_string())
                .collect(),
            output_keys: entry
                .outputs
                .iter()
                .map(|port| port.id.to_string())
                .collect(),
            entry,
        }
    }
}
pub(crate) type PinKey = (GraphId, NodeId, String);
struct IndexBudget {
    bytes: usize,
    limit: usize,
}
impl IndexBudget {
    fn charge(&mut self, bytes: usize) -> Result<(), String> {
        let next = self
            .bytes
            .checked_add(bytes)
            .ok_or("prepared program index budget exhausted")?;
        if next > self.limit {
            return Err("prepared program index budget exhausted".into());
        }
        self.bytes = next;
        Ok(())
    }
    /// 预留冻结布局复制执行入口和动态输出配置的空间。
    fn flow_node(&mut self, node: &Node) -> Result<(), String> {
        self.rows::<(String, String)>(
            node.execution_input_pins.len(),
            node.execution_input_pins.iter()
                .map(|(pin, input)| pin.len() + input.len())
                .sum(),
        )?;
        match &node.kind {
            NodeKind::FlowControl(FlowControl::SwitchOnString { cases, .. }) => {
                self.rows::<(String, String)>(
                    cases.len(),
                    cases.iter().map(|(role, label)| role.len() + label.len()).sum(),
                )
            }
            NodeKind::FlowControl(FlowControl::SwitchOnInt { cases, .. }
                | FlowControl::MultiGate { outputs: cases }
                | FlowControl::Sequence { outputs: cases }) => {
                self.rows::<String>(cases.len(), cases.iter().map(String::len).sum())
            }
            _ => Ok(()),
        }
    }
    // Conservative reservation includes bucket slack, allocator/Arc overhead and
    // temporary construction vectors. This is not allocator telemetry.
    fn rows<T>(&mut self, count: usize, text: usize) -> Result<(), String> {
        let bytes = std::mem::size_of::<T>()
            .checked_add(64)
            .and_then(|width| width.checked_mul(count))
            .and_then(|bytes| bytes.checked_mul(4))
            .and_then(|bytes| text.checked_mul(4).and_then(|text| bytes.checked_add(text)))
            .ok_or("prepared program index budget exhausted")?;
        self.charge(bytes)
    }
}

/// PreparedProgram never exposes mutable code or mutable directories. Holding
/// the source Arc makes Arc::get_mut unavailable to an external payload owner;
/// Arc::make_mut creates a distinct payload which must be prepared again.
pub struct PreparedProgram {
    program: Arc<CompiledProgram>,
    graphs: HashMap<usize, Arc<GraphLayout>>,
    entries: BTreeMap<EntryKey, Arc<EntryDirectory>>,
    host_specs: HashMap<HostOperation, Vec<usize>>,
    node_sources: BTreeMap<GraphId, HashMap<NodeId, SourceLocation>>,
    debug_sites: Vec<DebugSite>,
    debug_nodes: HashSet<SourceLocation>,
    debug_pins: Vec<DebugPinSite>,
    pin_keys: Vec<PinKey>,
    pins_by_source: HashMap<SourceLocation, usize>,
    pins_by_node: HashMap<(GraphId, AuthorNodeId), Vec<usize>>,
    index_bytes: usize,
    bytecode_bytes: usize,
    source_backing_bytes: usize,
    scratch_bytes: usize,
    /// 寄存器字节码模块；若程序命中回退条件则为 `None`，自动回退旧图求值器（详见 `bytecode_fallback`）。
    bytecode: Option<Arc<crate::vm::BytecodeModule>>,
    bytecode_fallback: Option<crate::vm::BytecodeFallbackReason>,
}
impl PreparedProgram {
    pub fn prepare(program: Arc<CompiledProgram>) -> Result<Arc<Self>, String> {
        Self::prepare_with_index_budget(program, MAX_PREPARED_INDEX_BYTES)
    }
    /// Optional tighter shared-index cap; rejected before index allocations.
    pub fn prepare_with_index_budget(
        program: Arc<CompiledProgram>,
        index_limit: usize,
    ) -> Result<Arc<Self>, String> {
        Self::prepare_with_budgets(program, index_limit, MAX_PREPARED_SCRATCH_BYTES)
    }
    /// Validation scratch is separate from retained indexes and is reserved by
    /// a bounded allocation-free scan before any semantic validator runs.
    pub fn prepare_with_budgets(
        program: Arc<CompiledProgram>,
        index_limit: usize,
        scratch_limit: usize,
    ) -> Result<Arc<Self>, String> {
        let mut budget = IndexBudget {
            bytes: 0,
            limit: index_limit.min(MAX_PREPARED_INDEX_BYTES),
        };
        budget.charge(std::mem::size_of::<Self>().saturating_add(64))?;
        let scratch_bytes =
            scratch::preflight(&program, scratch_limit.min(MAX_PREPARED_SCRATCH_BYTES))?;
        program.validate()?;
        // The prepared payload and indexes share each immutable source backing.
        let source_backing_bytes = program.type_source_bytes()?;
        budget.charge(source_backing_bytes)?;
        let limits = blueprint_definition::DefinitionLimits::default();
        let mut host_specs: HashMap<HostOperation, Vec<usize>> = HashMap::new();
        budget.rows::<(HostOperation, Vec<usize>)>(program.required_specs.len(), 0)?;
        for (index, spec) in program.required_specs.iter().enumerate() {
            spec.validate()?;
            host_specs.entry(spec.operation).or_default().push(index);
        }

        // Charge before allocating even the pending graph handles.
        budget.rows::<Arc<Graph>>(program.graphs.len(), 0)?;
        let mut pending: Vec<_> = program.graphs.values().cloned().collect();
        let mut graphs = HashMap::new();
        let mut nodes = 0usize;
        let mut pins = 0usize;
        while let Some(graph) = pending.pop() {
            let identity = Arc::as_ptr(&graph) as usize;
            if graphs.contains_key(&identity) {
                continue;
            }
            nodes = nodes
                .checked_add(graph.nodes.len())
                .ok_or("prepared graph node budget exhausted")?;
            if graphs.len() >= limits.graphs || nodes > limits.nodes {
                return Err("prepared graph structure exceeds definition bounds".into());
            }
            graph.validate()?;
            budget.rows::<(usize, Arc<GraphLayout>)>(1, 0)?;
            let mut indexed = Vec::with_capacity(graph.nodes.len());
            let mut indices = HashMap::with_capacity(graph.nodes.len());
            for (id, node) in &graph.nodes {
                pins = pins
                    .saturating_add(node.input_types.len())
                    .saturating_add(node.output_types.len());
                if pins > limits.ports {
                    return Err("prepared graph pin budget exhausted".into());
                }
                let key_text = node
                    .input_types
                    .keys()
                    .map(String::len)
                    .fold(0usize, usize::saturating_add);
                budget.flow_node(node)?;
                budget.rows::<(NodeId, NodeLayout)>(1, id.len())?;
                budget.rows::<String>(node.input_types.len().max(1), key_text)?;
                let mut keys: Vec<_> = node.input_types.keys().cloned().collect();
                keys.sort();
                if matches!(node.kind, NodeKind::Conditional | NodeKind::Select) {
                    keys = vec!["condition".into()];
                }
                if matches!(node.kind, NodeKind::SelectInt) {
                    keys = vec!["index".into()];
                }
                if matches!(node.kind, NodeKind::And | NodeKind::Or) {
                    keys = vec!["lhs".into()];
                }
                if matches!(node.kind, NodeKind::Loop) {
                    keys = vec!["count".into()];
                }
                let mut allowed_specs = Vec::new();
                if let NodeKind::HostQuery {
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
                } = &node.kind
                {
                    let candidates = host_specs.get(operation).map(Vec::as_slice).unwrap_or(&[]);
                    budget.rows::<usize>(candidates.len(), 0)?;
                    for index in candidates {
                        let spec = &program.required_specs[*index];
                        if spec.inputs.len() == inputs.len()
                            && spec.outputs.len() == outputs.len()
                            && spec
                                .inputs
                                .iter()
                                .all(|port| inputs.get(&port.name) == Some(&port.ty))
                            && spec
                                .outputs
                                .iter()
                                .all(|port| outputs.get(&port.name) == Some(&port.ty))
                        {
                            allowed_specs.push(*index);
                        }
                    }
                }
                let mut public_arguments = HashMap::new();
                if let NodeKind::PublicCall { inputs, .. } = &node.kind {
                    budget.rows::<(String, PortId)>(
                        inputs.len(),
                        inputs
                            .keys()
                            .map(String::len)
                            .fold(0usize, usize::saturating_add),
                    )?;
                    for name in inputs.keys().filter(|name| name.as_str() != "target") {
                        // Only actual public arguments have PortId identities. An
                        // invalid unused legacy branch must not fail preparation;
                        // the owning VM still rejects it before public dispatch.
                        if let Ok(port) = name.parse::<PortId>() {
                            public_arguments.insert(name.clone(), port);
                        }
                    }
                }
                let node_index = indexed.len();
                indices.insert(id.clone(), node_index);
                indexed.push(IndexedNode {
                    node: Arc::new(node.clone()),
                    layout: NodeLayout {
                        keys: keys.into(),
                        retained_bytes: crate::invocation::node_bytes(node),
                        host_specs: allowed_specs.into(),
                        public_arguments,
                    },
                });
                if let NodeKind::SubGraph { graph, .. } = &node.kind {
                    // Every queued handle is charged before growing the queue.
                    budget.rows::<Arc<Graph>>(1, 0)?;
                    pending.push(graph.clone());
                }
            }
            graphs.insert(
                identity,
                Arc::new(GraphLayout {
                    indexed: indexed.into_boxed_slice(),
                    indices,
                }),
            );
        }
        let mut entries = BTreeMap::new();
        let mut parameter_bindings = HashSet::new();
        for (key, entry) in &program.entries {
            budget.rows::<(EntryKey, Arc<EntryDirectory>)>(1, entry.node.len())?;
            budget.rows::<EntryPort>(
                entry.inputs.len().saturating_add(entry.outputs.len()),
                entry
                    .inputs
                    .iter()
                    .chain(&entry.outputs)
                    .map(|port| port.name.len().saturating_add(64))
                    .fold(0usize, usize::saturating_add),
            )?;
            budget.rows::<(GraphId, PortId, ValueType)>(entry.inputs.len(), 0)?;
            for port in &entry.inputs {
                parameter_bindings.insert((entry.graph, port.id, port.ty.clone()));
            }
            entries.insert(*key, Arc::new(EntryDirectory::new(entry.clone())));
        }
        let mut node_sources: BTreeMap<GraphId, HashMap<NodeId, SourceLocation>> = BTreeMap::new();
        budget
            .rows::<(GraphId, HashMap<NodeId, SourceLocation>)>(program.sources.nodes.len(), 0)?;
        budget.rows::<(NodeId, SourceLocation)>(
            program.sources.nodes.len(),
            program
                .sources
                .nodes
                .keys()
                .map(|key| key.1.len())
                .fold(0usize, usize::saturating_add),
        )?;
        for ((graph, node), source) in &program.sources.nodes {
            node_sources
                .entry(*graph)
                .or_default()
                .insert(node.clone(), source.clone());
        }
        // Reserve all catalogs, canonical keys and reverse directories BEFORE
        // constructing them; invalid source mappings simply use less capacity.
        budget.rows::<(DebugSite, SourceLocation)>(
            program.sources.nodes.len(),
            program
                .sources
                .nodes
                .keys()
                .map(|key| key.1.len())
                .fold(0usize, usize::saturating_add),
        )?;
        budget.rows::<(DebugPinSite, PinKey, SourceLocation, usize, Vec<usize>)>(
            program.sources.pins.len(),
            program
                .sources
                .pins
                .keys()
                .map(|key| key.1.len().saturating_add(key.2.len()))
                .fold(0usize, usize::saturating_add),
        )?;
        let debug_sites = program.debug_sites();
        let debug_nodes = debug_sites.iter().map(|site| site.source.clone()).collect();
        let mut debug_pins = Vec::new();
        for (key, source) in &program.sources.pins {
            let Some((input, ty)) = Self::pin_mapping(&program, &parameter_bindings, key, source)
            else {
                continue;
            };
            debug_pins.push(DebugPinSite {
                source: source.clone(),
                runtime_node: key.1.clone(),
                pin: key.2.clone(),
                input,
                ty,
            });
        }
        debug_pins.sort_by(|a, b| {
            (
                a.source.graph,
                a.source.node,
                a.source.pin,
                a.source.port,
                &a.runtime_node,
                &a.pin,
                a.input,
            )
                .cmp(&(
                    b.source.graph,
                    b.source.node,
                    b.source.pin,
                    b.source.port,
                    &b.runtime_node,
                    &b.pin,
                    b.input,
                ))
        });
        debug_pins.dedup_by(|a, b| a.source == b.source);
        let mut pin_keys = Vec::new();
        let mut pins_by_source = HashMap::new();
        let mut pins_by_node: HashMap<(GraphId, AuthorNodeId), Vec<usize>> = HashMap::new();
        for (index, site) in debug_pins.iter().enumerate() {
            pin_keys.push((
                site.source.graph,
                site.runtime_node.clone(),
                site.pin.clone(),
            ));
            pins_by_source.insert(site.source.clone(), index);
            if let Some(node) = site.source.node {
                pins_by_node
                    .entry((site.source.graph, node))
                    .or_default()
                    .push(index);
            }
        }
        let (bytecode, bytecode_fallback) = match crate::vm::compile_program(&program)? {
            crate::vm::CompileOutcome::Compiled(module) => (Some(module), None),
            crate::vm::CompileOutcome::Fallback(reason) => (None, Some(reason)),
        };
        let bytecode_bytes = bytecode
            .as_deref()
            .map_or(0, crate::vm::BytecodeModule::estimated_bytes);
        budget.charge(bytecode_bytes)?;
        Ok(Arc::new(Self {
            program,
            graphs,
            entries,
            host_specs,
            node_sources,
            debug_sites,
            debug_nodes,
            debug_pins,
            pin_keys,
            pins_by_source,
            pins_by_node,
            index_bytes: budget.bytes,
            bytecode_bytes,
            source_backing_bytes,
            scratch_bytes,
            bytecode,
            bytecode_fallback,
        }))
    }
    fn pin_mapping(
        program: &CompiledProgram,
        parameters: &HashSet<(GraphId, PortId, ValueType)>,
        key: &PinKey,
        source: &SourceLocation,
    ) -> Option<(bool, ValueType)> {
        if source.owner != program.owner
            || source.graph != key.0
            || source.node.is_none()
            || source.pin.is_none()
            || key.1.len() > 1024
            || key.2.len() > 1024
        {
            return None;
        }
        let node = program.graphs.get(&key.0)?.nodes.get(&key.1)?;
        let node_source = program.sources.nodes.get(&(key.0, key.1.clone()))?;
        if node_source.owner != source.owner
            || node_source.graph != source.graph
            || node_source.node != source.node
        {
            return None;
        }
        match program
            .sources
            .debug_sources
            .get(&(key.0, key.1.clone()))
            .copied()
            .unwrap_or(DebugSourceKind::Authored)
        {
            DebugSourceKind::GeneratedDefault | DebugSourceKind::ImportedProjection => return None,
            DebugSourceKind::ParameterBinding => {
                let NodeKind::Input { name, ty } = &node.kind else {
                    return None;
                };
                let port = source.port?;
                if key.2 != "out"
                    || node_source != source
                    || *name != port.to_string()
                    || !parameters.contains(&(key.0, port, ty.clone()))
                {
                    return None;
                }
            }
            DebugSourceKind::Authored => {}
        }
        node.input_types
            .get(&key.2)
            .map(|ty| (true, ty.clone()))
            .or_else(|| node.output_types.get(&key.2).map(|ty| (false, ty.clone())))
    }
    pub fn program(&self) -> &Arc<CompiledProgram> {
        &self.program
    }
    /// 获取已编译的寄存器字节码模块（若程序满足当前里程碑编译资格）。
    pub(crate) fn bytecode(&self) -> Option<&Arc<crate::vm::BytecodeModule>> {
        self.bytecode.as_ref()
    }
    /// 若字节码编译回退到旧图求值器，返回结构化回退原因。
    pub fn bytecode_fallback_reason(&self) -> Option<&crate::vm::BytecodeFallbackReason> {
        self.bytecode_fallback.as_ref()
    }
    /// Shared reservation; excluded from ProgramInvocation::retained_bytes().
    pub fn source_backing_bytes(&self) -> usize {
        self.source_backing_bytes
    }
    pub fn index_bytes(&self) -> usize {
        self.index_bytes
    }
    pub fn bytecode_bytes(&self) -> usize {
        self.bytecode_bytes
    }
    /// Transient validation reservation; not retained by the final plan or VM.
    pub fn scratch_bytes(&self) -> usize {
        self.scratch_bytes
    }
    pub fn debug_sites(&self) -> &[DebugSite] {
        &self.debug_sites
    }
    pub fn debug_pin_sites(&self) -> &[DebugPinSite] {
        &self.debug_pins
    }
    pub fn source_location(&self, graph: GraphId, node: &str) -> Option<&SourceLocation> {
        self.node_sources.get(&graph)?.get(node)
    }
    /// 索引在本次冻结程序的生命周期内稳定，可作为实例私有状态的键。
    pub fn node_index(&self, graph: GraphId, node: &str) -> Option<usize> {
        let graph = self.program.graphs.get(&graph)?;
        self.graphs
            .get(&(Arc::as_ptr(graph) as usize))?
            .index_of(node)
    }
    pub fn validate_debug_policy(&self, policy: &DebugPolicy) -> Result<(), String> {
        self.bind_debug_policy(policy).map(|_| ())
    }
    pub(crate) fn bind_debug_policy(
        &self,
        policy: &DebugPolicy,
    ) -> Result<HashSet<SourceLocation>, String> {
        if policy.breakpoints.len() > 4096 {
            return Err("debug breakpoint budget exceeded".into());
        }
        if policy.source.is_some() && policy.source != self.program.definition_source {
            return Err("debug policy has a different frozen code version".into());
        }
        let mut bound = HashSet::new();
        for source in &policy.breakpoints {
            if !self.debug_nodes.contains(source) {
                return Err("breakpoint is not an executable author node in this program".into());
            }
            if !bound.insert(source.clone()) {
                return Err("duplicate debug breakpoint".into());
            }
        }
        Ok(bound)
    }
    pub(crate) fn graph_layout(&self, graph: &Arc<Graph>) -> Result<Arc<GraphLayout>, String> {
        self.graphs
            .get(&(Arc::as_ptr(graph) as usize))
            .cloned()
            .ok_or_else(|| "graph is outside the prepared execution closure".into())
    }
    pub(crate) fn entry_directory(&self, entry: EntryKey) -> Result<Arc<EntryDirectory>, String> {
        self.entries
            .get(&entry)
            .cloned()
            .ok_or_else(|| "program entry is undeclared".into())
    }
    pub(crate) fn accepts_host_spec(&self, spec: &HostOperationSpec) -> bool {
        self.host_specs.get(&spec.operation).is_some_and(|indices| {
            indices
                .iter()
                .any(|index| &self.program.required_specs[*index] == spec)
        })
    }
    pub(crate) fn accepts_node_host_spec(
        &self,
        graph: &Arc<Graph>,
        node: &str,
        spec: &HostOperationSpec,
    ) -> bool {
        self.graphs
            .get(&(Arc::as_ptr(graph) as usize))
            .and_then(|layout| layout.get(node))
            .is_some_and(|(_, indexed)| {
                indexed
                    .layout
                    .host_specs
                    .iter()
                    .any(|index| &self.program.required_specs[*index] == spec)
            })
    }
    pub(crate) fn pin_site(&self, source: &SourceLocation) -> Option<(&PinKey, bool, ValueType)> {
        let index = *self.pins_by_source.get(source)?;
        let site = &self.debug_pins[index];
        Some((&self.pin_keys[index], site.input, site.ty.clone()))
    }
    pub(crate) fn pins_for_node(
        &self,
        graph: GraphId,
        node: Option<AuthorNodeId>,
    ) -> impl Iterator<Item = (&PinKey, &SourceLocation, bool, ValueType)> {
        node.and_then(|node| self.pins_by_node.get(&(graph, node)))
            .into_iter()
            .flatten()
            .map(|index| {
                let site = &self.debug_pins[*index];
                (
                    &self.pin_keys[*index],
                    &site.source,
                    site.input,
                    site.ty.clone(),
                )
            })
    }
    pub(crate) fn legacy_entry(
        entry: Arc<CompiledEntry>,
        budget: &crate::run_support::RunBudget,
    ) -> Result<Arc<EntryDirectory>, String> {
        let count = entry
            .inputs
            .len()
            .checked_add(entry.outputs.len())
            .ok_or("execution retained data budget exhausted")?;
        let text = entry.inputs.iter().chain(&entry.outputs).try_fold(
            entry.node.len(),
            |total, port| {
                total
                    .checked_add(port.name.len())
                    .ok_or("execution retained data budget exhausted")
            },
        )?;
        let mut reservation = IndexBudget {
            bytes: 0,
            limit: usize::MAX,
        };
        reservation.charge(std::mem::size_of::<EntryDirectory>() + 64)?;
        reservation.rows::<(EntryPort, PortId, String)>(count, text)?;
        budget.retain(reservation.bytes)?;
        Ok(Arc::new(EntryDirectory::from_arc(entry)))
    }
}
