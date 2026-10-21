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
impl CompiledProgram {
    pub fn function_purity(&self, id: ExportId) -> blueprint_definition::FunctionPurity {
        self.function_purities.get(&id).copied().unwrap_or_default()
    }

    fn validate_function_purities(&self) -> Result<(), String> {
        use blueprint_definition::FunctionPurity;
        for (id, purity) in &self.function_purities {
            let entry = self
                .entries
                .get(&EntryKey::Function(*id))
                .ok_or("function purity references an undeclared function")?;
            let graph = self
                .graphs
                .get(&entry.graph)
                .ok_or("function graph missing")?;
            if *purity == FunctionPurity::Pure {
                for node in graph.nodes.values() {
                    if node.kind.has_external_effect()
                        || node.kind.can_suspend()
                        || matches!(&node.kind, crate::NodeKind::LibraryFunction { call }
                            if call.error_mode() == blueprint_definition::LibraryErrorMode::CaptureBusiness)
                    {
                        return Err(format!(
                            "pure function contains an external effect or suspension: {}",
                            node.id
                        ));
                    }
                    let callee = match node.kind {
                        crate::NodeKind::CallFunction { export, .. } => Some(export),
                        crate::NodeKind::ForEach {
                            body: EntryKey::Function(export),
                            ..
                        } => Some(export),
                        crate::NodeKind::ForEach {
                            body: EntryKey::Task(_),
                            ..
                        } => return Err("pure function cannot iterate a task".into()),
                        _ => None,
                    };
                    if callee.is_some_and(|id| self.function_purity(id) != FunctionPurity::Pure) {
                        return Err("pure function cannot call an impure function".into());
                    }
                }
            }
        }
        for graph in self.graphs.values() {
            for node in graph.nodes.values() {
                let (key, declared) = match &node.kind {
                    crate::NodeKind::CallFunction { export, purity, .. } => {
                        (EntryKey::Function(*export), Some(*purity))
                    }
                    _ => continue,
                };
                let entry = self.entries.get(&key).ok_or("called entry is undeclared")?;
                if let (EntryKey::Function(id), Some(purity)) = (key, declared)
                    && purity != self.function_purity(id)
                {
                    return Err("call purity differs from the declared function".into());
                }
                for (actual, ports) in [
                    (&node.input_types, &entry.inputs),
                    (&node.output_types, &entry.outputs),
                ] {
                    if actual.len() != ports.len()
                        || ports.iter().any(|port| {
                            actual
                                .get(&port.id.to_string())
                                .or_else(|| actual.get(&port.name))
                                != Some(&port.ty)
                        })
                    {
                        return Err("function call signature differs from its entry".into());
                    }
                }
            }
        }
        Ok(())
    }
    pub fn import_signature(
        &self,
        import: &blueprint_definition::ImportId,
    ) -> Option<&blueprint_definition::PublicInterfaceSignature> {
        self.import_templates
            .get(import)
            .map(|value| &value.signature)
            .or_else(|| self.imports.get(import).map(|value| &value.signature))
    }
    pub fn resolve_pin_type(&self, ty: blueprint_definition::PinType) -> Result<ValueType, String> {
        use blueprint_definition::PinType as P;
        match ty {
            P::NamedType(id) => {
                let source = self
                    .definition_source
                    .ok_or("named type lacks code source")?;
                let key = crate::TypeKey {
                    source: source.into(),
                    id,
                };
                if !self.types.contains_key(&key) {
                    return Err("named type is undeclared".into());
                }
                Ok(ValueType::Typed(key))
            }
            P::ImportedType { import, type_id } => {
                let signature = self
                    .import_signatures
                    .get(&import)
                    .ok_or("imported type lacks resolved import signature")?;
                let source = Self::contract_source(signature, type_id)?;
                let key = crate::TypeKey {
                    source: source.into(),
                    id: type_id,
                };
                if !self.types.contains_key(&key) {
                    return Err("imported type is undeclared".into());
                }
                Ok(ValueType::Typed(key))
            }
            P::LibraryType { import, type_id } => self.library_type(import, type_id),
            P::ImportedLibraryType {
                import,
                library,
                type_id,
            } => {
                let signature = self
                    .import_signatures
                    .get(&import)
                    .ok_or("library type lacks resolved public import")?;
                let source = signature
                    .library_type_sources
                    .get(&library)
                    .ok_or("public library source is missing")?;
                self.checked_library_type(source, type_id)
            }
            _ => builtin_value_type(ty),
        }
    }
    pub fn library_type(
        &self,
        import: blueprint_definition::LibraryImportId,
        type_id: blueprint_definition::TypeId,
    ) -> Result<ValueType, String> {
        let source = self
            .library_type_sources
            .get(&import)
            .ok_or("library type lacks actual import source")?;
        self.checked_library_type(source, type_id)
    }
    fn checked_library_type(
        &self,
        source: &Arc<crate::LibraryTypeSource>,
        id: blueprint_definition::TypeId,
    ) -> Result<ValueType, String> {
        let key = crate::TypeKey {
            source: crate::TypeSource::Library(source.clone()),
            id,
        };
        let canonical = self
            .types
            .get_key_value(&key)
            .ok_or("library type is undeclared in receiver table")?
            .0;
        Ok(ValueType::Typed(canonical.clone()))
    }
    fn contract_source(
        signature: &crate::CompiledPublicSignature,
        id: blueprint_definition::TypeId,
    ) -> Result<crate::DefinitionSourceKey, String> {
        let address = signature
            .declaration
            .unique_definition_type_address(id)
            .map_err(|error| error.to_string())?;
        let blueprint_definition::PublicTypeContract::Definition {
            source: declaration,
            ..
        } = signature
            .declaration
            .type_contract(address)
            .map_err(|error| error.to_string())?
        else {
            return Err("definition contract requires actual definition source".into());
        };
        let local = signature
            .declaration
            .required_types
            .iter()
            .any(|ty| ty.id == id);
        let sources = std::iter::once(signature.definition_source)
            .chain(signature.type_sources.values().copied().filter(|_| !local))
            .filter(|source| {
                source.resource.project == declaration.project
                    && source.resource.resource == declaration.asset
                    && source.definition == declaration.definition
                    && declaration.pinned_revision.is_none_or(|revision| {
                        source.resource.version == ResourceVersion::Published { revision }
                    })
            })
            .collect::<std::collections::BTreeSet<_>>();
        if sources.len() != 1 {
            return Err("ambiguous or missing frozen public type source".into());
        }
        Ok(*sources.first().unwrap())
    }
    fn signature_type(
        &self,
        signature: &blueprint_definition::PublicInterfaceSignature,
        port: &blueprint_definition::PortDeclaration,
    ) -> Result<ValueType, String> {
        use blueprint_definition::PinType as P;
        let resolved = self
            .public_signatures
            .values()
            .chain(self.import_signatures.values())
            .find(|resolved| &resolved.declaration == signature);
        if let Some(resolved) = resolved {
            let compiled = resolved
                .inputs
                .iter()
                .chain(&resolved.outputs)
                .find(|candidate| candidate.id == port.id && candidate.name == port.name)
                .ok_or("resolved public port identity missing")?;
            let expected = match port.data_type {
                P::NamedType(id) => ValueType::Typed(crate::TypeKey {
                    source: Self::contract_source(resolved, id)?.into(),
                    id,
                }),
                P::ImportedType { type_id, .. } => ValueType::Typed(crate::TypeKey {
                    source: Self::contract_source(resolved, type_id)?.into(),
                    id: type_id,
                }),
                P::LibraryType { import, type_id }
                | P::ImportedLibraryType {
                    library: import,
                    type_id,
                    ..
                } => {
                    let source = resolved
                        .library_type_sources
                        .get(&import)
                        .ok_or("public library type has no frozen source")?;
                    self.checked_library_type(source, type_id)?
                }
                ty => builtin_value_type(ty)?,
            };
            if compiled.ty != expected {
                return Err("resolved public port type differs from declaration".into());
            }
            if let ValueType::Typed(ref key) = expected
                && !self.types.contains_key(&key)
            {
                return Err("public type table closure missing".into());
            }
            Ok(expected)
        } else {
            public_value_type(port.data_type)
        }
    }
    fn public_ports_match(
        &self,
        signature: &blueprint_definition::PublicInterfaceSignature,
        ports: &[blueprint_definition::PortDeclaration],
        entry: &[EntryPort],
    ) -> Result<bool, String> {
        if ports.len() != entry.len() {
            return Ok(false);
        }
        for (decl, compiled) in ports.iter().zip(entry) {
            if decl.id != compiled.id
                || decl.name != compiled.name
                || self.signature_type(signature, decl)? != compiled.ty
            {
                return Ok(false);
            }
        }
        Ok(true)
    }
    fn validate_resolved_signature(
        &self,
        raw: &blueprint_definition::PublicInterfaceSignature,
        resolved: &crate::CompiledPublicSignature,
    ) -> Result<(), String> {
        if let Some(source) = &raw.declaration_source {
            if source.project != resolved.definition_source.resource.project
                || source.asset != resolved.definition_source.resource.resource
                || source.definition != resolved.definition_source.definition
            {
                return Err("declared public code source differs from resolved code".into());
            }
            if let Some(pin) = source.pinned_revision
                && !matches!(resolved.definition_source.resource.version,ResourceVersion::Published {revision} if revision==pin)
            {
                return Err("public source pin differs from frozen code".into());
            }
        }
        if raw != &resolved.declaration
            || raw.qualified.project != resolved.definition_source.resource.project
            || raw.qualified.definition != resolved.definition_source.definition
            || raw.inputs.len() != resolved.inputs.len()
            || raw.outputs.len() != resolved.outputs.len()
        {
            return Err("resolved signature declaration/source/arity mismatch".into());
        }
        if resolved.library_type_sources.len() != raw.required_library_types.len() {
            return Err("public library source set differs from retained contract".into());
        }
        for import in &raw.required_library_types {
            let source = resolved
                .library_type_sources
                .get(&import.id)
                .ok_or("public library source missing actual import")?;
            if source.identity() != &import.library.identity()
                || source.package_source() != import.package_source
            {
                return Err("public library identity/provenance differs".into());
            }
            let first = import
                .callables
                .first()
                .ok_or("public library lacks exact publication")?;
            let publication = match (&source.publication(), &first.implementation) {
                (
                    crate::LibraryTypePublication::Builtin { release, targets },
                    blueprint_definition::function_library::ImplementationRef::Builtin {
                        implementation_release,
                        targets: actual,
                    },
                ) => {
                    release == implementation_release
                        && targets.len() == actual.len()
                        && targets.iter().all(|target| actual.contains(target))
                }
                (
                    crate::LibraryTypePublication::Wasm { package_digest },
                    blueprint_definition::function_library::ImplementationRef::Wasm {
                        package_digest: actual,
                        ..
                    },
                ) => package_digest == actual,
                _ => false,
            };
            if !publication {
                return Err("public library publication differs".into());
            }
            let table = crate::compile_library_type_table(source, &import.library.types)?;
            for (key, body) in table {
                if self.types.get(&key) != Some(&body) {
                    return Err(
                        "public library declaration closure differs from actual receiver table"
                            .into(),
                    );
                }
            }
        }
        for (raw, compiled) in raw
            .inputs
            .iter()
            .chain(&raw.outputs)
            .zip(resolved.inputs.iter().chain(&resolved.outputs))
        {
            if raw.id != compiled.id
                || raw.name != compiled.name
                || self.signature_type(&resolved.declaration, raw)? != compiled.ty
            {
                return Err("resolved signature port mismatch".into());
            }
        }
        Ok(())
    }
    pub fn new_with_source(
        owner: SourceOwner,
        source: crate::DefinitionSourceKey,
    ) -> Result<Self, String> {
        if owner.project != source.resource.project
            || owner.resource != source.resource.resource
            || owner.definition != source.definition
        {
            return Err("definition source differs from code owner".into());
        }
        let mut program = Self::new(owner);
        program.definition_source = Some(source);
        Ok(program)
    }
    pub fn validate(&self) -> Result<(), String> {
        crate::validate_type_table(&self.types)?;
        self.validate_function_purities()?;
        if self.required_library_calls.len() > 256
            || self
                .required_library_calls
                .iter()
                .map(|c| c.retained_bytes())
                .fold(0usize, usize::saturating_add)
                > 4 * 1024 * 1024
        {
            return Err("compiled library bindings exceed budget".into());
        }
        for call in &self.required_library_calls {
            if let Some(target) = call.context_target() {
                if self.required_bindings.get(&target)
                    != Some(&crate::CompiledBindingRequirement::Local {
                        object_kind: call
                            .spec()
                            .host_context
                            .ok_or("bound library context metadata is missing")?
                            .bound_object_kind()
                            .ok_or("expected bound object context")?,
                    })
                {
                    return Err(
                        "bound library context differs from required local object kind".into(),
                    );
                }
            }
            if let Some(import) = call.public_context_import() {
                call.validate_public_signature(
                    self.import_signatures
                        .get(&import)
                        .ok_or("public library import is missing")?,
                )?;
            }
            call.preflight_parameter_projection(&self.types, Default::default())
                .map_err(|e| e.to_string())?;
        }
        for graph in self.graphs.values() {
            for node in graph.nodes.values() {
                if let crate::NodeKind::LibraryFunction { call }
                | crate::NodeKind::LibraryTask { call } = &node.kind
                {
                    let mut expected_outputs = call.output_types();
                    expected_outputs.extend(call.error_output_types());
                    if !self
                        .required_library_calls
                        .iter()
                        .any(|registered| Arc::ptr_eq(registered, call))
                        || call.is_task()
                            != matches!(node.kind, crate::NodeKind::LibraryTask { .. })
                        || node.input_types.iter().collect::<BTreeMap<_, _>>()
                            != call.input_types().iter().collect::<BTreeMap<_, _>>()
                        || node.output_types.iter().collect::<BTreeMap<_, _>>()
                            != expected_outputs.iter().collect::<BTreeMap<_, _>>()
                        || node.outputs.len() != expected_outputs.len()
                        || node
                            .outputs
                            .iter()
                            .any(|pin| !expected_outputs.contains_key(pin))
                        || node
                            .outputs
                            .iter()
                            .collect::<std::collections::BTreeSet<_>>()
                            .len()
                            != node.outputs.len()
                    {
                        return Err("library node differs from frozen binding".into());
                    }
                    for (pin, (source, output)) in &node.inputs {
                        if graph
                            .nodes
                            .get(source)
                            .is_none_or(|n| n.output_type(output) != node.input_type(pin))
                        {
                            return Err("library input requires exact type; use an explicit conversion node".into());
                        }
                    }
                }
            }
        }
        if !self.required_bindings.is_empty() && self.definition_source.is_none() {
            return Err("static binding code requires exact definition source".into());
        }
        for (graph, node) in self.sources.debug_sources.keys() {
            if !self
                .graphs
                .get(graph)
                .is_some_and(|graph| graph.nodes.contains_key(node))
            {
                return Err("debug boundary has foreign graph/node identity".into());
            }
        }
        if let Some(source) = self.definition_source
            && (source.resource.project != self.owner.project
                || source.resource.resource != self.owner.resource
                || source.definition != self.owner.definition)
        {
            return Err("definition source differs from code owner".into());
        }
        if !self.types.is_empty() && self.definition_source.is_none() {
            return Err("typed program requires exact definition source".into());
        }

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
            || self
                .bindings
                .len()
                .saturating_add(self.required_bindings.len())
                > limits.declarations
        {
            return Err("compiled program structure exceeds definition bounds".into());
        }
        let mut pins = 0usize;
        let mut bytes = self
            .types
            .values()
            .map(|decl| match decl {
                crate::CompiledTypeDeclaration::Array { .. } => {
                    std::mem::size_of::<crate::CompiledTypeDeclaration>()
                }
                crate::CompiledTypeDeclaration::Struct { fields } => fields
                    .values()
                    .map(|field| {
                        field
                            .name
                            .len()
                            .saturating_add(std::mem::size_of::<crate::CompiledStructField>())
                    })
                    .fold(0usize, usize::saturating_add),
                crate::CompiledTypeDeclaration::Enum { variants } => variants
                    .values()
                    .map(|name| name.len().saturating_add(32))
                    .fold(0usize, usize::saturating_add),
            })
            .fold(0usize, usize::saturating_add);
        bytes = bytes
            .checked_add(self.type_source_bytes()?)
            .ok_or("compiled type source budget overflow")?;
        for graph in self.graphs.values() {
            for node in graph.nodes.values() {
                crate::validate_collection_node(&self.types, &self.entries, node)?;
                for ty in node.input_types.values().chain(node.output_types.values()) {
                    if let ValueType::Typed(key) = ty
                        && !self.types.contains_key(key)
                    {
                        return Err("graph references unknown named type".into());
                    }
                }
                if let crate::NodeKind::Const { value } = &node.kind
                    && matches!(value.value_type(), ValueType::Typed(_))
                {
                    crate::validate_typed_value(
                        &self.types,
                        &value.value_type(),
                        value,
                        Default::default(),
                    )?;
                }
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
                    crate::visit_value(value, Default::default(), |value| {
                        if matches!(value, Value::Bytes(_)) {
                            return Err("compiled constants cannot contain runtime Bytes".into());
                        }
                        Ok(())
                    })?;
                    if crate::run_support::value_bytes(value) > 1024 * 1024 {
                        return Err("compiled constant exceeds single-value budget".into());
                    }
                    bytes = bytes.saturating_add(crate::run_support::value_bytes(value));
                }
            }
        }
        if pins > limits.ports || bytes > limits.text_bytes {
            return Err("compiled graph metadata exceeds pin/text budgets".into());
        }
        for (graph, locals) in &self.locals {
            if !self.graphs.contains_key(graph) || locals.len() > 256 {
                return Err("local declaration graph/budget invalid".into());
            }
            let mut names = std::collections::BTreeSet::new();
            for (id, local) in locals {
                if *id != local.id
                    || local.name.trim().is_empty()
                    || local.name.len() > 1024
                    || !names.insert(&local.name)
                    || !local.data_type.can_cast_from(&local.default.value_type())
                {
                    return Err("local declaration identity/type/name invalid".into());
                }
                crate::visit_value(&local.default, Default::default(), |value| {
                    if matches!(
                        value,
                        Value::Handle(_) | Value::Resource(_) | Value::Object(_) | Value::Bytes(_)
                    ) {
                        return Err("local defaults cannot contain runtime references".into());
                    }
                    Ok(())
                })?;
                if matches!(local.data_type, ValueType::Typed(_)) {
                    crate::validate_typed_value(
                        &self.types,
                        &local.data_type,
                        &local.default,
                        Default::default(),
                    )?;
                }
                bytes = bytes
                    .saturating_add(local.name.len())
                    .saturating_add(crate::run_support::value_bytes(&local.default));
            }
        }
        for (graph, nodes) in &self.graphs {
            for node in nodes.nodes.values() {
                match &node.kind {
                    crate::NodeKind::GetLocal { variable, ty }
                    | crate::NodeKind::SetLocal { variable, ty }
                        if self
                            .locals
                            .get(graph)
                            .and_then(|locals| locals.get(variable))
                            .is_none_or(|local| local.data_type != *ty) =>
                    {
                        return Err("node references undeclared/current-graph local".into());
                    }
                    _ => {}
                }
            }
        }
        for (id, (ty, value)) in &self.variables {
            if matches!(ty, ValueType::Typed(_)) {
                crate::validate_typed_value(&self.types, ty, value, Default::default())?;
            }
            let pending_binding = value == &Value::None
                && self
                    .variable_bindings
                    .get(id)
                    .and_then(|binding| {
                        self.bindings
                            .get(binding)
                            .map(|binding| match binding {
                                CompiledBinding::Resource(_) => ValueType::Resource,
                                CompiledBinding::Local(_) => ValueType::Handle,
                            })
                            .or_else(|| {
                                self.required_bindings
                                    .get(binding)
                                    .map(|binding| match binding {
                                        crate::CompiledBindingRequirement::Resource { .. } => {
                                            ValueType::Resource
                                        }
                                        crate::CompiledBindingRequirement::Local { .. } => {
                                            ValueType::Handle
                                        }
                                    })
                            })
                    })
                    .is_some_and(|binding| ty.can_cast_from(&binding));
            crate::visit_value(value, Default::default(), |value| {
                if matches!(value, Value::Bytes(_)) {
                    return Err("compiled variable defaults cannot contain runtime Bytes".into());
                }
                Ok(())
            })?;
            if crate::run_support::value_bytes(value) > 1024 * 1024
                || !pending_binding
                    && !(*ty == ValueType::Bytes && *value == Value::None)
                    && !ty.can_cast_from(&value.value_type())
            {
                return Err("compiled variable default has invalid type or size".into());
            }
        }
        for entry in self.entries.values() {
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
            .saturating_add(self.import_templates.len())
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
                        || self.variables.get(variable).map(|v| v.0.clone())
                            != Some(
                                self.signature_type(
                                    &public.signature,
                                    &public.signature.outputs[0],
                                )?,
                            )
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
                            | blueprint_definition::InterfaceKind::Task
                    ) || *entry
                        != if public.signature.kind == blueprint_definition::InterfaceKind::Task {
                            EntryKey::Task(*id)
                        } else {
                            EntryKey::Function(*id)
                        }
                        || !self.public_ports_match(
                            &public.signature,
                            &public.signature.inputs,
                            &e.inputs,
                        )?
                        || !self.public_ports_match(
                            &public.signature,
                            &public.signature.outputs,
                            &e.outputs,
                        )?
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
                                        || Some(v.ty.clone())
                                            != self.signature_type(&public.signature, p).ok()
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
        for (id, template) in &self.import_templates {
            template
                .signature
                .validate()
                .map_err(|error| error.to_string())?;
            if self.imports.contains_key(id)
                || !self.required_bindings.contains_key(&template.binding)
                || !self.import_signatures.contains_key(id)
            {
                return Err("formal import lacks static binding/resolved contract or duplicates concrete import".into());
            }
            bytes = bytes.saturating_add(template.signature.text_bytes());
        }
        for (id, signature) in &self.public_signatures {
            let raw = &self
                .public_interfaces
                .get(id)
                .ok_or("resolved public signature has no declaration")?
                .signature;
            self.validate_resolved_signature(raw, signature)?;
        }
        for (id, signature) in &self.import_signatures {
            self.validate_resolved_signature(
                self.import_signature(id)
                    .ok_or("resolved import has no declaration")?,
                signature,
            )?;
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
                let signature = self
                    .import_signature(&id)
                    .ok_or("node public import missing")?;
                let expected_inputs: BTreeMap<_, _> = signature
                    .inputs
                    .iter()
                    .map(|p| Ok((p.id.to_string(), self.signature_type(signature, p)?)))
                    .collect::<Result<_, String>>()?;
                let expected_outputs: BTreeMap<_, _> = signature
                    .outputs
                    .iter()
                    .map(|p| Ok((p.id.to_string(), self.signature_type(signature, p)?)))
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
                                    | blueprint_definition::InterfaceKind::Task
                                    | blueprint_definition::InterfaceKind::Property
                            )
                        {
                            return Err("public call node signature mismatch".into());
                        }
                    }
                    (crate::NodeKind::GetPublicProperty { port, ty, .. }, 1) => {
                        if signature.kind != blueprint_definition::InterfaceKind::Property
                            || signature.outputs[0].id != *port
                            || self.signature_type(signature, &signature.outputs[0])? != *ty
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
                                    || Some(e.ty.clone()) != self.signature_type(signature, p).ok()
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
                || !self
                    .imports
                    .values()
                    .map(|value| &value.signature)
                    .chain(self.import_templates.values().map(|value| &value.signature))
                    .any(|signature| {
                        signature.qualified == *qualified
                            && signature
                                .inputs
                                .iter()
                                .chain(&signature.outputs)
                                .any(|decl| decl.id == *port)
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
            if !self.variables.contains_key(variable)
                || !(self.bindings.contains_key(binding)
                    || self.required_bindings.contains_key(binding))
            {
                return Err("variable initial binding is undeclared".into());
            }
        }
        self.validate_library_error_branches()?;
        Ok(())
    }
    /// Shared compiler/runtime protection for branch-exclusive captured results.
    /// A three-state flow analysis tracks the most recent visit of each call,
    /// rather than accepting a branch merely because it was visited in an older
    /// loop iteration. Every entry starts without an available result.
    pub fn validate_library_error_branches(&self) -> Result<(), String> {
        let limits = blueprint_definition::DefinitionLimits::default();
        if self.graphs.len() > limits.graphs
            || self.entries.len() > limits.declarations
            || self.required_library_calls.len() > 256
        {
            return Err("library capture validation exceeds structure budget".into());
        }
        let mut work = 0usize;
        for (id, graph) in &self.graphs {
            let roots = self
                .entries
                .values()
                .filter(|entry| entry.graph == *id)
                .map(|entry| {
                    (
                        entry.node.as_str(),
                        CaptureReturnSchema::Entry(&entry.outputs),
                    )
                });
            validate_library_error_graph(self, graph, roots, 0, &mut work)?;
        }
        Ok(())
    }
    pub fn new(owner: SourceOwner) -> Self {
        Self {
            owner,
            definition_source: None,
            types: Default::default(),
            library_type_sources: Default::default(),
            locals: Default::default(),
            required_bindings: Default::default(),
            public_signatures: Default::default(),
            import_signatures: Default::default(),
            import_templates: Default::default(),
            graphs: BTreeMap::new(),
            entries: BTreeMap::new(),
            function_purities: BTreeMap::new(),
            sources: SourceMap::default(),
            variables: BTreeMap::new(),
            handlers: Vec::new(),
            event_schemas: BTreeMap::new(),
            public_interfaces: BTreeMap::new(),
            imports: BTreeMap::new(),
            public_events: std::collections::BTreeSet::new(),
            startup: Vec::new(),
            required_specs: Vec::new(),
            required_library_calls: Vec::new(),
            variable_bindings: BTreeMap::new(),
            bindings: BTreeMap::new(),
        }
    }
}

