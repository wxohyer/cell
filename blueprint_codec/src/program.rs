//! Complete compiled-program DTO; tables rebuild sharing, never process memory.
use crate::{convert::*, special::*};
use blueprint::*;
use blueprint_definition as def;
use blueprint_definition::{EventId, ExportId, GraphId, VariableId};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProgramData {
    pub owner: <SourceOwner as Codec>::Data,
    pub definition_source: <Option<blueprint::DefinitionSourceKey> as Codec>::Data,
    pub types: <blueprint::TypeTable as Codec>::Data,
    pub library_type_sources: <BTreeMap<def::LibraryImportId, Arc<blueprint::LibraryTypeSource>> as Codec>::Data,
    pub locals: <BTreeMap<
        GraphId,
        BTreeMap<def::LocalVariableId, blueprint::CompiledLocalVariable>,
    > as Codec>::Data,
    pub required_bindings: <BTreeMap<def::BindingId, blueprint::CompiledBindingRequirement> as Codec>::Data,
    pub public_signatures: <BTreeMap<ExportId, blueprint::CompiledPublicSignature> as Codec>::Data,
    pub import_signatures: <BTreeMap<def::ImportId, blueprint::CompiledPublicSignature> as Codec>::Data,
    pub import_templates: <BTreeMap<def::ImportId, blueprint::CompiledInterfaceImportTemplate> as Codec>::Data,
    pub graphs: <BTreeMap<GraphId, Arc<Graph>> as Codec>::Data,
    pub entries: <BTreeMap<EntryKey, CompiledEntry> as Codec>::Data,
    pub function_purities: <BTreeMap<ExportId, def::FunctionPurity> as Codec>::Data,
    pub sources: <SourceMap as Codec>::Data,
    pub variables: <BTreeMap<VariableId, (ValueType, Value)> as Codec>::Data,
    pub handlers: <Vec<CompiledHandler> as Codec>::Data,
    pub event_schemas: <BTreeMap<EventId, Vec<EntryPort>> as Codec>::Data,
    pub public_interfaces: <BTreeMap<ExportId, CompiledPublicInterface> as Codec>::Data,
    pub imports: <BTreeMap<def::ImportId, CompiledInterfaceImport> as Codec>::Data,
    pub public_events: <std::collections::BTreeSet<EventId> as Codec>::Data,
    pub startup: <Vec<EntryKey> as Codec>::Data,
    pub required_specs: <Vec<HostOperationSpec> as Codec>::Data,
    pub required_library_calls: Vec<LibraryCallData>,
    pub variable_bindings: <BTreeMap<VariableId, def::BindingId> as Codec>::Data,
    pub bindings: <BTreeMap<def::BindingId, CompiledBinding> as Codec>::Data,
}
impl Codec for CompiledProgram {
    type Data = ProgramData;
    fn encode(&self, c: &mut EncodeContext<'_>) -> Result<Self::Data, String> {
        c.tick()?;
        Ok(ProgramData {
            owner: self.owner.encode(c)?,
            definition_source: self.definition_source.encode(c)?,
            types: self.types.encode(c)?,
            library_type_sources: self.library_type_sources.encode(c)?,
            locals: self.locals.encode(c)?,
            required_bindings: self.required_bindings.encode(c)?,
            public_signatures: self.public_signatures.encode(c)?,
            import_signatures: self.import_signatures.encode(c)?,
            import_templates: self.import_templates.encode(c)?,
            graphs: self.graphs.encode(c)?,
            entries: self.entries.encode(c)?,
            function_purities: self.function_purities.encode(c)?,
            sources: self.sources.encode(c)?,
            variables: self.variables.encode(c)?,
            handlers: self.handlers.encode(c)?,
            event_schemas: self.event_schemas.encode(c)?,
            public_interfaces: self.public_interfaces.encode(c)?,
            imports: self.imports.encode(c)?,
            public_events: self.public_events.encode(c)?,
            startup: self.startup.encode(c)?,
            required_specs: self.required_specs.encode(c)?,
            required_library_calls: self
                .required_library_calls
                .iter()
                .map(|call| call.as_ref().encode(c))
                .collect::<Result<_, _>>()?,
            variable_bindings: self.variable_bindings.encode(c)?,
            bindings: self.bindings.encode(c)?,
        })
    }
    fn decode(data: Self::Data, c: &mut DecodeContext) -> Result<Self, String> {
        c.tick()?;
        let types = TypeTable::decode(data.types, c)?;
        validate_type_table(&types)?;
        c.types = types.clone();
        let calls = data
            .required_library_calls
            .into_iter()
            .map(|d| CompiledLibraryCall::decode(d, c).map(Arc::new))
            .collect::<Result<Vec<_>, _>>()?;
        c.calls = calls.clone();
        Ok(Self {
            owner: <SourceOwner>::decode(data.owner, c)?,
            definition_source: <Option<blueprint::DefinitionSourceKey>>::decode(
                data.definition_source,
                c,
            )?,
            types: types,
            library_type_sources: <BTreeMap<
                def::LibraryImportId,
                Arc<blueprint::LibraryTypeSource>,
            >>::decode(data.library_type_sources, c)?,
            locals: <BTreeMap<
                GraphId,
                BTreeMap<def::LocalVariableId, blueprint::CompiledLocalVariable>,
            >>::decode(data.locals, c)?,
            required_bindings:
                <BTreeMap<def::BindingId, blueprint::CompiledBindingRequirement>>::decode(
                    data.required_bindings,
                    c,
                )?,
            public_signatures: <BTreeMap<ExportId, blueprint::CompiledPublicSignature>>::decode(
                data.public_signatures,
                c,
            )?,
            import_signatures:
                <BTreeMap<def::ImportId, blueprint::CompiledPublicSignature>>::decode(
                    data.import_signatures,
                    c,
                )?,
            import_templates:
                <BTreeMap<def::ImportId, blueprint::CompiledInterfaceImportTemplate>>::decode(
                    data.import_templates,
                    c,
                )?,
            graphs: <BTreeMap<GraphId, Arc<Graph>>>::decode(data.graphs, c)?,
            entries: <BTreeMap<EntryKey, CompiledEntry>>::decode(data.entries, c)?,
            function_purities: <BTreeMap<ExportId, def::FunctionPurity>>::decode(
                data.function_purities,
                c,
            )?,
            sources: <SourceMap>::decode(data.sources, c)?,
            variables: <BTreeMap<VariableId, (ValueType, Value)>>::decode(data.variables, c)?,
            handlers: <Vec<CompiledHandler>>::decode(data.handlers, c)?,
            event_schemas: <BTreeMap<EventId, Vec<EntryPort>>>::decode(data.event_schemas, c)?,
            public_interfaces: <BTreeMap<ExportId, CompiledPublicInterface>>::decode(
                data.public_interfaces,
                c,
            )?,
            imports: <BTreeMap<def::ImportId, CompiledInterfaceImport>>::decode(data.imports, c)?,
            public_events: <std::collections::BTreeSet<EventId>>::decode(data.public_events, c)?,
            startup: <Vec<EntryKey>>::decode(data.startup, c)?,
            required_specs: <Vec<HostOperationSpec>>::decode(data.required_specs, c)?,
            required_library_calls: calls,
            variable_bindings: <BTreeMap<VariableId, def::BindingId>>::decode(
                data.variable_bindings,
                c,
            )?,
            bindings: <BTreeMap<def::BindingId, CompiledBinding>>::decode(data.bindings, c)?,
        })
    }
}
