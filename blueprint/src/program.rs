//! Compiler/runtime boundary. No editor, project store, widgets or platform events.
use crate::{Graph, NodeId, Value, ValueType};
use blueprint_definition::{
    BlueprintPinId, DefinitionId, EventId, ExportId, GraphId, HandlerId, NodeId as AuthorNodeId,
    PortId, VariableId,
};
use cell_id::CellId;
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
    time::Duration,
};
cell_id::define_id!(pub struct RunId("bprun"));
cell_id::define_id!(pub struct OwnerId("bpowner"));
cell_id::define_id!(pub struct BehaviorInstanceId("bpinstance"));
cell_id::define_id!(pub struct InvocationId("bpinvocation"));
cell_id::define_id!(pub struct TaskId("bptask"));
cell_id::define_id!(pub struct FrameId("bpframe"));
cell_id::define_id!(pub struct HostTaskId("bphosttask"));
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct RunHandle {
    pub run: RunId,
    pub generation: u64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct InvocationHandle {
    pub instance: InstanceHandle,
    pub invocation: InvocationId,
    pub generation: u64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct TaskHandle {
    pub instance: InstanceHandle,
    pub task: TaskId,
    pub generation: u64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct FrameHandle {
    pub invocation: InvocationHandle,
    pub frame: FrameId,
    pub generation: u64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct OwnerHandle {
    pub run: RunId,
    pub owner: OwnerId,
    pub generation: u64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct InstanceHandle {
    pub owner: OwnerHandle,
    pub instance: BehaviorInstanceId,
    pub generation: u64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct HostTaskHandle {
    pub instance: InstanceHandle,
    pub task: HostTaskId,
    pub generation: u64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum RuntimeHandle {
    Owner(OwnerHandle),
    Instance(InstanceHandle),
    HostTask(HostTaskHandle),
    Object(RuntimeObjectHandle),
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum ObjectKind {
    UiInstance,
    UiWidget,
    SceneInstance,
    PrefabInstance,
    Entity,
    Component,
    Animator,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct RuntimeObjectHandle {
    pub owner: OwnerHandle,
    pub kind: ObjectKind,
    pub object: CellId,
    pub generation: u64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum ResourceKind {
    Blueprint,
    Ui,
    Scene,
    Prefab,
    Model,
    Material,
    Texture,
    Animation,
    Effect,
    Gaussian,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum ResourceVersion {
    Published {
        revision: CellId,
    },
    Author {
        project_revision: u64,
        document_revision: u64,
        fingerprint: [u8; 32],
    },
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct FrozenResourceRef {
    pub project: CellId,
    pub resource: CellId,
    pub kind: ResourceKind,
    pub version: ResourceVersion,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LocalSource {
    pub owner: SourceOwner,
    pub kind: ObjectKind,
    pub object: CellId,
}
#[derive(Clone, Debug, PartialEq)]
pub enum CompiledBinding {
    Resource(FrozenResourceRef),
    Local(LocalSource),
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct InvocationScope {
    pub run: RunId,
    pub owner: OwnerHandle,
    pub instance: InstanceHandle,
    pub invocation: InvocationId,
    pub task: TaskId,
}
impl InvocationScope {
    pub fn validate(&self) -> Result<(), String> {
        if self.run != self.owner.run || self.owner != self.instance.owner {
            return Err("invocation scope has a foreign run or owner".into());
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct SourceOwner {
    pub project: CellId,
    pub resource: CellId,
    pub definition: DefinitionId,
}
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct SourceLocation {
    pub owner: SourceOwner,
    pub graph: GraphId,
    pub node: Option<AuthorNodeId>,
    pub pin: Option<BlueprintPinId>,
    pub port: Option<PortId>,
}
#[derive(Clone, Debug, Default)]
pub struct SourceMap {
    pub nodes: HashMap<(GraphId, NodeId), SourceLocation>,
    pub pins: HashMap<(GraphId, NodeId, String), SourceLocation>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum EntryKey {
    Handler(HandlerId),
    Function(ExportId),
    Task(ExportId),
}
#[derive(Clone, Debug, PartialEq)]
pub struct EntryPort {
    pub id: PortId,
    pub name: String,
    pub ty: ValueType,
}
#[derive(Clone, Debug)]
pub struct CompiledEntry {
    pub graph: GraphId,
    pub node: NodeId,
    pub inputs: Vec<EntryPort>,
    pub outputs: Vec<EntryPort>,
}
#[derive(Clone, Debug)]
pub struct CompiledHandler {
    pub event: EventId,
    pub entry: EntryKey,
    pub order: u32,
    pub host_event: String,
    pub target: Option<blueprint_definition::BindingId>,
}
#[derive(Clone, Debug)]
pub struct CompiledProgram {
    pub owner: SourceOwner,
    pub graphs: BTreeMap<GraphId, Arc<Graph>>,
    pub entries: BTreeMap<EntryKey, CompiledEntry>,
    pub sources: SourceMap,
    pub variables: BTreeMap<VariableId, (ValueType, Value)>,
    pub handlers: Vec<CompiledHandler>,
    pub event_schemas: BTreeMap<EventId, Vec<EntryPort>>,
    pub public_events: std::collections::BTreeSet<EventId>,
    pub startup: Vec<EntryKey>,
    pub required_specs: Vec<HostOperationSpec>,
    pub variable_bindings: BTreeMap<VariableId, blueprint_definition::BindingId>,
    pub bindings: BTreeMap<blueprint_definition::BindingId, CompiledBinding>,
}
impl CompiledProgram {
    pub fn validate(&self) -> Result<(), String> {
        let limits = blueprint_definition::DefinitionLimits::default();
        if self.graphs.len() > limits.graphs
            || self
                .graphs
                .values()
                .map(|graph| graph.nodes.len())
                .sum::<usize>()
                > limits.nodes
            || self.entries.len() > limits.declarations
            || self.variables.len() > limits.declarations
            || self.bindings.len() > limits.declarations
        {
            return Err("compiled program structure exceeds definition bounds".into());
        }
        let mut pins = 0usize;
        let mut bytes = 0usize;
        for graph in self.graphs.values() {
            for node in graph.nodes.values() {
                pins = pins
                    .saturating_add(node.input_types.len())
                    .saturating_add(node.output_types.len());
                bytes = bytes
                    .saturating_add(node.id.len())
                    .saturating_add(node.label.as_ref().map_or(0, String::len));
                for key in node.input_types.keys().chain(node.output_types.keys()) {
                    bytes = bytes.saturating_add(key.len());
                }
                if let crate::NodeKind::Const { value } = &node.kind {
                    if crate::execution::value_bytes(value) > 1024 * 1024 {
                        return Err("compiled constant exceeds single-value budget".into());
                    }
                    bytes = bytes.saturating_add(crate::execution::value_bytes(value));
                }
            }
        }
        if pins > limits.ports || bytes > limits.text_bytes {
            return Err("compiled graph metadata exceeds pin/text budgets".into());
        }
        for (id, (ty, value)) in &self.variables {
            let pending_binding = value == &Value::None
                && self
                    .variable_bindings
                    .get(id)
                    .and_then(|binding| self.bindings.get(binding))
                    .is_some_and(|binding| {
                        ty.can_cast_from(match binding {
                            CompiledBinding::Resource(_) => ValueType::Resource,
                            CompiledBinding::Local(_) => ValueType::Handle,
                        })
                    });
            if crate::execution::value_bytes(value) > 1024 * 1024
                || !pending_binding && !ty.can_cast_from(value.value_type())
            {
                return Err("compiled variable default has invalid type or size".into());
            }
        }
        for (_key, entry) in &self.entries {
            let graph = self
                .graphs
                .get(&entry.graph)
                .ok_or("compiled entry graph is missing")?;
            if !graph.nodes.contains_key(&entry.node) {
                return Err("compiled entry node is missing".into());
            }
            for ports in [&entry.inputs, &entry.outputs] {
                let mut ids = std::collections::BTreeSet::new();
                let mut names = std::collections::BTreeSet::new();
                if ports.len() > 256
                    || ports.iter().any(|port| {
                        port.name.is_empty()
                            || port.name.len() > 1024
                            || !ids.insert(port.id)
                            || !names.insert(&port.name)
                    })
                {
                    return Err("entry port declaration is invalid".into());
                }
            }
        }
        for ((graph, node), source) in &self.sources.nodes {
            if !self
                .graphs
                .get(graph)
                .is_some_and(|graph| graph.nodes.contains_key(node))
                || source.graph != *graph
                || source.owner != self.owner
            {
                return Err("node source map has a foreign identity".into());
            }
        }
        for ((graph, node, pin), source) in &self.sources.pins {
            if !self
                .graphs
                .get(graph)
                .and_then(|graph| graph.nodes.get(node))
                .is_some_and(|node| {
                    node.input_types.contains_key(pin)
                        || node.output_types.contains_key(pin)
                        || node.kind.has_execution_output(pin)
                        || node.kind.has_execution_input() && (pin == "exec" || pin == "in")
                })
                || source.graph != *graph
                || source.owner != self.owner
            {
                return Err("pin source map has a foreign identity".into());
            }
        }
        if self.event_schemas.len() > limits.declarations
            || self.handlers.len() > limits.declarations
        {
            return Err("program event/handler declaration budget exhausted".into());
        }
        let mut event_ports = 0usize;
        for ports in self.event_schemas.values() {
            event_ports = event_ports.saturating_add(ports.len());
            let mut ids = std::collections::BTreeSet::new();
            let mut names = std::collections::BTreeSet::new();
            if ports.len() > 256
                || ports.iter().any(|port| {
                    port.name.is_empty()
                        || port.name.len() > 1024
                        || !ids.insert(port.id)
                        || !names.insert(&port.name)
                })
            {
                return Err("event signature is invalid".into());
            }
        }
        if event_ports > limits.ports {
            return Err("program event port budget exhausted".into());
        }
        for event in &self.public_events {
            if !self.event_schemas.contains_key(event) {
                return Err("public event has no signature".into());
            }
        }
        for handler in &self.handlers {
            let entry = self
                .entries
                .get(&handler.entry)
                .ok_or("handler entry is undeclared")?;
            let event = self
                .event_schemas
                .get(&handler.event)
                .ok_or("handler event is undeclared")?;
            if &entry.inputs != event {
                return Err("handler signature differs from the frozen event".into());
            }
        }
        let mut specs = std::collections::BTreeSet::new();
        for spec in &self.required_specs {
            spec.validate()?;
            if !specs.insert(spec.operation) {
                return Err("host operation is declared more than once".into());
            }
        }
        for (variable, binding) in &self.variable_bindings {
            if !self.variables.contains_key(variable) || !self.bindings.contains_key(binding) {
                return Err("variable initial binding is undeclared".into());
            }
        }
        Ok(())
    }
    pub fn new(owner: SourceOwner) -> Self {
        Self {
            owner,
            graphs: BTreeMap::new(),
            entries: BTreeMap::new(),
            sources: SourceMap::default(),
            variables: BTreeMap::new(),
            handlers: Vec::new(),
            event_schemas: BTreeMap::new(),
            public_events: std::collections::BTreeSet::new(),
            startup: Vec::new(),
            required_specs: Vec::new(),
            variable_bindings: BTreeMap::new(),
            bindings: BTreeMap::new(),
        }
    }
}
pub type NamedValues = BTreeMap<PortId, Value>;
pub type HostValues = BTreeMap<String, Value>;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExecutionLimits {
    pub steps: u64,
    pub depth: usize,
    pub retained_bytes: usize,
    pub value_bytes: usize,
}
impl Default for ExecutionLimits {
    fn default() -> Self {
        Self {
            steps: 100_000,
            depth: 64,
            retained_bytes: 16 * 1024 * 1024,
            value_bytes: 1024 * 1024,
        }
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct EffectCallId {
    pub invocation: InvocationId,
    pub frame: FrameId,
    pub node: NodeId,
    pub ordinal: u64,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Suspension {
    Delay(Duration),
    WaitEvent {
        event: EventId,
        target: InstanceHandle,
    },
    HostTask {
        ticket: HostTaskHandle,
    },
}
#[derive(Clone, Debug, PartialEq)]
pub enum InvocationState {
    Ready,
    Yielded,
    Suspended(Suspension),
    Completed(NamedValues),
    Cancelled,
    Faulted(String),
}
#[derive(Clone, Debug, PartialEq)]
pub struct StepResult {
    pub state: InvocationState,
    pub steps_consumed: u32,
}
#[derive(Clone, Debug, PartialEq)]
pub enum ResumePayload {
    DelayElapsed,
    Event {
        event: EventId,
        target: InstanceHandle,
        values: NamedValues,
    },
    HostTask {
        ticket: HostTaskHandle,
        result: Result<HostValues, String>,
    },
}
pub use blueprint_definition::{HostOperation, HostOperationKind};
#[derive(Clone, Debug, PartialEq)]
pub struct HostParameter {
    pub name: String,
    pub ty: ValueType,
    pub object_kind: Option<ObjectKind>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct HostOperationSpec {
    pub operation: HostOperation,
    pub version: u32,
    pub kind: HostOperationKind,
    pub inputs: Vec<HostParameter>,
    pub outputs: Vec<HostParameter>,
}
impl HostOperationSpec {
    pub fn validate(&self) -> Result<(), String> {
        if self.version == 0 || self.kind != self.operation.kind() {
            return Err("host operation version/kind is invalid".into());
        }
        for ports in [&self.inputs, &self.outputs] {
            let mut names = std::collections::BTreeSet::new();
            if ports.len() > 256
                || ports.iter().any(|port| {
                    port.name.is_empty()
                        || port.name.len() > 1024
                        || !names.insert(&port.name)
                        || port.object_kind.is_some() && port.ty != ValueType::Handle
                })
            {
                return Err("host operation port schema is invalid".into());
            }
        }
        Ok(())
    }
}
/// Host tasks distinguish the initiating call from explicit lifetime ownership. M3 uses
/// the invocation owner; application navigation may opt into ApplicationScope later.
#[derive(Clone, Debug)]
pub struct HostTaskRequest {
    pub origin: InvocationScope,
    pub lifecycle_owner: OwnerHandle,
    pub call: EffectCallId,
    pub operation: HostOperation,
    pub arguments: HostValues,
}
/// The runtime owns model state and checks handle liveness and scope. VM never reads Widgets.
pub trait Host {
    /// A command queued a structural host change. The scheduler must service
    /// that boundary before any subsequent node or invocation can run.
    fn safe_point_required(&self) -> bool {
        false
    }
    fn variable_get(
        &mut self,
        scope: &InvocationScope,
        variable: VariableId,
    ) -> Result<Value, String>;
    fn variable_set(
        &mut self,
        scope: &InvocationScope,
        variable: VariableId,
        value: Value,
    ) -> Result<(), String>;
    fn self_value(&mut self, scope: &InvocationScope) -> Result<Value, String>;
    fn owner_value(&mut self, scope: &InvocationScope) -> Result<Value, String> {
        Ok(Value::Handle(RuntimeHandle::Owner(scope.owner)))
    }
    fn binding_get(
        &mut self,
        _scope: &InvocationScope,
        _binding: blueprint_definition::BindingId,
    ) -> Result<Value, String> {
        Err("binding has not been resolved by this runtime host".into())
    }
    fn emit_event(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _event: EventId,
        _target: InstanceHandle,
        _values: NamedValues,
    ) -> Result<(), String> {
        Err("event dispatcher unavailable".into())
    }
    fn operation_spec(&self, operation: HostOperation) -> Option<HostOperationSpec>;
    fn state_epoch(&self, scope: &InvocationScope) -> u64;
    fn query(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        operation: HostOperation,
        arguments: HostValues,
    ) -> Result<HostValues, String>;
    fn command(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        operation: HostOperation,
        arguments: HostValues,
    ) -> Result<HostValues, String>;
    fn begin_task(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        operation: HostOperation,
        arguments: HostValues,
    ) -> Result<HostTaskHandle, String>;
    fn cancel_task(&mut self, _scope: &InvocationScope, _ticket: HostTaskHandle) {}
}

/// Canonical v1 operation inventory. Publication is a type contract, not implementation status.
/// A runtime must register only operations it implements and match the frozen spec exactly.
pub fn builtin_operation_specs() -> Vec<HostOperationSpec> {
    let param = |name: &str, ty: ValueType, object_kind: Option<ObjectKind>| HostParameter {
        name: name.into(),
        ty,
        object_kind,
    };
    let widget = || param("target", ValueType::Handle, Some(ObjectKind::UiWidget));
    let entity = || param("target", ValueType::Handle, Some(ObjectKind::Entity));
    let animator = || param("target", ValueType::Handle, Some(ObjectKind::Animator));
    let resource = || param("resource", ValueType::Resource, None);
    HostOperation::ALL
        .into_iter()
        .map(|operation| {
            use HostOperation::*;
            let (inputs, outputs) = match operation {
                UiCreate => (
                    vec![resource()],
                    vec![param("instance", ValueType::Handle, None)],
                ),
                UiMount => (
                    vec![
                        param("instance", ValueType::Handle, None),
                        param("region", ValueType::Name, None),
                    ],
                    vec![],
                ),
                UiClose => (vec![param("instance", ValueType::Handle, None)], vec![]),
                UiGetText => (vec![widget()], vec![param("value", ValueType::Text, None)]),
                UiSetText => (
                    vec![widget(), param("value", ValueType::Text, None)],
                    vec![],
                ),
                UiGetValue => (vec![widget()], vec![param("value", ValueType::Any, None)]),
                UiSetValue => (vec![widget(), param("value", ValueType::Any, None)], vec![]),
                UiSetVisible | UiSetEnabled => (
                    vec![widget(), param("value", ValueType::Bool, None)],
                    vec![],
                ),
                UiFocus => (vec![widget()], vec![]),
                SceneLoad | SceneReplace => (
                    vec![resource()],
                    vec![param("scene", ValueType::Handle, None)],
                ),
                SceneInstantiatePrefab => (
                    vec![resource(), param("scene", ValueType::Handle, None)],
                    vec![param("instance", ValueType::Handle, None)],
                ),
                SceneGetTransform => (
                    vec![entity()],
                    vec![
                        param("translation", ValueType::Vector, None),
                        param("rotation_euler_degrees", ValueType::Vector, None),
                        param("scale", ValueType::Vector, None),
                    ],
                ),
                SceneSetTransform => (
                    vec![
                        entity(),
                        param("translation", ValueType::Vector, None),
                        param("rotation_euler_degrees", ValueType::Vector, None),
                        param("scale", ValueType::Vector, None),
                    ],
                    vec![],
                ),
                SceneSetActive => (
                    vec![entity(), param("value", ValueType::Bool, None)],
                    vec![],
                ),
                AnimatorPlay => (
                    vec![animator(), param("clip", ValueType::Name, None)],
                    vec![],
                ),
                AnimatorPause | AnimatorResume | AnimatorStop => (vec![animator()], vec![]),
                AnimatorSeek => (
                    vec![animator(), param("time", ValueType::Float, None)],
                    vec![],
                ),
                AnimatorSetSpeed => (
                    vec![animator(), param("value", ValueType::Float, None)],
                    vec![],
                ),
                AnimatorSetLoop => (
                    vec![animator(), param("value", ValueType::Bool, None)],
                    vec![],
                ),
                RuntimeLog => (vec![param("value", ValueType::Any, None)], vec![]),
            };
            HostOperationSpec {
                operation,
                version: 1,
                kind: operation.kind(),
                inputs,
                outputs,
            }
        })
        .collect()
}
