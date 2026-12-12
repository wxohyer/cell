//! Nominal Host ports resolve through the same exact source context as graph pins.
use super::*;
use blueprint::{TypeKey, TypeSource};

fn used_operations(definition: &BlueprintDefinition) -> BTreeSet<HostOperation> {
    definition
        .graphs
        .iter()
        .flat_map(|g| &g.data.nodes)
        .filter_map(|n| match &n.property {
            NodeProperty::HostCall(call) => call.operation,
            _ => None,
        })
        .collect()
}
fn signatures(
    definition: &BlueprintDefinition,
    specs: &[HostOperationSpec],
    resolve: impl Fn(&ValueType) -> Result<PinType, ProgramCompileError>,
) -> Result<Vec<HostSignature>, ProgramCompileError> {
    let used = used_operations(definition);
    validate_host_catalog(specs)?;
    let mut available = Vec::new();
    for spec in specs {
        let nominal = spec
            .inputs
            .iter()
            .chain(&spec.outputs)
            .any(|p| matches!(p.ty, ValueType::Typed(_)));
        let resolvable = spec
            .inputs
            .iter()
            .chain(&spec.outputs)
            .all(|p| resolve(&p.ty).is_ok());
        if nominal && !resolvable && !used.contains(&spec.operation) {
            continue;
        }
        available.push(spec.clone());
    }
    host_signatures_using(&available, &resolve)
}
/// Author address selection grants no runtime provenance. The compiler below
/// re-resolves these imports against the actual authorized frozen catalog.
pub fn host_signatures_for_definition(
    definition: &BlueprintDefinition,
    specs: &[HostOperationSpec],
) -> Result<Vec<HostSignature>, ProgramCompileError> {
    signatures(definition, specs, |ty| {
        resolve_definition_host_type(definition, ty)
    })
}
/// Validate the actual host catalog and resolve just the operation consumed by
/// a changed author node. Other graph nodes need not be visited to find it.
pub fn host_signature_for_operation(
    definition: &BlueprintDefinition,
    operation: HostOperation,
    specs: &[HostOperationSpec],
) -> Result<Vec<HostSignature>, ProgramCompileError> {
    validate_host_catalog(specs)?;
    let spec = specs
        .iter()
        .find(|s| s.operation == operation)
        .ok_or_else(|| error("host operation not registered"))?;
    host_signatures_using(std::slice::from_ref(spec), &|ty| {
        resolve_definition_host_type(definition, ty)
    })
}
fn resolve_definition_host_type(
    definition: &BlueprintDefinition,
    ty: &ValueType,
) -> Result<PinType, ProgramCompileError> {
    let ValueType::Typed(TypeKey {
        source: TypeSource::Library(source),
        id,
    }) = ty
    else {
        return author_type(ty);
    };
    for import in &definition.library_imports {
        if import.library.identity() != *source.identity()
            || import.package_source != source.package_source()
        {
            continue;
        }
        let digest = cell_blueprint_function::library_type_contract_digest(&import.library)
            .map_err(|e| error(e.to_string()))?;
        if digest == source.contract_digest() && import.library.types.iter().any(|t| t.id == *id) {
            return Ok(PinType::LibraryType {
                import: import.id,
                type_id: *id,
            });
        }
    }
    Err(error(
        "nominal Host port requires an exact matching library type import",
    ))
}
pub fn host_signatures_with_context(
    definition: &BlueprintDefinition,
    specs: &[HostOperationSpec],
    context: &crate::typed_compiler::ResolvedTypeContext<'_>,
) -> Result<Vec<HostSignature>, ProgramCompileError> {
    signatures(definition, specs, |ty| {
        let ValueType::Typed(key) = ty else {
            return author_type(ty);
        };
        let mut candidates = Vec::new();
        if key.source == TypeSource::Definition(context.definition) {
            candidates.push(PinType::NamedType(key.id));
        }
        for import in context.library_imports.keys() {
            candidates.push(PinType::LibraryType {
                import: *import,
                type_id: key.id,
            });
        }
        for (import, signature) in context.public_imports {
            candidates.push(PinType::ImportedType {
                import: *import,
                type_id: key.id,
            });
            for library in signature.library_type_sources.keys() {
                candidates.push(PinType::ImportedLibraryType {
                    import: *import,
                    library: *library,
                    type_id: key.id,
                });
            }
        }
        for candidate in candidates {
            if crate::typed_compiler::resolve_author_type_with_context(context, candidate).as_ref()
                == Ok(ty)
            {
                return Ok(candidate);
            }
        }
        Err(error(
            "nominal Host type source is absent from this exact definition context",
        ))
    })
}

/// Validate the complete catalog without erasing nominal type contracts.
pub fn validate_host_catalog(specs: &[HostOperationSpec]) -> Result<(), ProgramCompileError> {
    let mut seen = BTreeSet::new();
    if specs.len() > HostOperation::ALL.len() {
        return Err(error("host catalog exceeds operation budget"));
    }
    for spec in specs {
        spec.validate().map_err(error)?;
        let mut names = BTreeSet::new();
        if !seen.insert(spec.operation) {
            return Err(error("ambiguous host operation catalog"));
        }
        if spec.inputs.len() > 256
            || spec.outputs.len() > 256
            || spec.inputs.iter().chain(&spec.outputs).any(|p| {
                p.name.len() > 256
                    || matches!(p.name.as_str(), "exec" | "then" | "completed")
                    || !names.insert(&p.name)
            })
        {
            return Err(error("host port identity or budget is invalid"));
        }
    }
    Ok(())
}
/// Compatibility inventory for scalar Host ports. Nominal operations require
/// `host_signatures_for_definition` or the exact frozen context variant.
pub fn host_signatures(
    specs: &[HostOperationSpec],
) -> Result<Vec<HostSignature>, ProgramCompileError> {
    validate_host_catalog(specs)?;
    let scalar = specs
        .iter()
        .filter(|s| {
            !s.inputs
                .iter()
                .chain(&s.outputs)
                .any(|p| matches!(p.ty, ValueType::Typed(_)))
        })
        .cloned()
        .collect::<Vec<_>>();
    host_signatures_using(&scalar, &author_type)
}
fn host_signatures_using(
    specs: &[HostOperationSpec],
    resolve: &impl Fn(&ValueType) -> Result<PinType, ProgramCompileError>,
) -> Result<Vec<HostSignature>, ProgramCompileError> {
    validate_host_catalog(specs)?;
    specs
        .iter()
        .map(|s| {
            let convert = |p: &blueprint::HostParameter, d| {
                Ok(PinDefinition {
                    id: p.name.clone().into(),
                    label: p.name.clone().into(),
                    data_type: resolve(&p.ty)?,
                    direction: d,
                    port: None,
                })
            };
            Ok(HostSignature {
                operation: s.operation,
                version: s.version,
                inputs: s
                    .inputs
                    .iter()
                    .map(|p| convert(p, PinDirection::Input))
                    .collect::<Result<_, ProgramCompileError>>()?,
                outputs: s
                    .outputs
                    .iter()
                    .map(|p| convert(p, PinDirection::Output))
                    .collect::<Result<_, ProgramCompileError>>()?,
            })
        })
        .collect()
}
