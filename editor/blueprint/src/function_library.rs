//! Read-only catalog entries and shared author helpers for library call nodes.
pub use crate::library_error_authoring::{error_mode_eligible, set_error_mode};
pub use blueprint_definition::function_library::*;
use blueprint_definition::{
    AuthorValue, BlueprintDefinition, GraphId, LibraryCallProperty, LibraryImport,
    LibraryPackageSource, NodeData, NodeProperty, NodeTemplate,
};
use cell_id::{IdGeneratorExt, NamespacedIdGenerator, SystemIdGenerator};
use cell_project::{ProjectCommandError, ProjectErrorCode};
use cell_semantics::{SemanticActionRequest, SemanticValue};
use std::{collections::BTreeMap, sync::Arc};

#[cfg(test)]
pub(crate) use blueprint_compiler::function_library::resolve_call;
pub use blueprint_compiler::function_library::{
    LibraryCatalogEntry, referenced_library_type_imports, resolve_frozen_library_types,
    resolve_library_type_source,
};

/// Explicit author choice. Restoration cannot change an implementation digest;
/// compatible upgrade may change implementation publication, never node interfaces.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LibraryRebindMode {
    RestoreExact,
    CompatibleUpgrade,
}
impl LibraryRebindMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RestoreExact => "restore_exact",
            Self::CompatibleUpgrade => "compatible_upgrade",
        }
    }
}

fn fail(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}

