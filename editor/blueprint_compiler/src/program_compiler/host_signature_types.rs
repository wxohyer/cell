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
            if digest == source.contract_digest()
                && import.library.types.iter().any(|t| t.id == *id)
            {
                return Ok(PinType::LibraryType {
                    import: import.id,
                    type_id: *id,
                });
            }
        }
        Err(error(
            "nominal Host port requires an exact matching library type import",
        ))
    })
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
