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
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

/// Author references only: discover type-only constructors/slots independently
/// of required external calls. The returned contracts remain borrowed snapshots.
pub fn referenced_library_type_imports(
    definition: &BlueprintDefinition,
) -> Result<Vec<&LibraryImport>, String> {
    definition
        .validate(Default::default())
        .map_err(|e| e.to_string())?;
    let references = library_type_references(definition)?;
    let mut result = Vec::new();
    for ty in references {
        let (import, _) = definition
            .library_type_import(ty)
            .map_err(|e| e.to_string())?;
        if !result.iter().any(|prior: &&LibraryImport| *prior == import) {
            result.push(import);
        }
    }
    Ok(result)
}

pub(crate) fn library_type_references(
    definition: &BlueprintDefinition,
) -> Result<Vec<crate::PinType>, String> {
    use crate::{AuthorValue, NodeProperty, PinType};
    let mut result = Vec::new();
    let mut include = |ty| {
        if matches!(
            ty,
            PinType::LibraryType { .. } | PinType::ImportedLibraryType { .. }
        ) && !result.contains(&ty)
        {
            result.push(ty);
        }
    };
    for variable in &definition.variables {
        include(variable.data_type);
    }
    for graph in &definition.graphs {
        for local in &graph.locals {
            include(local.data_type);
        }
        for node in &graph.data.nodes {
            for pin in &node.dynamic_pins {
                include(pin.data_type);
            }
            if let NodeProperty::Collection(property) = &node.property
                && let Some(ty) = property.ty
            {
                include(ty);
            }
            if let NodeProperty::LibraryCall(property) = &node.property {
                let (import, spec, _) = definition
                    .library_callable(property)
                    .map_err(|e| e.to_string())?;
                for ty in spec
                    .inputs
                    .iter()
                    .chain(&spec.outputs)
                    .map(|f| f.value_type)
                    .chain(spec.parameters.iter().map(|f| f.value_type))
                {
                    if let ScalarType::Named(type_id) = ty {
                        include(PinType::LibraryType {
                            import: import.id,
                            type_id,
                        });
                    }
                }
            }
        }
    }
    for port in definition
        .interfaces
        .iter()
        .flat_map(|i| i.inputs.iter().chain(&i.outputs))
        .chain(definition.events.iter().flat_map(|e| &e.parameters))
    {
        include(port.data_type);
    }
    let mut values: Vec<&AuthorValue> = definition
        .variables
        .iter()
        .map(|v| &v.default)
        .chain(
            definition
                .graphs
                .iter()
                .flat_map(|g| g.locals.iter().map(|v| &v.default)),
        )
        .collect();
    values.extend(
        definition
            .graphs
            .iter()
            .flat_map(|g| &g.data.nodes)
            .filter_map(|n| {
                if let NodeProperty::LibraryCall(p) = &n.property {
                    Some(p)
                } else {
                    None
                }
            })
            .flat_map(|p| {
                p.input_overrides
                    .values()
                    .chain(p.parameter_overrides.values())
            }),
    );
    let mut visited = 0usize;
    while let Some(value) = values.pop() {
        visited += 1;
        if visited > 16384 {
            return Err("library type reference discovery budget exceeded".into());
        }
        if let Some(ty) = value.data_type() {
            include(ty);
        }
        match value {
            AuthorValue::Array { items, .. } => values.extend(items),
            AuthorValue::Struct { fields, .. } => values.extend(fields.values()),
            _ => {}
        }
    }
    Ok(result)
}

