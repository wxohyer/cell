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
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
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
    pub public_ports:
        HashMap<(GraphId, NodeId, String), (blueprint_definition::QualifiedInterface, PortId)>,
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
#[derive(Clone, Debug, PartialEq)]
pub enum CompiledPublicImplementation {
    Property {
        variable: VariableId,
    },
    Entry {
        entry: EntryKey,
    },
    /// Exported (foreign-visible) port -> callee event's local port.
    Event {
        event: EventId,
        port_map: BTreeMap<PortId, PortId>,
    },
}
#[derive(Clone, Debug, PartialEq)]
pub struct CompiledPublicInterface {
    pub signature: blueprint_definition::PublicInterfaceSignature,
    pub implementation: CompiledPublicImplementation,
}
#[derive(Clone, Debug, PartialEq)]
pub struct CompiledInterfaceImport {
    pub resource: FrozenResourceRef,
    pub signature: blueprint_definition::PublicInterfaceSignature,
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
    pub public_interfaces: BTreeMap<ExportId, CompiledPublicInterface>,
    pub imports: BTreeMap<blueprint_definition::ImportId, CompiledInterfaceImport>,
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
        if self
            .imports
            .len()
            .saturating_add(self.public_interfaces.len())
            > limits.declarations
        {
            return Err("public declaration budget exhausted".into());
        }
        for (id, public) in &self.public_interfaces {
            public.signature.validate().map_err(|e| e.to_string())?;
            let q = public.signature.qualified;
            if q.export != *id
                || q.project != self.owner.project
                || q.owner_asset != self.owner.resource
                || q.definition != self.owner.definition
            {
                return Err("public export qualified identity mismatch".into());
            }
            match &public.implementation {
                CompiledPublicImplementation::Property { variable } => {
                    if public.signature.kind != blueprint_definition::InterfaceKind::Property
                        || self.variables.get(variable).map(|v| v.0)
                            != Some(public_value_type(public.signature.outputs[0].data_type)?)
                    {
                        return Err("public property implementation mismatch".into());
                    }
                }
                CompiledPublicImplementation::Entry { entry } => {
                    let e = self.entries.get(entry).ok_or("public entry missing")?;
                    if !matches!(
                        public.signature.kind,
                        blueprint_definition::InterfaceKind::Command
                            | blueprint_definition::InterfaceKind::Function
                    ) || *entry != EntryKey::Function(*id)
                        || !public_ports_match(&public.signature.inputs, &e.inputs)?
                        || !public_ports_match(&public.signature.outputs, &e.outputs)?
                    {
                        return Err("public entry implementation mismatch".into());
                    }
                }
                CompiledPublicImplementation::Event { event, port_map } => {
                    let ports = self
                        .event_schemas
                        .get(event)
                        .ok_or("public event missing")?;
                    if public.signature.kind != blueprint_definition::InterfaceKind::Event
                        || port_map.len() != public.signature.inputs.len()
                        || ports.len() != port_map.len()
                        || public.signature.inputs.iter().any(|p| {
                            port_map
                                .get(&p.id)
                                .and_then(|id| ports.iter().find(|v| v.id == *id))
                                .is_none_or(|v| {
                                    v.name != p.name
                                        || Some(v.ty) != public_value_type(p.data_type).ok()
                                })
                        })
                    {
                        return Err("public event implementation mismatch".into());
                    }
                }
            }
        }
        for import in self.imports.values() {
            import.signature.validate().map_err(|e| e.to_string())?;
            if import.resource.project != import.signature.qualified.project
                || import.resource.resource != import.signature.qualified.owner_asset
            {
                return Err("public import frozen source mismatch".into());
            }
            bytes = bytes.saturating_add(import.signature.text_bytes());
        }
        if bytes > limits.text_bytes {
            return Err("public interface metadata exceeds text budget".into());
        }
        for graph in self.graphs.values() {
            for node in graph.nodes.values() {
                let (id, mode) = match &node.kind {
                    crate::NodeKind::PublicCall { import, .. } => (*import, 0),
                    crate::NodeKind::GetPublicProperty { import, .. } => (*import, 1),
                    crate::NodeKind::SubscribePublicSignal { import, .. } => (*import, 2),
                    _ => continue,
                };
                let signature = &self
                    .imports
                    .get(&id)
                    .ok_or("node public import missing")?
                    .signature;
                let expected_inputs: BTreeMap<_, _> = signature
                    .inputs
                    .iter()
                    .map(|p| Ok((p.id.to_string(), public_value_type(p.data_type)?)))
                    .collect::<Result<_, String>>()?;
                let expected_outputs: BTreeMap<_, _> = signature
                    .outputs
                    .iter()
                    .map(|p| Ok((p.id.to_string(), public_value_type(p.data_type)?)))
                    .collect::<Result<_, String>>()?;
                match (&node.kind, mode) {
                    (
                        crate::NodeKind::PublicCall {
                            inputs, outputs, ..
                        },
                        0,
                    ) => {
                        let mut expected = expected_inputs;
                        expected.insert("target".into(), ValueType::Handle);
                        let expected_out =
                            if signature.kind == blueprint_definition::InterfaceKind::Property {
                                BTreeMap::new()
                            } else {
                                expected_outputs
                            };
                        if *inputs != expected
                            || *outputs != expected_out
                            || !matches!(
                                signature.kind,
                                blueprint_definition::InterfaceKind::Command
                                    | blueprint_definition::InterfaceKind::Function
                                    | blueprint_definition::InterfaceKind::Property
                            )
                        {
                            return Err("public call node signature mismatch".into());
                        }
                    }
                    (crate::NodeKind::GetPublicProperty { port, ty, .. }, 1) => {
                        if signature.kind != blueprint_definition::InterfaceKind::Property
                            || signature.outputs[0].id != *port
                            || public_value_type(signature.outputs[0].data_type)? != *ty
                        {
                            return Err("public getter node signature mismatch".into());
                        }
                    }
                    (crate::NodeKind::SubscribePublicSignal { event, .. }, 2) => {
                        let e = self
                            .event_schemas
                            .get(event)
                            .ok_or("signal receiver missing")?;
                        if signature.kind != blueprint_definition::InterfaceKind::Event
                            || signature.inputs.len() != e.len()
                            || signature.inputs.iter().zip(e).any(|(p, e)| {
                                p.name != e.name
                                    || Some(e.ty) != public_value_type(p.data_type).ok()
                            })
                        {
                            return Err("signal receiver signature mismatch".into());
                        }
                    }
                    _ => return Err("invalid public node".into()),
                }
            }
        }
        for ((graph, node, pin), (qualified, port)) in &self.sources.public_ports {
            if !self
                .sources
                .pins
                .contains_key(&(*graph, node.clone(), pin.clone()))
                || !self.imports.values().any(|i| {
                    i.signature.qualified == *qualified
                        && i.signature
                            .inputs
                            .iter()
                            .chain(&i.signature.outputs)
                            .any(|p| p.id == *port)
                })
            {
                return Err("foreign public port source map mismatch".into());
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
            public_interfaces: BTreeMap::new(),
            imports: BTreeMap::new(),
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
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RuntimeMessageChannel {
    Screen,
    Console,
}
#[derive(Clone, PartialEq)]
pub struct RuntimeMessage {
    pub scope: InvocationScope,
    pub call: EffectCallId,
    pub source: SourceLocation,
    pub channel: RuntimeMessageChannel,
    pub text: String,
    pub color: [f32; 4],
    pub duration: Duration,
    pub key: Option<String>,
}
impl std::fmt::Debug for RuntimeMessage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RuntimeMessage")
            .field("scope", &self.scope)
            .field("call", &self.call)
            .field("source", &self.source)
            .field("channel", &self.channel)
            .field("text", &"<redacted>")
            .field("key", &self.key.as_ref().map(|_| "<redacted>"))
            .field("duration", &self.duration)
            .field("color", &self.color)
            .finish()
    }
}
impl RuntimeMessage {
    /// Payload accounting excludes fixed-size protocol fields.
    pub fn byte_len(&self) -> usize {
        self.text
            .len()
            .saturating_add(self.key.as_ref().map_or(0, String::len))
            .saturating_add(self.call.node.len())
    }
    pub fn validate(&self) -> Result<(), String> {
        self.scope.validate()?;
        if self.call.invocation != self.scope.invocation {
            return Err("runtime message source/scope mismatch".into());
        }
        if self.text.len() > 1024 * 1024
            || self.key.as_ref().is_some_and(|k| k.len() > 1024 * 1024)
            || self.call.node.len() > 1024
            || self.color.iter().any(|v| !v.is_finite())
        {
            return Err("runtime message value/metadata budget exceeded".into());
        }
        Ok(())
    }
}
pub trait Host {
    /// Receives one effect's complete bounded message batch atomically. Text is
    /// intended for the actual UI/console sink; generic observations redact it.
    fn publish_messages(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _messages: Vec<RuntimeMessage>,
    ) -> Result<(), String> {
        Ok(())
    }

