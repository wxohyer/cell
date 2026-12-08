//! 蓝图编译程序模型门面：定义运行时句柄与 CompiledProgram 结构，并拆分校验、错误图、宿主接口与单元测试子模块。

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
    PublicSlot(RuntimePublicSlotHandle),
}
pub use blueprint_definition::{ObjectKind, ResourceKind};
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct RuntimePublicSlotHandle {
    pub owner: OwnerHandle,
    pub resource: FrozenResourceRef,
    pub slot: CellId,
    pub generation: u64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct RuntimeObjectHandle {
    pub owner: OwnerHandle,
    pub kind: ObjectKind,
    pub object: CellId,
    pub generation: u64,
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
    pub debug_sources: HashMap<(GraphId, NodeId), crate::DebugSourceKind>,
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
    pub definition_source: Option<crate::DefinitionSourceKey>,
    pub types: crate::TypeTable,
    pub library_type_sources:
        BTreeMap<blueprint_definition::LibraryImportId, Arc<crate::LibraryTypeSource>>,
    pub locals: BTreeMap<
        GraphId,
        BTreeMap<blueprint_definition::LocalVariableId, crate::CompiledLocalVariable>,
    >,
    pub required_bindings:
        BTreeMap<blueprint_definition::BindingId, crate::CompiledBindingRequirement>,
    pub public_signatures: BTreeMap<ExportId, crate::CompiledPublicSignature>,
    pub import_signatures: BTreeMap<blueprint_definition::ImportId, crate::CompiledPublicSignature>,
    pub import_templates:
        BTreeMap<blueprint_definition::ImportId, crate::CompiledInterfaceImportTemplate>,
    pub graphs: BTreeMap<GraphId, Arc<Graph>>,
    pub entries: BTreeMap<EntryKey, CompiledEntry>,
    pub function_purities: BTreeMap<ExportId, blueprint_definition::FunctionPurity>,
    pub sources: SourceMap,
    pub variables: BTreeMap<VariableId, (ValueType, Value)>,
    pub handlers: Vec<CompiledHandler>,
    pub event_schemas: BTreeMap<EventId, Vec<EntryPort>>,
    pub public_interfaces: BTreeMap<ExportId, CompiledPublicInterface>,
    pub imports: BTreeMap<blueprint_definition::ImportId, CompiledInterfaceImport>,
    pub public_events: std::collections::BTreeSet<EventId>,
    pub startup: Vec<EntryKey>,
    pub required_specs: Vec<HostOperationSpec>,
    pub required_library_calls: Vec<Arc<crate::CompiledLibraryCall>>,
    pub variable_bindings: BTreeMap<VariableId, blueprint_definition::BindingId>,
    pub bindings: BTreeMap<blueprint_definition::BindingId, CompiledBinding>,
}

mod error_graph;
mod host;
mod validation;

use error_graph::{CaptureReturnSchema, validate_library_error_graph};
pub use host::*;

#[cfg(test)]
mod stock_catalog_tests;