/// Full static contract/provenance verification, also used when a graph only
/// constructs library values. It never executes a guest or grants execution.
pub fn resolve_library_type_source(
    import: &LibraryImport,
    catalog: &[LibraryCatalogEntry],
) -> Result<(Arc<blueprint::LibraryTypeSource>, Arc<LibrarySpec>), String> {
    if catalog.len() > 4096 {
        return Err("trusted library catalog exceeds 4096 entries".into());
    }
    import
        .validate(Default::default())
        .map_err(|e| e.to_string())?;
    let mut actual_library = None;
    for reference in &import.callables {
        let mut matches = catalog.iter().filter(|entry| {
            entry.reference == *reference && entry.package_source == import.package_source
        });
        let entry = matches
            .next()
            .ok_or("exact library type source is unavailable in trusted catalog")?;
        if matches.next().is_some() {
            return Err("ambiguous duplicate library type source in trusted catalog".into());
        }
        entry.validate()?;
        let digest = cell_blueprint_function::contract_digest(
            &entry.library,
            &reference.identity.function_id,
        )
        .map_err(|e| e.to_string())?;
        let retained_function = import
            .library
            .functions
            .iter()
            .find(|f| f.id == reference.identity.function_id)
            .ok_or("retained callable absent")?;
        let actual_function = entry
            .library
            .functions
            .iter()
            .find(|f| f.id == reference.identity.function_id)
            .ok_or("actual callable absent")?;
        if !same_contract(retained_function, actual_function)
            || digest != reference.identity.contract_digest
            || entry.library.identity() != import.library.identity()
            || cell_blueprint_function::library_type_contract_digest(&entry.library)
                .map_err(|e| e.to_string())?
                != cell_blueprint_function::library_type_contract_digest(&import.library)
                    .map_err(|e| e.to_string())?
        {
            return Err(
                "retained library type contract differs from actual trusted catalog".into(),
            );
        }
        if let Some(prior) = &actual_library {
            if prior != &entry.library {
                return Err(
                    "one library type source resolves to conflicting actual contracts".into(),
                );
            }
        } else {
            actual_library = Some(entry.library.clone());
        }
    }
    let library =
        actual_library.ok_or("library type source needs immutable publication evidence")?;
    let reference = &import.callables[0];
    let publication = match &reference.implementation {
        ImplementationRef::Builtin {
            implementation_release,
            targets,
        } => blueprint::LibraryTypePublication::Builtin {
            release: implementation_release.clone(),
            targets: targets.clone(),
        },
        ImplementationRef::Wasm { package_digest, .. } => blueprint::LibraryTypePublication::Wasm {
            package_digest: package_digest.clone(),
        },
    };
    let source = blueprint::LibraryTypeSource::new(
        library.identity(),
        "1".into(),
        cell_blueprint_function::library_type_contract_digest(&library)
            .map_err(|e| e.to_string())?,
        publication,
        import.package_source,
    )?;
    Ok((source, library))
}

/// Canonical direct-import sources. Imported public sources are supplied by the
/// independently resolved public signature, never rediscovered by bare TypeId.
pub fn resolve_frozen_library_types(
    definition: &BlueprintDefinition,
    catalog: &[LibraryCatalogEntry],
) -> Result<BTreeMap<crate::LibraryImportId, Arc<blueprint::LibraryTypeSource>>, String> {
    definition
        .validate(Default::default())
        .map_err(|e| e.to_string())?;
    let mut sources = BTreeMap::new();
    for ty in library_type_references(definition)? {
        let crate::PinType::LibraryType { import, .. } = ty else {
            continue;
        };
        if sources.contains_key(&import) {
            continue;
        }
        let retained = definition
            .library_imports
            .iter()
            .find(|i| i.id == import)
            .ok_or("library type import is absent")?;
        let (source, _) = resolve_library_type_source(retained, catalog)?;
        let source = sources
            .values()
            .find(|existing| *existing == &source)
            .cloned()
            .unwrap_or(source);
        sources.insert(import, source);
    }
    Ok(sources)
}

