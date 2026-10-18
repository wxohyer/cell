//! Frozen library catalog validation and executable call lowering.
pub use blueprint_definition::function_library::*;
use blueprint_definition::{
    AuthorValue, BlueprintDefinition, LibraryImport, LibraryPackageSource, NodeData, NodeProperty,
};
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

pub use cell_blueprint_function::LibraryCatalogEntry;

/// Compare executable facts, ignoring labels and declaration presentation order.
fn same_contract(left: &CallableSpec, right: &CallableSpec) -> bool {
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

pub fn resolve_call(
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