fn capture_validation_work(work: &mut usize, count: usize) -> Result<(), String> {
    *work = work
        .checked_add(count)
        .filter(|n| *n <= 8_000_000)
        .ok_or("library capture validation exceeds work budget")?;
    Ok(())
}

#[derive(Clone, Copy)]
enum CaptureReturnSchema<'a> {
    Entry(&'a [EntryPort]),
    Legacy(&'a str, &'a ValueType),
}
impl CaptureReturnSchema<'_> {
    fn port_count(self) -> usize {
        match self {
            Self::Entry(ports) => ports.len(),
            Self::Legacy(..) => 1,
        }
    }
    fn text_bytes(self) -> usize {
        match self {
            Self::Entry(ports) => ports
                .iter()
                .fold(0usize, |n, p| n.saturating_add(p.name.len() + 64)),
            Self::Legacy(pin, _) => pin.len(),
        }
    }
    fn matches(self, outputs: &BTreeMap<String, ValueType>) -> bool {
        match self {
            Self::Entry(ports) => {
                outputs.len() == ports.len()
                    && ports
                        .iter()
                        .all(|port| outputs.get(&port.id.to_string()) == Some(&port.ty))
            }
            Self::Legacy(pin, ty) => outputs.len() == 1 && outputs.get(pin) == Some(ty),
        }
    }
}