pub(crate) fn reachable_library_type_declarations<'a>(
    library: &'a LibrarySpec,
    roots: &BTreeSet<crate::TypeId>,
) -> Result<Vec<crate::TypeDeclaration>, String> {
    library
        .validate(Default::default())
        .map_err(|e| e.to_string())?;
    let mut pending: Vec<_> = roots.iter().copied().collect();
    let mut included = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if !included.insert(id) {
            continue;
        }
        if included.len() > 64 {
            return Err("library reachable type closure exceeds 64".into());
        }
        let declaration = library
            .types
            .iter()
            .find(|d| d.id == id)
            .ok_or("library type is absent from full declaration contract")?;
        let children: Vec<_> = match &declaration.body {
            crate::TypeDeclarationKind::Array { element, .. } => vec![*element],
            crate::TypeDeclarationKind::Struct { fields } => {
                fields.iter().map(|f| f.data_type).collect()
            }
            crate::TypeDeclarationKind::Enum { .. } => vec![],
        };
        for child in children {
            if let crate::PinType::NamedType(id) = child {
                pending.push(id);
            }
        }
    }
    Ok(library
        .types
        .iter()
        .filter(|d| included.contains(&d.id))
        .cloned()
        .collect())
}

/// The composition root supplies this catalog from verified implementations.
/// An author snapshot alone cannot populate the executable catalog.
#[derive(Clone, Debug, PartialEq)]
pub struct LibraryCatalogEntry {
    pub library: Arc<LibrarySpec>,
    pub reference: ExactCallableRef,
    pub package_source: Option<LibraryPackageSource>,
}