/// Exact package provenance is optional only for an unresolved author placeholder.
pub fn request_package_source(
    request: &SemanticActionRequest,
) -> Result<Option<LibraryPackageSource>, ProjectCommandError> {
    match request.arguments.get(
        &"blueprint.package_source"
            .parse::<cell_semantics::SemanticName>()
            .unwrap(),
    ) {
        None | Some(SemanticValue::Null) => Ok(None),
        Some(SemanticValue::Text(value)) if value.len() <= 512 => serde_json::from_str(value)
            .map(Some)
            .map_err(|e| fail(format!("invalid exact package source: {e}"))),
        _ => Err(fail(
            "package source requires bounded LibraryPackageSource JSON",
        )),
    }
}
pub fn package_source_reference(
    source: LibraryPackageSource,
) -> cell_project::ProjectDomainAssetReference {
    cell_project::ProjectDomainAssetReference {
        asset: db::AssetId::from_raw(source.asset),
        pinned_revision: Some(db::AssetRevisionId::from_raw(source.revision)),
        expected_kind: Some(crate::function_package_document::function_package_kind()),
    }
}
fn source_document(
    source: LibraryPackageSource,
    descriptors: &cell_project::ProjectDomainDescriptors,
) -> Result<Option<crate::function_package_document::FunctionPackageDocument>, ProjectCommandError>
{
    if descriptors.project().map(|p| p.into_raw()) != Some(source.project) {
        return Err(fail(
            "function package source project differs from authorized project",
        ));
    }
    let Some(descriptor) = descriptors.get(
        db::AssetId::from_raw(source.asset),
        Some(db::AssetRevisionId::from_raw(source.revision)),
    ) else {
        return Ok(None);
    };
    if descriptor.asset.into_raw() != source.asset
        || descriptor.revision.into_raw() != source.revision
        || descriptor.kind != crate::function_package_document::function_package_kind()
    {
        return Err(fail(
            "function package exact descriptor identity/kind mismatch",
        ));
    }
    crate::function_package_document::decode_function_package_document(&descriptor.bytes).map(Some)
}
fn validate_package_callable(
    document: &crate::function_package_document::FunctionPackageDocument,
    library: &LibrarySpec,
    reference: &ExactCallableRef,
) -> Result<(), ProjectCommandError> {
    let ImplementationRef::Wasm {
        package_digest,
        module_digest,
        entry_key,
        abi_version,
        profile,
    } = &reference.implementation
    else {
        return Err(fail("Builtin callable cannot bind a package source"));
    };
    if &document.library != library
        || &document.package_digest != package_digest
        || !document.modules.iter().any(|module| {
            &module.sha256 == module_digest
                && &module.abi_version == abi_version
                && &module.profile == profile
                && module.entries.iter().any(|entry| {
                    entry.entry_key == *entry_key
                        && entry.function_id == reference.identity.function_id
                        && entry.contract_version == reference.identity.contract_version
                        && entry.contract_digest == reference.identity.contract_digest
                })
        })
    {
        return Err(fail(
            "client function contract or package/module/entry identity differs from authorized descriptor",
        ));
    }
    Ok(())
}
pub fn request_source_requirements(
    request: &SemanticActionRequest,
    descriptors: &cell_project::ProjectDomainDescriptors,
) -> Result<cell_project::ProjectDomainRelationCheck, ProjectCommandError> {
    if request.operation.as_str() == "blueprint.fragment_paste" {
        return match request.arguments.get(
            &"blueprint.payload"
                .parse::<cell_semantics::SemanticName>()
                .unwrap(),
        ) {
            Some(SemanticValue::Text(payload)) => {
                crate::fragment::package_source_requirements(payload, descriptors)
            }
            _ => Err(fail("fragment payload required")),
        };
    }
    let rebind = request.operation.as_str() == "blueprint.library_call_rebind";
    if request.operation.as_str() != "blueprint.library_call_create" && !rebind {
        return Ok(cell_project::ProjectDomainRelationCheck::Complete);
    }
    let Some(source) = request_package_source(request)? else {
        return if rebind {
            Err(fail(
                "rebinding requires an authorized exact package source",
            ))
        } else {
            Ok(cell_project::ProjectDomainRelationCheck::Complete)
        };
    };
    if source_document(source, descriptors)?.is_none() {
        return Ok(cell_project::ProjectDomainRelationCheck::Require(vec![
            package_source_reference(source),
        ]));
    }
    validate_request_source(request, descriptors)?;
    Ok(cell_project::ProjectDomainRelationCheck::Complete)
}
pub fn validate_request_source(
    request: &SemanticActionRequest,
    descriptors: &cell_project::ProjectDomainDescriptors,
) -> Result<(), ProjectCommandError> {
    if request.operation.as_str() == "blueprint.fragment_paste" {
        return if request_source_requirements(request, descriptors)?
            == cell_project::ProjectDomainRelationCheck::Complete
        {
            Ok(())
        } else {
            Err(fail("exact fragment package source is unavailable"))
        };
    }
    if request.operation.as_str() == "blueprint.library_call_rebind" {
        let source = request_package_source(request)?
            .ok_or_else(|| fail("rebinding requires an authorized exact package source"))?;
        source_document(source, descriptors)?
            .ok_or_else(|| fail("authorized exact function package descriptor is unavailable"))?;
        return Ok(());
    }
    if request.operation.as_str() != "blueprint.library_call_create" {
        return Ok(());
    }
    let Some(source) = request_package_source(request)? else {
        return Ok(());
    };
    let document = source_document(source, descriptors)?
        .ok_or_else(|| fail("authorized exact function package descriptor is unavailable"))?;
    let text = |name: &str, max| match request
        .arguments
        .get(&name.parse::<cell_semantics::SemanticName>().unwrap())
    {
        Some(SemanticValue::Text(s)) if s.len() <= max => Ok(s.as_str()),
        _ => Err(fail("bounded library JSON required")),
    };
    let library = serde_json::from_str(text("blueprint.library_spec", 1024 * 1024)?)
        .map_err(|e| fail(format!("invalid library contract: {e}")))?;
    let reference = serde_json::from_str(text("blueprint.callable_ref", 4096)?)
        .map_err(|e| fail(format!("invalid callable: {e}")))?;
    validate_package_callable(&document, &library, &reference)
}
pub fn definition_source_requirements(
    definition: &BlueprintDefinition,
    descriptors: &cell_project::ProjectDomainDescriptors,
) -> Result<cell_project::ProjectDomainRelationCheck, ProjectCommandError> {
    let mut required = Vec::new();
    for import in definition.library_imports.iter().chain(
        definition
            .imports
            .iter()
            .flat_map(|i| &i.signature.required_library_types),
    ) {
        if let Some(source) = import.package_source {
            if let Some(document) = source_document(source, descriptors)? {
                for reference in &import.callables {
                    validate_package_callable(&document, &import.library, reference)?;
                }
            } else {
                let reference = package_source_reference(source);
                if !required.contains(&reference) {
                    required.push(reference);
                }
            }
        }
    }
    Ok(if required.is_empty() {
        cell_project::ProjectDomainRelationCheck::Complete
    } else {
        cell_project::ProjectDomainRelationCheck::Require(required)
    })
}
pub fn remap_package_sources(
    definition: &mut BlueprintDefinition,
    identities: &cell_project::ProjectDocumentIdentityMap,
) {
    for import in &mut definition.library_imports {
        let Some(source) = import.package_source else {
            continue;
        };
        let asset = db::AssetId::from_raw(source.asset);
        let revision = db::AssetRevisionId::from_raw(source.revision);
        if let Some(mapped) = identities.assets.get(&asset) {
            import.package_source = identities
                .destination_project
                .zip(identities.revisions.get(&(asset, revision)))
                .map(|(project, revision)| LibraryPackageSource {
                    project: project.into_raw(),
                    asset: mapped.into_raw(),
                    revision: revision.into_raw(),
                });
        } else if identities
            .destination_project
            .is_some_and(|p| p.into_raw() != source.project)
        {
            import.package_source = None;
        }
    }
}

