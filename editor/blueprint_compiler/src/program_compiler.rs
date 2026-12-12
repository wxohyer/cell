//! Definition-to-program compiler. No Project, storage, Widget or live host reads.
use crate::*;
use blueprint::{
    CompiledEntry, CompiledHandler, CompiledProgram, CompiledPublicImplementation,
    CompiledPublicInterface, DebugSourceKind, EntryKey, EntryPort, Graph, HostOperationSpec, Node,
    NodeKind, SourceLocation, SourceMap, SourceOwner, Value, ValueType,
};
use blueprint_definition::{FunctionPurity, InterfaceVisibility};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
mod call_outputs;
mod declarations;
mod entries;
mod graphs;
mod verify;
pub use declarations::{
    compiled_import_sources, compiled_library_sources, normalize_compiled_signature,
};
pub use verify::validate_sync_entries;
mod host_signature_types;
mod trial;
pub use host_signature_types::{
    host_signature_for_operation, host_signatures, host_signatures_for_definition,
    host_signatures_with_context, validate_host_catalog,
};
pub use trial::{graph_run_definition, trial_definition};

#[derive(Clone, Copy, Debug)]
pub enum CompileModuleKind {
    Blueprint { main_graph: GraphId },
    Ui,
    Scene,
    Prefab,
    Effect,
    Utility,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgramCompileError {
    pub graph: Option<GraphId>,
    pub node: Option<NodeId>,
    pub message: String,
}
impl std::fmt::Display for ProgramCompileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} (graph {:?}, node {:?})",
            self.message, self.graph, self.node
        )
    }
}
impl std::error::Error for ProgramCompileError {}
impl ProgramCompileError {
    /// User-facing names resolved from the same frozen definition as compilation.
    pub fn describe(&self, definition: &BlueprintDefinition) -> String {
        let Some(graph) = self
            .graph
            .and_then(|id| definition.graphs.iter().find(|g| g.id == id))
        else {
            return self.message.clone();
        };
        let callable = definition
            .interfaces
            .iter()
            .find(|export| export.graph == Some(graph.id));
        let scope = callable.map_or_else(
            || format!("图“{}”", graph.name),
            |export| match export.kind {
                InterfaceKind::Task => format!("异步任务“{}”", export.name),
                InterfaceKind::Command => format!("命令“{}”", export.name),
                _ => format!("函数“{}”", export.name),
            },
        );
        match self
            .node
            .and_then(|id| graph.data.nodes.iter().find(|node| node.id == id))
        {
            Some(node) => format!("{scope} → 节点“{}”：{}", node.title, self.message),
            None => format!("{scope}：{}", self.message),
        }
    }
}
fn error(message: impl Into<String>) -> ProgramCompileError {
    ProgramCompileError {
        graph: None,
        node: None,
        message: message.into(),
    }
}
fn node_error(graph: GraphId, node: NodeId, message: impl Into<String>) -> ProgramCompileError {
    ProgramCompileError {
        graph: Some(graph),
        node: Some(node),
        message: message.into(),
    }
}
pub fn runtime_type(ty: PinType) -> Result<ValueType, ProgramCompileError> {
    Ok(match ty {
        PinType::Boolean => ValueType::Bool,
        PinType::Integer => ValueType::Int,
        PinType::Number => ValueType::Float,
        PinType::String => ValueType::Str,
        PinType::Text => ValueType::Text,
        PinType::Name => ValueType::Name,
        PinType::Color => ValueType::Color,
        PinType::Vector => ValueType::Vector,
        PinType::Object => ValueType::Object,
        PinType::Handle => ValueType::Handle,
        PinType::Resource => ValueType::Resource,
        PinType::Bytes => ValueType::Bytes,
        PinType::Any => ValueType::Any,
        PinType::NamedType(_)
        | PinType::ImportedType { .. }
        | PinType::LibraryType { .. }
        | PinType::ImportedLibraryType { .. } => {
            return Err(error(
                "nominal runtime type requires exact definition source context",
            ));
        }
        PinType::Flow => return Err(error("execution pin cannot be a runtime value")),
    })
}
pub fn author_type(ty: &ValueType) -> Result<PinType, ProgramCompileError> {
    Ok(match ty {
        ValueType::Bool => PinType::Boolean,
        ValueType::Int => PinType::Integer,
        ValueType::Float => PinType::Number,
        ValueType::Str => PinType::String,
        ValueType::Text => PinType::Text,
        ValueType::Name => PinType::Name,
        ValueType::Color => PinType::Color,
        ValueType::Vector => PinType::Vector,
        ValueType::Object => PinType::Object,
        ValueType::Handle => PinType::Handle,
        ValueType::Resource => PinType::Resource,
        ValueType::Bytes => PinType::Bytes,
        ValueType::Any => PinType::Any,
        ValueType::Typed(_) => {
            return Err(error(
                "typed host type requires a definition-qualified contract",
            ));
        }
        ValueType::None => return Err(error("nil cannot define a host port")),
    })
}