    /// A command queued a structural host change. The scheduler must service
    /// that boundary before any subsequent node or invocation can run.
    fn get_public_property(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _import: blueprint_definition::ImportId,
        _target: RuntimeHandle,
    ) -> Result<Value, String> {
        Err("public property dispatcher unavailable".into())
    }
    fn begin_public_call(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _import: blueprint_definition::ImportId,
        _target: RuntimeHandle,
        _values: NamedValues,
    ) -> Result<HostTaskHandle, String> {
        Err("public call dispatcher unavailable".into())
    }
    fn subscribe_public_signal(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _import: blueprint_definition::ImportId,
        _target: RuntimeHandle,
        _event: EventId,
    ) -> Result<(), String> {
        Err("public signal dispatcher unavailable".into())
    }
    /// Transient preflight input for a service dispatch. This is cumulative
    /// charged invocation data, not a measurement of physical heap usage.
    fn invocation_retained_bytes(&mut self, _scope: &InvocationScope, _bytes: usize) {}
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
                SceneDestroyPrefab => (vec![param("target", ValueType::Handle, None)], vec![]),
                AnimatorGetPhase => (
                    vec![animator()],
                    vec![
                        param("seconds", ValueType::Float, None),
                        param("phase", ValueType::Float, None),
                        param("cycles", ValueType::Int, None),
                    ],
                ),
                SceneGetPrefabInstance => (
                    vec![param(
                        "target",
                        ValueType::Handle,
                        Some(ObjectKind::Component),
                    )],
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

fn public_value_type(ty: blueprint_definition::PinType) -> Result<ValueType, String> {
    use blueprint_definition::PinType as P;
    Ok(match ty {
        P::Boolean => ValueType::Bool,
        P::Integer => ValueType::Int,
        P::Number => ValueType::Float,
        P::String => ValueType::Str,
        P::Text => ValueType::Text,
        P::Name => ValueType::Name,
        P::Color => ValueType::Color,
        P::Vector => ValueType::Vector,
        P::Handle => ValueType::Handle,
        _ => return Err("invalid public type".into()),
    })
}
fn public_ports_match(
    ports: &[blueprint_definition::PortDeclaration],
    entry: &[EntryPort],
) -> Result<bool, String> {
    if ports.len() != entry.len() {
        return Ok(false);
    }
    for (a, b) in ports.iter().zip(entry) {
        if a.id != b.id || a.name != b.name || public_value_type(a.data_type)? != b.ty {
            return Ok(false);
        }
    }
    Ok(true)
}