fn validate_library_error_graph<'a>(
    program: &'a CompiledProgram,
    graph: &'a Graph,
    roots: impl Iterator<Item = (&'a str, CaptureReturnSchema<'a>)> + Clone,
    depth: usize,
    work: &mut usize,
) -> Result<(), String> {
    if depth >= 64 {
        return Err("library capture validation exceeds graph depth".into());
    }
    capture_validation_work(work, graph.nodes.len())?;
    let capture = |node: &crate::Node| {
        matches!(&node.kind,
        crate::NodeKind::LibraryTask { call } | crate::NodeKind::LibraryFunction { call }
            if call.error_mode() == blueprint_definition::LibraryErrorMode::CaptureBusiness)
    };
    let has_capture = graph.nodes.values().any(capture);
    if has_capture {
        let limits = blueprint_definition::DefinitionLimits::default();
        let mut edges = 0usize;
        let mut pins = 0usize;
        let return_ports = roots.clone().fold(0usize, |n, (_, schema)| {
            n.saturating_add(schema.port_count())
        });
        let mut text = roots.clone().fold(0usize, |n, (root, schema)| {
            n.saturating_add(root.len())
                .saturating_add(schema.text_bytes())
        });
        for node in graph.nodes.values() {
            edges = edges
                .saturating_add(node.inputs.len())
                .saturating_add(node.execution_outputs.len());
            text = text.saturating_add(node.id.len());
            pins = pins
                .saturating_add(node.input_types.len())
                .saturating_add(node.output_types.len())
                .saturating_add(node.outputs.len());
            for pin in node
                .input_types
                .keys()
                .chain(node.output_types.keys())
                .chain(&node.outputs)
            {
                text = text.saturating_add(pin.len());
            }
            for (pin, (source, output)) in &node.inputs {
                text = text
                    .saturating_add(pin.len())
                    .saturating_add(source.len())
                    .saturating_add(output.len());
            }
            for (pin, target) in &node.execution_outputs {
                text = text.saturating_add(pin.len()).saturating_add(target.len());
            }
        }
        // Includes Graph::validate scratch, borrowed indexes, adjacency capacity,
        // and all per-call queues/state arrays. Reserve before constructing them.
        let scratch = graph
            .nodes
            .len()
            .checked_mul(1024)
            .and_then(|n| edges.checked_mul(128).and_then(|e| n.checked_add(e)))
            .and_then(|n| pins.checked_mul(512).and_then(|p| n.checked_add(p)))
            .and_then(|n| {
                roots
                    .clone()
                    .count()
                    .checked_mul(128)
                    .and_then(|r| n.checked_add(r))
            })
            .ok_or("library capture validation scratch overflow")?;
        if graph.nodes.len() > limits.nodes
            || edges > limits.connections
            || pins > limits.ports * 2
            || return_ports > limits.ports
            || text > limits.text_bytes
            || scratch > crate::MAX_PREPARED_SCRATCH_BYTES
        {
            return Err("library capture validation exceeds scratch/graph budget".into());
        }
        graph.validate()?;
        let nodes = graph.nodes.values().collect::<Vec<_>>();
        let index = nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id.as_str(), i))
            .collect::<HashMap<_, _>>();
        let mut entry_roots = Vec::with_capacity(roots.clone().count());
        for (root, explicit_return) in roots.clone() {
            entry_roots.push((
                *index.get(root).ok_or("capture entry node is absent")?,
                explicit_return,
            ));
        }
        let mut data = vec![Vec::<(usize, &str)>::new(); nodes.len()];
        let mut flow = vec![Vec::<(&str, usize)>::new(); nodes.len()];
        for (i, node) in nodes.iter().enumerate() {
            for (source, output) in node.inputs.values() {
                data[*index
                    .get(source.as_str())
                    .ok_or("capture data source is absent")?]
                .push((i, output.as_str()));
            }
            for (pin, target) in &node.execution_outputs {
                flow[i].push((
                    pin.as_str(),
                    *index
                        .get(target.as_str())
                        .ok_or("capture flow target is absent")?,
                ));
            }
            if let crate::NodeKind::LibraryFunction { call }
            | crate::NodeKind::LibraryTask { call } = &node.kind
            {
                if let Some(target) = call.context_target() {
                    if program.required_bindings.get(&target)
                        != Some(&crate::CompiledBindingRequirement::Local {
                            object_kind: call
                                .spec()
                                .host_context
                                .ok_or("bound library context metadata is missing")?
                                .bound_object_kind()
                                .ok_or("expected bound object context")?,
                        })
                    {
                        return Err(
                            "bound library context differs from required local object kind".into(),
                        );
                    }
                }
                if let Some(import) = call.public_context_import() {
                    call.validate_public_signature(
                        program
                            .import_signatures
                            .get(&import)
                            .ok_or("public library import is missing")?,
                    )?;
                }
                let mut outputs = call.output_types();
                outputs.extend(call.error_output_types());
                if !program
                    .required_library_calls
                    .iter()
                    .any(|registered| Arc::ptr_eq(registered, call))
                    || call.is_task() != matches!(node.kind, crate::NodeKind::LibraryTask { .. })
                    || node.input_types.iter().collect::<BTreeMap<_, _>>()
                        != call.input_types().iter().collect::<BTreeMap<_, _>>()
                    || node.output_types.iter().collect::<BTreeMap<_, _>>()
                        != outputs.iter().collect::<BTreeMap<_, _>>()
                    || node.outputs.len() != outputs.len()
                    || node.outputs.iter().any(|pin| !outputs.contains_key(pin))
                    || node
                        .outputs
                        .iter()
                        .collect::<std::collections::BTreeSet<_>>()
                        .len()
                        != node.outputs.len()
                {
                    return Err("library capture node differs from frozen binding".into());
                }
            }
        }
        for (call_index, node) in nodes.iter().enumerate().filter(|(_, node)| capture(node)) {
            let (crate::NodeKind::LibraryTask { call } | crate::NodeKind::LibraryFunction { call }) =
                &node.kind
            else {
                unreachable!()
            };
            let success = call.output_types();
            let errors = call.error_output_types();
            // Pure data propagation ends at an actual effect consumer. Explicit
            // Variable/Local storage retains its existing, separately checked semantics.
            let mut required = vec![0u8; nodes.len()];
            let mut data_queue = Vec::with_capacity(nodes.len() * 2);
            for &(consumer, output) in &data[call_index] {
                let mask = if success.contains_key(output) {
                    1
                } else if errors.contains_key(output) {
                    2
                } else {
                    return Err("capture output is not a declared branch port".into());
                };
                if required[consumer] & mask == 0 {
                    required[consumer] |= mask;
                    if !nodes[consumer].kind.is_effect() {
                        data_queue.push((consumer, mask));
                    }
                }
            }
            while let Some((source, mask)) = data_queue.pop() {
                capture_validation_work(work, 1 + data[source].len())?;
                for &(consumer, _) in &data[source] {
                    let added = mask & !required[consumer];
                    if added != 0 {
                        required[consumer] |= added;
                        if !nodes[consumer].kind.is_effect() {
                            data_queue.push((consumer, added));
                        }
                    }
                }
            }
            // U=1, success=2, failure=4. A new call visit retires its old result;
            // each outgoing edge establishes only the current visit's branch.
            let mut states = vec![0u8; nodes.len()];
            let mut queue = Vec::with_capacity(nodes.len() * 3);
            for &(root, return_schema) in &entry_roots {
                capture_validation_work(work, nodes.len())?;
                states.fill(0);
                queue.clear();
                states[root] = 1;
                queue.push((root, 1));
                while let Some((i, state)) = queue.pop() {
                    capture_validation_work(work, 1 + flow[i].len())?;
                    let available = if i == call_index { 1 } else { state };
                    if required[i] & 1 != 0 && available != 2
                        || required[i] & 2 != 0 && available != 4
                    {
                        return Err(format!(
                            "library capture branch does not dominate data consumer {}",
                            nodes[i].id
                        ));
                    }
                    // An empty or wrong-schema Return is not proof: VM legacy
                    // return fallbacks could otherwise publish old error text.
                    if return_schema.port_count() != 0 {
                        if let crate::NodeKind::Return { outputs } = &nodes[i].kind {
                            capture_validation_work(work, return_schema.port_count())?;
                            if !return_schema.matches(outputs) {
                                return Err("captured library Return differs from complete stable entry outputs".into());
                            }
                        } else if flow[i].is_empty()
                            || ["then", "completed", "failed", "true", "false"]
                                .into_iter()
                                .any(|pin| {
                                    nodes[i].kind.has_execution_output(pin)
                                        && !nodes[i].execution_outputs.contains_key(pin)
                                })
                        {
                            return Err("captured library entry outputs require an explicit Return on every terminal branch".into());
                        }
                    }
                    for &(pin, next) in &flow[i] {
                        let next_state = if i == call_index {
                            match pin {
                                "completed" if call.is_task() => 2,
                                "then" if !call.is_task() => 2,
                                "failed" => 4,
                                _ => return Err("capture has a foreign branch".into()),
                            }
                        } else {
                            state
                        };
                        if states[next] & next_state == 0 {
                            states[next] |= next_state;
                            queue.push((next, next_state));
                        }
                    }
                }
            }
        }
    }
    // Legacy embedded graph entries are executable roots too. They cannot bypass
    // the same branch protection merely by living outside program.graphs.
    for node in graph.nodes.values() {
        if let crate::NodeKind::SubGraph {
            graph,
            entry,
            output_pin,
            output_ty,
            ..
        } = &node.kind
        {
            validate_library_error_graph(
                program,
                graph,
                std::iter::once((
                    entry.as_str(),
                    CaptureReturnSchema::Legacy(output_pin, output_ty),
                )),
                depth + 1,
                work,
            )?;
        }
    }
    Ok(())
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
    DebugPaused(Box<crate::DebugPause>),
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
    LibraryTask {
        ticket: HostTaskHandle,
        result: Result<HostValues, crate::LibraryCallError>,
    },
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
    fn validate_local_value(
        &mut self,
        _scope: &InvocationScope,
        _value: &Value,
    ) -> Result<(), String> {
        Ok(())
    }
    fn debug_install_identity(
        &self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
    ) -> Result<Option<crate::DebugInstallIdentity>, String> {
        Ok(None)
    }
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
    /// Resolve the frozen public endpoint without starting work. Runtime owns
    /// the endpoint kind and must revalidate it before accepting the call.
    fn public_call_is_synchronous(
        &self,
        _scope: &InvocationScope,
        _import: blueprint_definition::ImportId,
        _target: RuntimeHandle,
    ) -> Result<bool, String> {
        Ok(false)
    }
    /// Start only a Runtime-validated synchronous public endpoint. The ticket
    /// represents its resumable call chain, never permission for asynchronous work.
    fn begin_synchronous_public_call(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _import: blueprint_definition::ImportId,
        _target: RuntimeHandle,
        _values: NamedValues,
    ) -> Result<HostTaskHandle, String> {
        Err("synchronous public call dispatcher unavailable".into())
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
    /// True synchronous direct Number profile. The short-lived meter is backed
    /// by this invocation's original shared budget, including nested evaluations.
    fn library_sync_number(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _binding: &crate::CompiledLibraryCall,
        _input: f64,
        _meter: crate::LibrarySyncMeter,
    ) -> Result<f64, crate::LibraryCallError> {
        Err(crate::LibraryCallError::unavailable())
    }
    fn library_function(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _binding: &crate::CompiledLibraryCall,
        _arguments: NamedValues,
    ) -> Result<NamedValues, crate::LibraryCallError> {
        Err(crate::LibraryCallError::unavailable())
    }
    fn begin_library_task(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _binding: &crate::CompiledLibraryCall,
        _arguments: NamedValues,
    ) -> Result<HostTaskHandle, crate::LibraryCallError> {
        Err(crate::LibraryCallError::unavailable())
    }
    fn library_public_function(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _binding: &crate::CompiledLibraryCall,
        _target: RuntimeHandle,
        _arguments: NamedValues,
    ) -> Result<NamedValues, crate::LibraryCallError> {
        Err(crate::LibraryCallError::new(
            crate::LibraryCallErrorKind::Permission,
            "cell.library.public_context",
            "public context is not authorized",
        ))
    }
    fn begin_library_public_task(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _binding: &crate::CompiledLibraryCall,
        _target: RuntimeHandle,
        _arguments: NamedValues,
    ) -> Result<HostTaskHandle, crate::LibraryCallError> {
        Err(crate::LibraryCallError::new(
            crate::LibraryCallErrorKind::Permission,
            "cell.library.public_context",
            "public context is not authorized",
        ))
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
    let audio_source = || param("target", ValueType::Handle, Some(ObjectKind::AudioSource));
    let resource = || param("resource", ValueType::Resource, None);
    let plot_view = || {
        vec![
            param("actual_x_min", ValueType::Float, None),
            param("actual_x_max", ValueType::Float, None),
            param("actual_y_min", ValueType::Float, None),
            param("actual_y_max", ValueType::Float, None),
            param("revision", ValueType::Int, None),
            param("changed", ValueType::Bool, None),
        ]
    };
    HostOperation::ALL
        .into_iter()
        .map(|operation| {
            use HostOperation::*;
            let (inputs, outputs) = match operation {
                UiPlotSetViewport => (
                    vec![
                        widget(),
                        param("x_min", ValueType::Float, None),
                        param("x_max", ValueType::Float, None),
                        param("y_min", ValueType::Float, None),
                        param("y_max", ValueType::Float, None),
                        param("policy", ValueType::Name, None),
                    ],
                    plot_view(),
                ),
                UiPlotSetXRange | UiPlotSetYRange => (
                    vec![
                        widget(),
                        param("min", ValueType::Float, None),
                        param("max", ValueType::Float, None),
                        param("policy", ValueType::Name, None),
                    ],
                    plot_view(),
                ),
                UiPlotGetViewport => (
                    vec![widget()],
                    vec![
                        param("x_min", ValueType::Float, None),
                        param("x_max", ValueType::Float, None),
                        param("y_min", ValueType::Float, None),
                        param("y_max", ValueType::Float, None),
                        param("revision", ValueType::Int, None),
                        param("parameter_revision", ValueType::Int, None),
                    ],
                ),
                UiPlotSetNavigation => (
                    vec![
                        widget(),
                        param("pan_axes", ValueType::Name, None),
                        param("zoom_axes", ValueType::Name, None),
                        param("aspect", ValueType::Name, None),
                    ],
                    plot_view(),
                ),
                UiPlotResetView => (vec![widget()], plot_view()),
                UiPlotFit => {
                    let mut outputs = plot_view();
                    outputs.push(param("available", ValueType::Bool, None));
                    (
                        vec![
                            widget(),
                            param("mode", ValueType::Name, None),
                            param("padding", ValueType::Float, None),
                        ],
                        outputs,
                    )
                }
                UiPlotSetCurveVisible => (
                    vec![
                        widget(),
                        param("series", ValueType::Name, None),
                        param("visible", ValueType::Bool, None),
                    ],
                    vec![param("changed", ValueType::Bool, None)],
                ),
                UiPlotSetAnnotations => (
                    vec![
                        widget(),
                        param(
                            "items",
                            crate::plot_protocol::annotation_snapshot_type(),
                            None,
                        ),
                        param("expected_parameter_revision", ValueType::Int, None),
                    ],
                    vec![param("accepted", ValueType::Bool, None)],
                ),
                UiPlotAppendTracePoint => (
                    vec![
                        widget(),
                        param("trace", ValueType::Name, None),
                        param("x", ValueType::Float, None),
                        param("y", ValueType::Float, None),
                        param("expected_parameter_revision", ValueType::Int, None),
                        param("segment", ValueType::Int, None),
                        param("lifetime", ValueType::Float, None),
                    ],
                    vec![param("accepted", ValueType::Bool, None)],
                ),
                UiPlotClearTrace => (
                    vec![widget(), param("trace", ValueType::Name, None)],
                    vec![param("changed", ValueType::Bool, None)],
                ),
                BlueprintCreate | UiCreate => (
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
                BlueprintStart | BlueprintClose | UiClose => {
                    (vec![param("instance", ValueType::Handle, None)], vec![])
                }
                UiGetText => (vec![widget()], vec![param("value", ValueType::Text, None)]),
                UiSetText => (
                    vec![widget(), param("value", ValueType::Text, None)],
                    vec![],
                ),
                UiGetResourceInstance => (
                    vec![widget()],
                    vec![param("instance", ValueType::Handle, None)],
                ),
                UiGetSlot => (
                    vec![
                        param("target", ValueType::Handle, None),
                        param("slot", ValueType::Str, None),
                    ],
                    vec![param("slot_handle", ValueType::Handle, None)],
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
                AudioPlay | AudioPlayOneShot => (
                    vec![audio_source()],
                    vec![param("serial", ValueType::Int, None)],
                ),
                AudioPause | AudioResume | AudioStop => (vec![audio_source()], vec![]),
                AudioSeek => (
                    vec![audio_source(), param("time", ValueType::Float, None)],
                    vec![],
                ),
                AudioGetPosition => (
                    vec![audio_source()],
                    vec![
                        param("seconds", ValueType::Float, None),
                        param("valid", ValueType::Bool, None),
                        param("playing", ValueType::Bool, None),
                    ],
                ),
                AudioSetVolume | AudioSetPitch => (
                    vec![audio_source(), param("value", ValueType::Float, None)],
                    vec![],
                ),
                AudioFade => (
                    vec![
                        audio_source(),
                        param("value", ValueType::Float, None),
                        param("duration", ValueType::Float, None),
                    ],
                    vec![],
                ),
                AudioIsPlaying => (
                    vec![audio_source()],
                    vec![param("value", ValueType::Bool, None)],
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
pub fn builtin_value_type(ty: blueprint_definition::PinType) -> Result<ValueType, String> {
    use blueprint_definition::PinType as P;
    Ok(match ty {
        P::Integer => ValueType::Int,
        P::Number => ValueType::Float,
        P::Boolean => ValueType::Bool,
        P::String => ValueType::Str,
        P::Text => ValueType::Text,
        P::Name => ValueType::Name,
        P::Color => ValueType::Color,
        P::Vector => ValueType::Vector,
        P::Handle => ValueType::Handle,
        P::Resource => ValueType::Resource,
        P::Object => ValueType::Object,
        P::Any => ValueType::Any,
        _ => return Err("named/imported/flow type requires explicit context".into()),
    })
}

#[cfg(test)]
mod stock_catalog_tests {
    use super::*;
    #[test]
    fn audio_transport_has_frozen_typed_seconds_and_distinct_observation_outputs() {
        let specs = builtin_operation_specs();
        let seek = specs
            .iter()
            .find(|s| s.operation == HostOperation::AudioSeek)
            .unwrap();
        assert_eq!(seek.kind, HostOperationKind::Command);
        assert_eq!(
            seek.inputs
                .iter()
                .map(|p| (p.name.as_str(), p.ty.clone()))
                .collect::<Vec<_>>(),
            vec![("target", ValueType::Handle), ("time", ValueType::Float)]
        );
        assert!(seek.outputs.is_empty());
        let query = specs
            .iter()
            .find(|s| s.operation == HostOperation::AudioGetPosition)
            .unwrap();
        assert_eq!(query.kind, HostOperationKind::Query);
        assert_eq!(
            query
                .outputs
                .iter()
                .map(|p| (p.name.as_str(), p.ty.clone()))
                .collect::<Vec<_>>(),
            vec![
                ("seconds", ValueType::Float),
                ("valid", ValueType::Bool),
                ("playing", ValueType::Bool)
            ]
        );
        assert_eq!(query.inputs[0].object_kind, Some(ObjectKind::AudioSource));
        assert_eq!(seek.inputs[0].object_kind, Some(ObjectKind::AudioSource));
        for operation in [HostOperation::AudioSeek, HostOperation::AudioGetPosition] {
            assert_eq!(
                operation.identifier().parse::<HostOperation>().unwrap(),
                operation
            );
        }
    }
    #[test]
    fn complete_stock_catalog_has_unique_pin_names_across_both_directions() {
        let specs = builtin_operation_specs();
        assert_eq!(specs.len(), HostOperation::ALL.len());
        for spec in &specs {
            spec.validate().unwrap();
            let mut names = std::collections::BTreeSet::new();
            for port in spec.inputs.iter().chain(&spec.outputs) {
                assert!(
                    names.insert(&port.name),
                    "duplicate stock pin {:?} {}",
                    spec.operation,
                    port.name
                );
            }
        }
        let spec = specs
            .iter()
            .find(|spec| spec.operation == HostOperation::UiGetSlot)
            .unwrap();
        assert_eq!(spec.inputs[1].name, "slot");
        assert_eq!(spec.outputs[0].name, "slot_handle");
    }
}