impl LibraryCatalogEntry {
    /// Structural consistency only. The composition root verifies the actual
    /// implementation and digest before publishing an executable catalog.
    pub fn validate(&self) -> Result<(), String> {
        if self.package_source.is_some()
            && matches!(
                self.reference.implementation,
                ImplementationRef::Builtin { .. }
            )
        {
            return Err("Builtin callable cannot have a package source".into());
        }
        self.reference
            .validate_against_library(
                &self.library,
                &self.reference.identity.contract_digest,
                Default::default(),
            )
            .map_err(|error| error.to_string())
    }
}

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
    match request
        .arguments
        .get(&"blueprint.package_source".parse().unwrap())
    {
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
        return match request.arguments.get(&"blueprint.payload".parse().unwrap()) {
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
    let text = |name: &str, max| match request.arguments.get(&name.parse().unwrap()) {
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
    let text = |name: &str, max: usize| match request.arguments.get(&name.parse().unwrap()) {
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

pub(crate) fn create_from_request(
    definition: &mut BlueprintDefinition,
    graph: GraphId,
    request: &SemanticActionRequest,
) -> Result<(), ProjectCommandError> {
    let text = |name: &str| -> Result<&str, ProjectCommandError> {
        match request.arguments.get(&name.parse().unwrap()) {
            Some(SemanticValue::Text(value)) => Ok(value),
            _ => Err(fail(format!("{name} must be text"))),
        }
    };
    let library_json = text("blueprint.library_spec")?;
    let reference_json = text("blueprint.callable_ref")?;
    if library_json.len() > 1024 * 1024 || reference_json.len() > 4096 {
        return Err(fail("library creation request exceeds byte budget"));
    }
    let entry = LibraryCatalogEntry {
        package_source: request_package_source(request)?,
        library: Arc::new(
            serde_json::from_str(library_json)
                .map_err(|error| fail(format!("invalid library contract: {error}")))?,
        ),
        reference: serde_json::from_str(reference_json)
            .map_err(|error| fail(format!("invalid callable reference: {error}")))?,
    };
    entry.validate().map_err(fail)?;
    let position = ["blueprint.position_x", "blueprint.position_y"].map(|key| {
        match request.arguments.get(&key.parse().unwrap()) {
            Some(SemanticValue::Number(value))
                if value.is_finite() && value.abs() <= 10_000_000.0 =>
            {
                Ok(*value as f32)
            }
            _ => Err(fail("library node requires finite layout coordinates")),
        }
    });
    let [x, y] = position;
    create_call(definition, graph, entry, [x?, y?])?;
    Ok(())
}

/// Structural creation is atomic and can preserve an unavailable implementation.
/// Execution always requires a separately resolved catalog.
pub fn create_call(
    definition: &mut BlueprintDefinition,
    graph: GraphId,
    entry: LibraryCatalogEntry,
    position: [f32; 2],
) -> Result<crate::NodeId, ProjectCommandError> {
    entry.validate().map_err(fail)?;
    if position
        .iter()
        .any(|value| !value.is_finite() || value.abs() > 10_000_000.)
    {
        return Err(fail("invalid library node position"));
    }
    let mut candidate = definition.clone();
    if candidate.graph(graph).is_none() {
        return Err(fail("library node graph is absent"));
    }
    let source_key = blueprint_definition::LibraryImportSourceKey::for_callable(
        &entry.library,
        entry.package_source,
        &entry.reference.implementation,
    );
    let mut existing = None;
    for (index, import) in candidate.library_imports.iter().enumerate() {
        if import
            .source_key()
            .map_err(|error| fail(error.to_string()))?
            == source_key
        {
            existing = Some(index);
            break;
        }
    }
    let import_id = if let Some(index) = existing {
        let import = &mut candidate.library_imports[index];
        if import.library != *entry.library || import.package_source != entry.package_source {
            return Err(fail(
                "library release differs from retained snapshot; explicitly rebind first",
            ));
        }
        if let Some(reference) = import.callables.iter().find(|reference| {
            reference.identity.function_id == entry.reference.identity.function_id
        }) {
            if reference != &entry.reference {
                return Err(fail(
                    "function implementation changed; explicitly rebind first",
                ));
            }
        } else {
            import.callables.push(entry.reference.clone());
        }
        import.id
    } else {
        let id = SystemIdGenerator.generate();
        candidate.library_imports.push(LibraryImport {
            reference_owner: None,
            id,
            library: entry.library.as_ref().clone(),
            callables: vec![entry.reference.clone()],
            package_source: entry.package_source,
        });
        id
    };
    let id = SystemIdGenerator.generate();
    let mut node = NodeData::new(id, NodeTemplate::LibraryCall);
    node.property = NodeProperty::LibraryCall(LibraryCallProperty {
        context_target: None,
        import: Some(import_id),
        function_id: entry.reference.identity.function_id.clone(),
        error_mode: crate::LibraryErrorMode::Propagate,
        input_overrides: BTreeMap::new(),
        parameter_overrides: BTreeMap::new(),
    });
    node.title = entry
        .library
        .functions
        .iter()
        .find(|function| function.id == entry.reference.identity.function_id)
        .ok_or_else(|| fail("function absent"))?
        .name
        .clone();
    node.dynamic_pins = blueprint_definition::node_signature(&candidate, graph, &node, &[])
        .map_err(|error| fail(error.to_string()))?;
    let ids = NamespacedIdGenerator::new(*id.as_raw());
    node.pins = node
        .dynamic_pins
        .iter()
        .map(|pin| ids.derive(format!("pin/{}", pin.id)))
        .collect();
    let presentation = crate::NodePresentation::for_node(&node, position);
    let data = &mut candidate
        .graphs
        .iter_mut()
        .find(|value| value.id == graph)
        .unwrap()
        .data;
    data.nodes.push(node);
    data.presentation.nodes.insert(id, presentation);
    candidate
        .validate(Default::default())
        .map_err(|error| fail(error.to_string()))?;
    *definition = candidate;
    Ok(id)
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
    let target = parse_context_target(value)?;
    let NodeProperty::LibraryCall(call) = property else {
        return Err(fail("library context requires a library call"));
    };
    validate_context_edit_target(definition, call)?;
    let previous = call.context_target;
    call.context_target = target;
    if let Err(error) = definition.validate_library_context_target(call) {
        call.context_target = previous;
        return Err(fail(error.to_string()));
    }
    Ok(())
}

pub(crate) fn is_override_request(request: &SemanticActionRequest) -> bool {
    request.operation.as_str() == "blueprint.property_set"
        && request.target.kind.as_str() == "blueprint.node"
        && matches!(request.arguments.get(&"blueprint.property_name".parse().unwrap()),
            Some(SemanticValue::Text(name)) if matches!(name.as_str(),
                "blueprint.library_input" | "blueprint.library_parameter"))
}

pub fn is_context_request(request: &SemanticActionRequest) -> bool {
    request.operation.as_str() == "blueprint.property_set"
        && request.target.kind.as_str() == "blueprint.node"
        && matches!(request.arguments.get(&"blueprint.property_name".parse().unwrap()),
            Some(SemanticValue::Text(name)) if name == "blueprint.library_context")
}
pub(crate) fn validate_context_edit_target(
    definition: &BlueprintDefinition,
    call: &LibraryCallProperty,
) -> Result<(), ProjectCommandError> {
    let (_, spec, _) = definition
        .library_callable(call)
        .map_err(|error| fail(error.to_string()))?;
    if spec.host_context.is_none() {
        return Err(fail("this function declares no bound object context"));
    }
    definition
        .validate_library_context_target(call)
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
            if let Some(SemanticValue::Text(id)) = fields.get(&"library.binding".parse().unwrap()) {
                if id.len() > 128 {
                    return Err(fail("library context BindingId exceeds budget"));
                }
                Some(LibraryContextTarget::Binding {
                    binding: id
                        .parse()
                        .map_err(|_| fail("library context requires BindingId"))?,
                })
            } else if let Some(SemanticValue::Text(id)) =
                fields.get(&"library.import".parse().unwrap())
            {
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
    let Some(SemanticValue::Text(field)) = values.get(&"library.field".parse().unwrap()) else {
        return Err(fail("stable library field ID required"));
    };
    let value = values
        .get(&"library.value".parse().unwrap())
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
            .validate_library_context_target(new)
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

/// Compare executable facts, ignoring labels and declaration presentation order.
pub(crate) fn same_contract(left: &CallableSpec, right: &CallableSpec) -> bool {
    let ports = |fields: &[CallablePortSpec]| {
        fields
            .iter()
            .map(|field| {
                (
                    field.key.clone(),
                    (
                        field.value_type,
                        field.default.clone(),
                        field.constraints.clone(),
                    ),
                )
            })
            .collect::<BTreeMap<_, _>>()
    };
    let parameters = |fields: &[CallableParameterSpec]| {
        fields
            .iter()
            .map(|field| {
                (
                    field.key.clone(),
                    (
                        field.value_type,
                        field.default.clone(),
                        field.constraints.clone(),
                    ),
                )
            })
            .collect::<BTreeMap<_, _>>()
    };
    let errors = |fields: &[CallableErrorSpec]| {
        fields
            .iter()
            .map(|field| (field.code.clone(), field.retryable))
            .collect::<BTreeMap<_, _>>()
    };
    left.id == right.id
        && left.version == right.version
        && left.effect == right.effect
        && left.call_kind == right.call_kind
        && left.determinism == right.determinism
        && left.query_epoch == right.query_epoch
        && left.state_model == right.state_model
        && left.host_context == right.host_context
        && ports(&left.inputs) == ports(&right.inputs)
        && ports(&left.outputs) == ports(&right.outputs)
        && parameters(&left.parameters) == parameters(&right.parameters)
        && errors(&left.errors) == errors(&right.errors)
        && left
            .capabilities
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            == right.capabilities.iter().collect()
}

pub(crate) fn resolve_call(
    definition: &BlueprintDefinition,
    node: &NodeData,
    catalog: &[LibraryCatalogEntry],
    sources: &BTreeMap<crate::LibraryImportId, Arc<blueprint::LibraryTypeSource>>,
) -> Result<Arc<blueprint::CompiledLibraryCall>, String> {
    let NodeProperty::LibraryCall(property) = &node.property else {
        return Err("library node property missing".into());
    };
    let (import, snapshot, reference) = definition
        .library_callable(property)
        .map_err(|error| error.to_string())?;
    if matches!(reference.implementation, ImplementationRef::Wasm { .. })
        && import.package_source.is_none()
    {
        return Err("WASM 函数尚未绑定精确项目包来源".into());
    }
    let mut matches = catalog.iter().filter(|entry| {
        &entry.reference == reference && entry.package_source == import.package_source
    });
    let entry = matches.next().ok_or_else(|| {
        format!(
            "函数库 {} / {} 的精确实现不可用",
            import.library.id, property.function_id
        )
    })?;
    if matches.next().is_some() {
        return Err("ambiguous duplicate callable in frozen catalog".into());
    }
    entry.validate()?;
    let actual = entry
        .library
        .functions
        .iter()
        .find(|function| function.id == property.function_id)
        .ok_or("frozen callable is absent")?;
    if entry.library.identity() != import.library.identity() || !same_contract(snapshot, actual) {
        return Err("保留的函数契约与实际实现不一致，需要显式重新绑定".into());
    }
    let mut overrides = BTreeMap::new();
    for (id, value) in &property.parameter_overrides {
        let parameter = actual
            .parameters
            .iter()
            .find(|parameter| {
                derive_parameter_id(entry.library.namespace, &actual.id, &parameter.key).ok()
                    == Some(*id)
            })
            .ok_or("parameter identity differs from frozen callable")?;
        let local = definition
            .library_call_value_local(
                import.id,
                parameter.value_type,
                &parameter.constraints,
                value,
            )
            .map_err(|e| e.to_string())?;
        overrides.insert(parameter.key.clone(), local);
    }
    let call = if actual.host_context.is_some() {
        // Entry validation already closes the exact profile contract; only this
        // public endpoint Task may cross the external Host context boundary.
        let external_public_number = actual.host_context
            == Some(HostContextSpec::UiPublicPropertyNumber)
            && matches!(
                property.context_target,
                Some(blueprint_definition::LibraryContextTarget::PublicInterface { .. })
            )
            && entry.package_source.is_some()
            && matches!(
                &reference.implementation,
                ImplementationRef::Wasm { profile, .. }
                    if profile == PUBLIC_NUMBER_TASK_WASM_PROFILE
            );
        let external_animator = actual.host_context
            == Some(HostContextSpec::BoundObject {
                object_kind: HostContextObjectKind::Animator,
            })
            && matches!(
                property.context_target,
                Some(blueprint_definition::LibraryContextTarget::Binding { .. })
            )
            && entry.package_source.is_some()
            && matches!(
                &reference.implementation,
                ImplementationRef::Wasm { profile, .. }
                    if profile == ANIMATOR_TASK_WASM_PROFILE
            );
        if !matches!(reference.implementation, ImplementationRef::Builtin { .. })
            && !external_public_number
            && !external_animator
        {
            return Err("绑定对象上下文仅支持可信内置函数或精确受控外部 Task".into());
        }
        definition
            .validate_library_context_target(property)
            .map_err(|error| error.to_string())?;
        match property.context_target {
            Some(blueprint_definition::LibraryContextTarget::Binding { binding }) => {
                blueprint::CompiledLibraryCall::new_bound(
                    reference.clone(),
                    &entry.library,
                    &entry.reference.identity.contract_digest,
                    overrides,
                    binding,
                )
            }
            Some(blueprint_definition::LibraryContextTarget::PublicInterface { import }) => {
                blueprint::CompiledLibraryCall::new_public_property(
                    reference.clone(),
                    &entry.library,
                    &entry.reference.identity.contract_digest,
                    overrides,
                    import,
                )
            }
            None => return Err("尚未配置函数 Host 上下文（对象绑定或公开属性）".into()),
        }
    } else if actual
        .inputs
        .iter()
        .chain(&actual.outputs)
        .map(|field| field.value_type)
        .chain(actual.parameters.iter().map(|field| field.value_type))
        .any(|ty| matches!(ty, ScalarType::Named(_)))
    {
        blueprint::CompiledLibraryCall::new_typed(
            reference.clone(),
            &entry.library,
            &entry.reference.identity.contract_digest,
            overrides,
            sources
                .get(&import.id)
                .ok_or("verified library type source missing")?
                .clone(),
        )
    } else {
        blueprint::CompiledLibraryCall::new(
            reference.clone(),
            &entry.library,
            &entry.reference.identity.contract_digest,
            overrides,
        )
    };
    call.and_then(|call| call.with_error_mode(property.error_mode))
        .and_then(|call| call.with_package_source(entry.package_source))
        .map(Arc::new)
        .map_err(|error| error.to_string())
}