fn entry_ports(
    ports: &[PortDeclaration],
    resolver: &impl Fn(PinType) -> Result<ValueType, ProgramCompileError>,
) -> Result<Vec<EntryPort>, ProgramCompileError> {
    ports
        .iter()
        .map(|p| {
            Ok(EntryPort {
                id: p.id,
                name: p.name.clone(),
                ty: resolver(p.data_type)?,
            })
        })
        .collect()
}
fn runtime_id(id: NodeId) -> String {
    format!("editor_{id}")
}
fn input_event_entry_id(id: NodeId, phase: BlueprintInputPhase) -> String {
    match phase {
        BlueprintInputPhase::Pressed => runtime_id(id),
        BlueprintInputPhase::Released => format!("{}_released", runtime_id(id)),
    }
}

pub struct CompileDefinitionInput<'a> {
    pub owner: SourceOwner,
    pub source: blueprint::DefinitionSourceKey,
    pub definition: &'a BlueprintDefinition,
    pub required_bindings: &'a BTreeMap<BindingId, blueprint::CompiledBindingRequirement>,
    pub host_specs: &'a [HostOperationSpec],
    pub library_catalog: &'a [crate::LibraryCatalogEntry],
    pub imports: &'a BTreeMap<ImportId, blueprint::CompiledPublicSignature>,
    pub module: CompileModuleKind,
}
pub fn compile_definition(
    input: CompileDefinitionInput<'_>,
) -> Result<CompiledProgram, ProgramCompileError> {
    compile_definition_with_types(input, &BTreeMap::new())
}
pub fn compile_definition_with_types(
    input: CompileDefinitionInput<'_>,
    types: &blueprint::TypeTable,
) -> Result<CompiledProgram, ProgramCompileError> {
    let CompileDefinitionInput {
        owner,
        definition,
        host_specs,
        library_catalog,
        module,
        ..
    } = input;
    if owner.definition != definition.id {
        return Err(error("source owner definition mismatch"));
    }
    definition
        .validate(Default::default())
        .map_err(|e| error(e.to_string()))?;
    if let CompileModuleKind::Blueprint { main_graph } = module
        && (definition.graph(main_graph).is_none()
            || definition
                .main_event_graph
                .is_some_and(|main| main != main_graph))
    {
        return Err(error(
            "Blueprint main graph must match its actual current event canvas",
        ));
    }
    let library_sources =
        crate::function_library::resolve_frozen_library_types(definition, library_catalog)
            .map_err(error)?;
    let context = crate::typed_compiler::ResolvedTypeContext {
        definition: input.source,
        public_imports: input.imports,
        library_imports: &library_sources,
    };
    let signatures = host_signatures_with_context(definition, host_specs, &context)?;

    let mut program = declarations::resolve(&input, types, &context)?;
    graphs::lower_graphs(&input, &context, &signatures, &mut program)?;
    entries::register(&input, &context, &mut program)?;
    verify::verify_program(definition, &program)?;
    Ok(program)
}