/// Rebind the selected node's retained import as one author transaction. All
/// nodes using that import keep their NodeId, PinId, overrides and connections.
/// The target contract comes only from a Project-authorized exact descriptor.
pub(crate) fn rebind_from_request(
    definition: &mut BlueprintDefinition,
    request: &SemanticActionRequest,
    descriptors: &cell_project::ProjectDomainDescriptors,
) -> Result<(), ProjectCommandError> {
    let text = |name: &str, max: usize| match request
        .arguments
        .get(&name.parse::<cell_semantics::SemanticName>().unwrap())
    {
        Some(SemanticValue::Text(value)) if value.len() <= max => Ok(value.as_str()),
        _ => Err(fail(format!("bounded {name} text is required"))),
    };
    let expected: ExactCallableRef =
        serde_json::from_str(text("blueprint.previous_callable_ref", 4096)?)
            .map_err(|e| fail(e.to_string()))?;
    let expected_source: Option<LibraryPackageSource> =
        serde_json::from_str(text("blueprint.previous_package_source", 512)?)
            .map_err(|e| fail(e.to_string()))?;
    let mode = match text("blueprint.rebind_mode", 32)? {
        "restore_exact" => LibraryRebindMode::RestoreExact,
        "compatible_upgrade" => LibraryRebindMode::CompatibleUpgrade,
        _ => return Err(fail("unknown library rebind mode")),
    };
    let (_, target, node) = crate::parse_node_target(&request.target)
        .ok_or_else(|| fail("rebind requires a complete library node reference"))?;
    let crate::GraphTarget::Definition {
        definition: owner,
        graph,
    } = target;
    if owner != definition.id {
        return Err(fail("rebind targets a foreign definition"));
    }
    let node = definition
        .graph(graph)
        .and_then(|g| g.nodes.iter().find(|n| n.id == node))
        .ok_or_else(|| fail("library rebind node is absent"))?;
    let NodeProperty::LibraryCall(property) = &node.property else {
        return Err(fail("rebind target is not a library call"));
    };
    let (old, _, reference) = definition
        .library_callable(property)
        .map_err(|e| fail(e.to_string()))?;
    if reference != &expected || old.package_source != expected_source {
        return Err(fail("library rebind old exact baseline changed"));
    }
    if !matches!(reference.implementation, ImplementationRef::Wasm { .. }) {
        return Err(fail(
            "external package rebinding requires a retained WASM call",
        ));
    }
    let source = request_package_source(request)?
        .ok_or_else(|| fail("rebinding requires an exact target source"))?;
    let document = source_document(source, descriptors)?
        .ok_or_else(|| fail("authorized target package is unavailable"))?;
    if document.library.id != old.library.id || document.library.namespace != old.library.namespace
    {
        return Err(fail(
            "library rebinding cannot change its logical ID or namespace",
        ));
    }
    if !blueprint_definition::library_type_tables_equivalent(
        &old.library.types,
        &document.library.types,
    ) {
        return Err(fail(
            "upgrade changes the complete library type contract; an explicit type migration plan is required",
        ));
    }
    let catalog = document.catalog_entries(source)?;
    let mut replacement = LibraryImport {
        reference_owner: None,
        id: old.id,
        library: document.library,
        callables: Vec::with_capacity(old.callables.len()),
        package_source: Some(source),
    };
    for previous in &old.callables {
        let old_spec = old
            .callable(&previous.identity.function_id)
            .map_err(|e| fail(e.to_string()))?
            .0;
        let entry=catalog.iter().find(|entry|entry.reference.identity.function_id==previous.identity.function_id).ok_or_else(||fail("upgrade removes a used function; an explicit interface migration plan is required"))?;
        let actual = entry
            .library
            .functions
            .iter()
            .find(|spec| spec.id == previous.identity.function_id)
            .ok_or_else(|| fail("target callable contract is absent"))?;
        // No pin/override/connection migration is hidden in this narrow command.
        // Presentation or declaration order changes also require their own map.
        if actual != old_spec {
            return Err(fail(
                "upgrade changes a used contract; an explicit interface migration plan is required",
            ));
        }
        if mode == LibraryRebindMode::RestoreExact && &entry.reference != previous {
            return Err(fail(
                "restoration requires the original exact package/module/contract digest",
            ));
        }
        replacement.callables.push(entry.reference.clone());
    }
    let old_id = old.id;
    let mut merge = None;
    for import in &definition.library_imports {
        if import.id != old_id
            && import.source_key().map_err(|e| fail(e.to_string()))?
                == replacement.source_key().map_err(|e| fail(e.to_string()))?
        {
            if import.library != replacement.library {
                return Err(fail("target import retained contract conflicts"));
            }
            for reference in &import.callables {
                if let Some(existing) = replacement.callables.iter().find(|existing| {
                    existing.identity.function_id == reference.identity.function_id
                }) {
                    if existing != reference {
                        return Err(fail("target import exact callable conflicts"));
                    }
                } else {
                    replacement.callables.push(reference.clone());
                }
            }
            merge = Some(import.id);
            break;
        }
    }
    let mut candidate = definition.clone();
    if let Some(target_id) = merge {
        replacement.id = target_id;
        candidate
            .library_imports
            .retain(|import| import.id != old_id);
        *candidate
            .library_imports
            .iter_mut()
            .find(|import| import.id == target_id)
            .unwrap() = replacement;
        for graph in &mut candidate.graphs {
            for node in &mut graph.data.nodes {
                if let NodeProperty::LibraryCall(property) = &mut node.property {
                    if property.import == Some(old_id) {
                        property.import = Some(target_id);
                        fn remap(
                            value: &mut AuthorValue,
                            old: crate::LibraryImportId,
                            target: crate::LibraryImportId,
                        ) {
                            match value {
                                AuthorValue::Array { ty, items } => {
                                    if let crate::PinType::LibraryType { import, .. } = ty {
                                        if *import == old {
                                            *import = target;
                                        }
                                    }
                                    for value in items {
                                        remap(value, old, target);
                                    }
                                }
                                AuthorValue::Struct { ty, fields } => {
                                    if let crate::PinType::LibraryType { import, .. } = ty {
                                        if *import == old {
                                            *import = target;
                                        }
                                    }
                                    for value in fields.values_mut() {
                                        remap(value, old, target);
                                    }
                                }
                                AuthorValue::Enum { ty, .. } => {
                                    if let crate::PinType::LibraryType { import, .. } = ty {
                                        if *import == old {
                                            *import = target;
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                        for value in property
                            .input_overrides
                            .values_mut()
                            .chain(property.parameter_overrides.values_mut())
                        {
                            remap(value, old_id, target_id);
                        }
                    }
                }
            }
        }
    } else {
        *candidate
            .library_imports
            .iter_mut()
            .find(|import| import.id == old_id)
            .unwrap() = replacement;
    }
    candidate
        .validate(Default::default())
        .map_err(|e| fail(e.to_string()))?;
    *definition = candidate;
    Ok(())
}

/// Parsed request material exists only after the owning preparation reservation.
pub(crate) fn creation_request(
    request: &SemanticActionRequest,
) -> Result<(LibraryCatalogEntry, [f32; 2]), ProjectCommandError> {
    let text = |name: &str, max: usize| -> Result<&str, ProjectCommandError> {
        match request
            .arguments
            .get(&name.parse::<cell_semantics::SemanticName>().unwrap())
        {
            Some(SemanticValue::Text(value)) if value.len() <= max => Ok(value),
            _ => Err(fail(format!("bounded {name} text required"))),
        }
    };
    let entry = LibraryCatalogEntry {
        package_source: request_package_source(request)?,
        library: Arc::new(
            serde_json::from_str(text("blueprint.library_spec", 1024 * 1024)?)
                .map_err(|e| fail(format!("invalid library contract: {e}")))?,
        ),
        reference: serde_json::from_str(text("blueprint.callable_ref", 4096)?)
            .map_err(|e| fail(format!("invalid callable reference: {e}")))?,
    };
    let coordinate = |key: &str| match request
        .arguments
        .get(&key.parse::<cell_semantics::SemanticName>().unwrap())
    {
        Some(SemanticValue::Number(v)) if v.is_finite() && v.abs() <= 10_000_000. => Ok(*v as f32),
        _ => Err(fail("library node requires finite layout coordinates")),
    };
    Ok((
        entry,
        [
            coordinate("blueprint.position_x")?,
            coordinate("blueprint.position_y")?,
        ],
    ))
}

/// A borrowed semantic plan, before any candidate Definition or node allocation.
/// A retained exact callable makes metadata unchanged; otherwise Core must use
/// its existing atomic body/dependency resource transaction.
pub(crate) struct CreationPlan<'a> {
    entry: &'a LibraryCatalogEntry,
    retained: Option<(usize, &'a LibraryImport)>,
    append_callable: bool,
}
impl<'a> CreationPlan<'a> {
    pub(crate) fn new(
        imports: &'a [LibraryImport],
        entry: &'a LibraryCatalogEntry,
    ) -> Result<Self, ProjectCommandError> {
        Self::new_iter(imports.iter(), entry)
    }
    pub(crate) fn new_iter(
        imports: impl Iterator<Item = &'a LibraryImport>,
        entry: &'a LibraryCatalogEntry,
    ) -> Result<Self, ProjectCommandError> {
        let key = blueprint_definition::LibraryImportSourceKey::for_callable(
            &entry.library,
            entry.package_source,
            &entry.reference.implementation,
        );
        let retained = imports
            .enumerate()
            .find_map(|(i, import)| match import.source_key() {
                Ok(source) if source == key => Some(Ok((i, import))),
                Err(e) => Some(Err(fail(e.to_string()))),
                _ => None,
            })
            .transpose()?;
        let mut append_callable = true;
        if let Some((_, import)) = retained {
            if import.library != *entry.library || import.package_source != entry.package_source {
                return Err(fail(
                    "library release differs from retained snapshot; explicitly rebind first",
                ));
            }
            if let Some(reference) = import
                .callables
                .iter()
                .find(|r| r.identity.function_id == entry.reference.identity.function_id)
            {
                if reference != &entry.reference {
                    return Err(fail(
                        "function implementation changed; explicitly rebind first",
                    ));
                }
                append_callable = false;
            }
        }
        Ok(Self {
            entry,
            retained,
            append_callable,
        })
    }
    pub(crate) fn metadata_changes(&self) -> bool {
        self.retained.is_none() || self.append_callable
    }
    pub(crate) fn materialize(
        &self,
        id: crate::NodeId,
        fresh_import: crate::LibraryImportId,
        position: [f32; 2],
    ) -> Result<(NodeData, crate::NodePresentation), ProjectCommandError> {
        if position
            .iter()
            .any(|v| !v.is_finite() || v.abs() > 10_000_000.)
        {
            return Err(fail("invalid library node position"));
        }
        // An exact retained callable inherits the owning import's validated
        // contract. New metadata performs the same complete SDK validation
        // under the resource producer's already reserved full preparation.
        if self.metadata_changes() {
            self.entry.validate().map_err(fail)?;
        }
        let fresh;
        let import = if let Some((_, import)) = self.retained {
            import
        } else {
            fresh = LibraryImport {
                reference_owner: None,
                id: fresh_import,
                library: self.entry.library.as_ref().clone(),
                callables: vec![self.entry.reference.clone()],
                package_source: self.entry.package_source,
            };
            &fresh
        };
        let spec = self
            .entry
            .library
            .functions
            .iter()
            .find(|s| s.id == self.entry.reference.identity.function_id)
            .ok_or_else(|| fail("function absent"))?;
        let property = LibraryCallProperty {
            context_target: None,
            import: Some(import.id),
            function_id: spec.id.clone(),
            error_mode: crate::LibraryErrorMode::Propagate,
            input_overrides: BTreeMap::new(),
            parameter_overrides: BTreeMap::new(),
        };
        let pins = blueprint_definition::library_call_recipe(
            import,
            spec,
            &self.entry.reference,
            &property,
        )
        .and_then(|r| r.emit())
        .map_err(|e| fail(e.to_string()))?;
        let mut node = NodeData::new(id, NodeTemplate::LibraryCall);
        node.title = spec.name.clone();
        node.property = NodeProperty::LibraryCall(property);
        node.dynamic_pins = pins;
        let ids = NamespacedIdGenerator::new(*id.as_raw());
        node.pins = node
            .dynamic_pins
            .iter()
            .map(|p| ids.derive(format!("pin/{}", p.id)))
            .collect();
        let presentation = crate::NodePresentation::for_node(&node, position);
        Ok((node, presentation))
    }
    pub(crate) fn metadata(
        &self,
        fresh_import: crate::LibraryImportId,
    ) -> Option<(Option<usize>, LibraryImport)> {
        if !self.metadata_changes() {
            return None;
        }
        let (index, mut import) = if let Some((index, import)) = self.retained {
            (Some(index), import.clone())
        } else {
            (
                None,
                LibraryImport {
                    reference_owner: None,
                    id: fresh_import,
                    library: self.entry.library.as_ref().clone(),
                    callables: Vec::new(),
                    package_source: self.entry.package_source,
                },
            )
        };
        import.callables.push(self.entry.reference.clone());
        Some((index, import))
    }
}

pub(crate) fn create_from_request(
    definition: &mut BlueprintDefinition,
    graph: GraphId,
    request: &SemanticActionRequest,
) -> Result<(), ProjectCommandError> {
    let (entry, position) = creation_request(request)?;
    create_call(definition, graph, entry, position).map(|_| ())
}

pub(crate) fn create_confirmed(
    definition: &mut BlueprintDefinition,
    graph: GraphId,
    request: &SemanticActionRequest,
    birth: &crate::program_adapter::incremental::node_insert::NodeCreateBirth,
) -> Result<(), ProjectCommandError> {
    let (entry, position) = creation_request(request)?;
    let id = crate::project_adapter::confirmed_create_id(request, birth)?;
    let import = NamespacedIdGenerator::new(*id.as_raw()).derive("library-import");
    install_call(definition, graph, &entry, position, id, import).map(|_| ())
}

/// Same author construction plan on the disposable outer behavior candidate.
/// The caller has already checked exact sources and owns final whole-definition
/// validation and rollback, so no second complete Definition clone is needed.
pub(crate) fn create_confirmed_in_candidate(
    definition: &mut BlueprintDefinition,
    graph: GraphId,
    request: &SemanticActionRequest,
    birth: &crate::program_adapter::incremental::node_insert::NodeCreateBirth,
) -> Result<(), ProjectCommandError> {
    let (entry, position) = creation_request(request)?;
    let id = crate::project_adapter::confirmed_create_id(request, birth)?;
    let import = NamespacedIdGenerator::new(*id.as_raw()).derive("library-import");
    if definition
        .graph(graph)
        .is_none_or(|data| data.nodes.iter().any(|n| n.id == id))
    {
        return Err(fail(
            "library node graph is absent or identity already exists",
        ));
    }
    let plan = CreationPlan::new(&definition.library_imports, &entry)?;
    let (node, presentation) = plan.materialize(id, import, position)?;
    let metadata = plan.metadata(import);
    install_materialized(definition, graph, node, presentation, metadata)?;
    definition
        .validate(Default::default())
        .map_err(|e| fail(e.to_string()))
}

fn install_materialized(
    definition: &mut BlueprintDefinition,
    graph: GraphId,
    node: NodeData,
    presentation: crate::NodePresentation,
    metadata: Option<(Option<usize>, LibraryImport)>,
) -> Result<(), ProjectCommandError> {
    if let Some((index, import)) = metadata {
        if let Some(index) = index {
            definition.library_imports[index] = import;
        } else {
            definition.library_imports.push(import);
        }
    }
    let data = &mut definition
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .ok_or_else(|| fail("library node graph is absent"))?
        .data;
    data.presentation.nodes.insert(node.id, presentation);
    data.nodes.push(node);
    Ok(())
}

fn install_call(
    definition: &mut BlueprintDefinition,
    graph: GraphId,
    entry: &LibraryCatalogEntry,
    position: [f32; 2],
    id: crate::NodeId,
    import_id: crate::LibraryImportId,
) -> Result<crate::NodeId, ProjectCommandError> {
    if definition.graph(graph).is_none() {
        return Err(fail("library node graph is absent"));
    }
    let plan = CreationPlan::new(&definition.library_imports, entry)?;
    let (node, presentation) = plan.materialize(id, import_id, position)?;
    let metadata = plan.metadata(import_id);
    let mut candidate = definition.clone();
    install_materialized(&mut candidate, graph, node, presentation, metadata)?;
    candidate
        .validate(Default::default())
        .map_err(|e| fail(e.to_string()))?;
    *definition = candidate;
    Ok(id)
}

/// Pure utility authoring shares the same plan as the formal Command producer.
pub fn create_call(
    definition: &mut BlueprintDefinition,
    graph: GraphId,
    entry: LibraryCatalogEntry,
    position: [f32; 2],
) -> Result<crate::NodeId, ProjectCommandError> {
    install_call(
        definition,
        graph,
        &entry,
        position,
        SystemIdGenerator.generate(),
        SystemIdGenerator.generate(),
    )
}

pub fn scalar_semantic(value: &ScalarValue) -> SemanticValue {
    match value {
        ScalarValue::Boolean(value) => SemanticValue::Bool(*value),
        ScalarValue::Integer(value) => SemanticValue::Integer(*value),
        ScalarValue::Number(value) => SemanticValue::Number(*value),
        ScalarValue::String(value) => SemanticValue::Text(value.clone()),
    }
}
pub fn library_author_semantic(value: &AuthorValue) -> SemanticValue {
    match value {
        AuthorValue::Boolean(v) => SemanticValue::Bool(*v),
        AuthorValue::Integer(v) => SemanticValue::Integer(*v),
        AuthorValue::Number(v) => SemanticValue::Number(*v),
        AuthorValue::String(v) => SemanticValue::Text(v.clone()),
        _ => crate::behavior::author_value_semantic(value),
    }
}
fn semantic_scalar(value: &SemanticValue) -> Result<ScalarValue, ProjectCommandError> {
    Ok(match value {
        SemanticValue::Bool(value) => ScalarValue::Boolean(*value),
        SemanticValue::Integer(value) => ScalarValue::Integer(*value),
        SemanticValue::Number(value) => ScalarValue::Number(*value),
        SemanticValue::Text(value) if value.len() <= 64 * 1024 => {
            ScalarValue::String(value.clone())
        }
        _ => return Err(fail("library field requires a bounded exact scalar")),
    })
}

/// Resolve one author BindingId against the actual owning Definition. No runtime
/// handle or view value can supply a target, and failure leaves the property intact.
pub fn apply_context(
    definition: &BlueprintDefinition,
    property: &mut NodeProperty,
    value: &SemanticValue,
) -> Result<(), ProjectCommandError> {
    apply_context_with_bindings(definition, property, value, |id| {
        definition
            .bindings
            .iter()
            .find(|b| b.id == id)
            .map(|b| b.kind)
    })
}
pub(crate) fn apply_context_with_bindings(
    definition: &BlueprintDefinition,
    property: &mut NodeProperty,
    value: &SemanticValue,
    binding_kind: impl Fn(crate::BindingId) -> Option<crate::BindingKind>,
) -> Result<(), ProjectCommandError> {
    let target = parse_context_target(value)?;
    let NodeProperty::LibraryCall(call) = property else {
        return Err(fail("library context requires a library call"));
    };
    validate_context_edit_target_with_bindings(definition, call, &binding_kind)?;
    let previous = call.context_target;
    call.context_target = target;
    if let Err(error) = definition.validate_library_context_with_bindings(call, binding_kind) {
        call.context_target = previous;
        return Err(fail(error.to_string()));
    }
    Ok(())
}

pub(crate) fn is_override_request(request: &SemanticActionRequest) -> bool {
    request.operation.as_str() == "blueprint.property_set"
        && request.target.kind.as_str() == "blueprint.node"
        && matches!(request.arguments.get(&"blueprint.property_name".parse::<cell_semantics::SemanticName>().unwrap()),
            Some(SemanticValue::Text(name)) if matches!(name.as_str(),
                "blueprint.library_input" | "blueprint.library_parameter"))
}

pub fn is_context_request(request: &SemanticActionRequest) -> bool {
    request.operation.as_str() == "blueprint.property_set"
        && request.target.kind.as_str() == "blueprint.node"
        && matches!(request.arguments.get(&"blueprint.property_name".parse::<cell_semantics::SemanticName>().unwrap()),
            Some(SemanticValue::Text(name)) if name == "blueprint.library_context")
}
pub(crate) fn validate_context_edit_target(
    definition: &BlueprintDefinition,
    call: &LibraryCallProperty,
) -> Result<(), ProjectCommandError> {
    validate_context_edit_target_with_bindings(definition, call, |id| {
        definition
            .bindings
            .iter()
            .find(|b| b.id == id)
            .map(|b| b.kind)
    })
}
pub(crate) fn validate_context_edit_target_with_bindings(
    definition: &BlueprintDefinition,
    call: &LibraryCallProperty,
    binding_kind: impl Fn(crate::BindingId) -> Option<crate::BindingKind>,
) -> Result<(), ProjectCommandError> {
    let (_, spec, _) = definition
        .library_callable(call)
        .map_err(|error| fail(error.to_string()))?;
    if spec.host_context.is_none() {
        return Err(fail("this function declares no bound object context"));
    }
    definition
        .validate_library_context_with_bindings(call, binding_kind)
        .map_err(|error| fail(error.to_string()))
}
/// Decode an existing exact author declaration identity. The owning Definition and
/// domain adapter validate the binding/import and complete retained contract.
pub fn parse_context_target(
    value: &SemanticValue,
) -> Result<Option<blueprint_definition::LibraryContextTarget>, ProjectCommandError> {
    use blueprint_definition::LibraryContextTarget;
    Ok(match value {
        SemanticValue::Null => None,
        SemanticValue::Object(fields) if fields.len() == 1 => {
            if let Some(SemanticValue::Text(id)) = fields.get(
                &"library.binding"
                    .parse::<cell_semantics::SemanticName>()
                    .unwrap(),
            ) {
                if id.len() > 128 {
                    return Err(fail("library context BindingId exceeds budget"));
                }
                Some(LibraryContextTarget::Binding {
                    binding: id
                        .parse()
                        .map_err(|_| fail("library context requires BindingId"))?,
                })
            } else if let Some(SemanticValue::Text(id)) = fields.get(
                &"library.import"
                    .parse::<cell_semantics::SemanticName>()
                    .unwrap(),
            ) {
                if id.len() > 128 {
                    return Err(fail("library context ImportId exceeds budget"));
                }
                Some(LibraryContextTarget::PublicInterface {
                    import: id
                        .parse()
                        .map_err(|_| fail("library context requires ImportId"))?,
                })
            } else {
                return Err(fail(
                    "library context requires a typed BindingId or ImportId",
                ));
            }
        }
        _ => {
            return Err(fail(
                "library context is Null or exactly {library.binding: BindingId} or {library.import: ImportId}",
            ));
        }
    })
}

pub fn public_context_value(import: crate::ImportId) -> SemanticValue {
    SemanticValue::Object(BTreeMap::from([(
        "library.import".parse().unwrap(),
        SemanticValue::Text(import.to_string()),
    )]))
}

pub fn context_value(binding: crate::BindingId) -> SemanticValue {
    SemanticValue::Object(BTreeMap::from([(
        "library.binding".parse().unwrap(),
        SemanticValue::Text(binding.to_string()),
    )]))
}

/// Updates only one node property. The import snapshot is borrowed and is never
/// cloned, hashed or rewritten by a small parameter edit.
pub fn apply_override(
    definition: &BlueprintDefinition,
    property: &mut NodeProperty,
    name: &str,
    value: &SemanticValue,
) -> Result<(), ProjectCommandError> {
    apply_override_inner(
        &definition.library_imports,
        Some(definition),
        property,
        name,
        value,
    )
}

/// Shared reducer for confirmed view projection and author deltas. Its borrowed
/// catalog comes from a frozen author snapshot, never from the view itself.
pub(crate) fn apply_override_from_imports(
    imports: &[LibraryImport],
    property: &mut NodeProperty,
    name: &str,
    value: &SemanticValue,
) -> Result<(), ProjectCommandError> {
    apply_override_inner(imports, None, property, name, value)
}
fn apply_override_inner(
    imports: &[LibraryImport],
    owner: Option<&BlueprintDefinition>,
    property: &mut NodeProperty,
    name: &str,
    value: &SemanticValue,
) -> Result<(), ProjectCommandError> {
    let NodeProperty::LibraryCall(call) = property else {
        return Err(fail("library property requires a library node"));
    };
    let import = call
        .import
        .and_then(|id| imports.iter().find(|import| import.id == id))
        .ok_or_else(|| fail("library import is missing"))?;
    let (spec, _) = import
        .callable(&call.function_id)
        .map_err(|error| fail(error.to_string()))?;
    let SemanticValue::Object(values) = value else {
        return Err(fail(
            "library field edit requires a typed field/value object",
        ));
    };
    if values.len() != 2 {
        return Err(fail("library field edit requires exactly field and value"));
    }
    let Some(SemanticValue::Text(field)) = values.get(
        &"library.field"
            .parse::<cell_semantics::SemanticName>()
            .unwrap(),
    ) else {
        return Err(fail("stable library field ID required"));
    };
    let value = values
        .get(
            &"library.value"
                .parse::<cell_semantics::SemanticName>()
                .unwrap(),
        )
        .ok_or_else(|| fail("library field value required"))?;
    match name {
        "blueprint.library_input" => {
            let id = field.parse().map_err(|_| fail("input requires PortId"))?;
            let port = spec
                .inputs
                .iter()
                .find(|port| {
                    derive_port_id(
                        import.library.namespace,
                        &spec.id,
                        CallablePortRole::Input,
                        &port.key,
                    )
                    .ok()
                        == Some(id)
                })
                .ok_or_else(|| fail("foreign or retired library input"))?;
            if matches!(value, SemanticValue::Null) {
                call.input_overrides.remove(&id);
            } else {
                let value = normalized_override(
                    owner,
                    import.id,
                    port.value_type,
                    &port.constraints,
                    value,
                )?;
                call.input_overrides.insert(id, value);
            }
        }
        "blueprint.library_parameter" => {
            let id = field
                .parse()
                .map_err(|_| fail("parameter requires FieldId"))?;
            let parameter = spec
                .parameters
                .iter()
                .find(|parameter| {
                    derive_parameter_id(import.library.namespace, &spec.id, &parameter.key).ok()
                        == Some(id)
                })
                .ok_or_else(|| fail("foreign or retired library parameter"))?;
            if matches!(value, SemanticValue::Null) {
                call.parameter_overrides.remove(&id);
            } else {
                let value = normalized_override(
                    owner,
                    import.id,
                    parameter.value_type,
                    &parameter.constraints,
                    value,
                )?;
                call.parameter_overrides.insert(id, value);
            }
        }
        _ => return Err(fail("unsupported library field operation")),
    }
    Ok(())
}

fn normalized_override(
    owner: Option<&BlueprintDefinition>,
    import: crate::LibraryImportId,
    ty: ScalarType,
    constraints: &ScalarConstraints,
    value: &SemanticValue,
) -> Result<AuthorValue, ProjectCommandError> {
    if let Some(owner) = owner {
        let mut value = if matches!(value, SemanticValue::Object(_)) {
            crate::behavior::parse_author_value(value)?
        } else {
            semantic_scalar(value)?.into()
        };
        owner
            .normalize_library_call_value(import, ty, constraints, &mut value)
            .map_err(|e| fail(e.to_string()))?;
        Ok(value)
    } else {
        // A small confirmed scalar replay has no owner context. Compound edits
        // deliberately fall back to the actual author snapshot projection.
        constraints
            .validate_value(ty, &semantic_scalar(value)?)
            .map(Into::into)
            .map_err(|e| fail(e.to_string()))
    }
}

pub fn override_value(field: impl ToString, value: SemanticValue) -> SemanticValue {
    SemanticValue::Object(BTreeMap::from([
        (
            "library.field".parse().unwrap(),
            SemanticValue::Text(field.to_string()),
        ),
        ("library.value".parse().unwrap(), value),
    ]))
}

/// Validate the exact reversible node payload without cloning its library or
/// traversing unrelated graphs. Delta application must not switch implementations.
pub(crate) fn validate_override_delta(
    definition: &BlueprintDefinition,
    before: &NodeProperty,
    after: &NodeProperty,
    binding_kind: impl Fn(crate::BindingId) -> Option<crate::BindingKind>,
) -> Result<(), ProjectCommandError> {
    let (NodeProperty::LibraryCall(old), NodeProperty::LibraryCall(new)) = (before, after) else {
        return Err(fail("library delta requires library call properties"));
    };
    if old.import != new.import
        || old.function_id != new.function_id
        || old.error_mode != new.error_mode
    {
        return Err(fail("library field edit cannot rebind a function"));
    }
    if old.context_target != new.context_target {
        if old.input_overrides != new.input_overrides
            || old.parameter_overrides != new.parameter_overrides
        {
            return Err(fail("a context delta cannot change library data overrides"));
        }
        definition
            .validate_library_context_with_bindings(new, binding_kind)
            .map_err(|error| fail(error.to_string()))?;
        return Ok(());
    }
    let mut checked = NodeProperty::LibraryCall(LibraryCallProperty {
        context_target: new.context_target,
        import: new.import,
        function_id: new.function_id.clone(),
        error_mode: new.error_mode,
        input_overrides: BTreeMap::new(),
        parameter_overrides: BTreeMap::new(),
    });
    definition
        .library_callable(new)
        .map_err(|error| fail(error.to_string()))?;
    for (field, value) in &new.input_overrides {
        apply_override(
            definition,
            &mut checked,
            "blueprint.library_input",
            &override_value(field, library_author_semantic(value)),
        )?;
    }
    for (field, value) in &new.parameter_overrides {
        apply_override(
            definition,
            &mut checked,
            "blueprint.library_parameter",
            &override_value(field, library_author_semantic(value)),
        )?;
    }
    if checked != *after {
        return Err(fail(
            "library override delta is not normalized to its actual owner contract",
        ));
    }
    Ok(())
}
