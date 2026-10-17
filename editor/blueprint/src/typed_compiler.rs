//! Nominal source-qualified author values compile without a Widget or author-state writer.
use crate::*;
use blueprint::{
    CompiledPublicSignature, CompiledStructField, CompiledTypeDeclaration, DefinitionSourceKey,
    TypeKey, TypeSource, TypeTable, Value, ValueType,
};
use std::{collections::BTreeMap, sync::Arc};
fn error(text: impl Into<String>) -> ProgramCompileError {
    ProgramCompileError {
        graph: None,
        node: None,
        message: text.into(),
    }
}
/// Borrowed aggregate of already frozen inputs; never another author authority.
pub struct ResolvedTypeContext<'a> {
    pub definition: DefinitionSourceKey,
    pub public_imports: &'a BTreeMap<ImportId, CompiledPublicSignature>,
    pub library_imports: &'a BTreeMap<LibraryImportId, Arc<blueprint::LibraryTypeSource>>,
}

pub fn resolve_author_type_with_context(
    context: &ResolvedTypeContext<'_>,
    ty: PinType,
) -> Result<ValueType, ProgramCompileError> {
    let key = |source, id| ValueType::Typed(TypeKey { source, id });
    Ok(match ty {
        PinType::NamedType(id) => key(TypeSource::Definition(context.definition), id),
        PinType::ImportedType { import, type_id } => key(
            TypeSource::Definition(resolved_public_type_source(
                context
                    .public_imports
                    .get(&import)
                    .ok_or_else(|| error("imported type requires trusted resolved source"))?,
                type_id,
            )?),
            type_id,
        ),
        PinType::LibraryType { import, type_id } => key(
            TypeSource::Library(
                context
                    .library_imports
                    .get(&import)
                    .ok_or_else(|| error("library type requires actual frozen catalogue source"))?
                    .clone(),
            ),
            type_id,
        ),
        PinType::ImportedLibraryType {
            import,
            library,
            type_id,
        } => {
            let signature = context
                .public_imports
                .get(&import)
                .ok_or_else(|| error("outer public library import is unresolved"))?;
            signature
                .declaration
                .type_contract(blueprint_definition::PublicTypeAddress::Library {
                    import: library,
                    type_id,
                })
                .map_err(|e| error(e.to_string()))?;
            key(
                TypeSource::Library(
                    signature
                        .library_type_sources
                        .get(&library)
                        .ok_or_else(|| {
                            error("public library contract has no actual frozen source")
                        })?
                        .clone(),
                ),
                type_id,
            )
        }
        ty => crate::program_compiler::runtime_type(ty)?,
    })
}

pub fn resolve_author_type(
    source: DefinitionSourceKey,
    imports: &BTreeMap<ImportId, CompiledPublicSignature>,
    ty: PinType,
) -> Result<ValueType, ProgramCompileError> {
    resolve_author_type_with_context(
        &ResolvedTypeContext {
            definition: source,
            public_imports: imports,
            library_imports: &BTreeMap::new(),
        },
        ty,
    )
}
pub fn compile_type_table_for_source(
    source: TypeSource,
    declarations: &[TypeDeclaration],
) -> Result<TypeTable, ProgramCompileError> {
    match source {
        TypeSource::Definition(source) => compile_type_table(source, declarations),
        TypeSource::Library(source) => {
            blueprint::compile_library_type_table(&source, declarations).map_err(error)
        }
    }
}
pub fn compile_type_table(
    source: DefinitionSourceKey,
    declarations: &[TypeDeclaration],
) -> Result<TypeTable, ProgramCompileError> {
    blueprint_definition::validate_type_table(declarations, Default::default())
        .map_err(|e| error(e.to_string()))?;
    let mut table = TypeTable::new();
    for declaration in declarations {
        let body = match &declaration.body {
            TypeDeclarationKind::Array {
                element,
                max_items,
                element_numeric,
            } => CompiledTypeDeclaration::Array {
                element_numeric: element_numeric.clone(),
                element: resolve_author_type(source, &BTreeMap::new(), *element)?,
                max_items: *max_items,
            },
            TypeDeclarationKind::Struct { fields } => CompiledTypeDeclaration::Struct {
                fields: fields
                    .iter()
                    .map(|f| {
                        Ok((
                            f.id,
                            CompiledStructField {
                                numeric: f.numeric.clone(),
                                name: f.name.clone(),
                                data_type: resolve_author_type(
                                    source,
                                    &BTreeMap::new(),
                                    f.data_type,
                                )?,
                            },
                        ))
                    })
                    .collect::<Result<_, ProgramCompileError>>()?,
            },
            TypeDeclarationKind::Enum { variants } => CompiledTypeDeclaration::Enum {
                variants: variants.iter().map(|v| (v.id, v.name.clone())).collect(),
            },
        };
        table.insert(
            TypeKey {
                source: TypeSource::Definition(source),
                id: declaration.id,
            },
            body,
        );
    }
    blueprint::validate_type_table(&table).map_err(error)?;
    Ok(table)
}
pub fn compile_author_value(
    definition: &BlueprintDefinition,
    source: DefinitionSourceKey,
    imports: &BTreeMap<ImportId, CompiledPublicSignature>,
    table: &TypeTable,
    value: &AuthorValue,
    expected: PinType,
) -> Result<Value, ProgramCompileError> {
    compile_author_value_with_context(
        definition,
        &ResolvedTypeContext {
            definition: source,
            public_imports: imports,
            library_imports: &BTreeMap::new(),
        },
        table,
        value,
        expected,
    )
}
pub fn compile_author_value_with_context(
    definition: &BlueprintDefinition,
    context: &ResolvedTypeContext<'_>,
    table: &TypeTable,
    value: &AuthorValue,
    expected: PinType,
) -> Result<Value, ProgramCompileError> {
    definition
        .validate_author_value(value, expected, Default::default())
        .map_err(|e| error(e.to_string()))?;
    fn build(
        context: &ResolvedTypeContext<'_>,
        table: &TypeTable,
        value: &AuthorValue,
        depth: usize,
    ) -> Result<Value, ProgramCompileError> {
        if depth > blueprint_definition::MAX_TYPE_DEPTH {
            return Err(error("literal depth budget exceeded"));
        }
        let key = |ty| -> Result<TypeKey, ProgramCompileError> {
            let ValueType::Typed(key) = resolve_author_type_with_context(context, ty)? else {
                return Err(error("compound literal requires nominal type"));
            };
            Ok(key)
        };
        Ok(match value {
            AuthorValue::Array { ty, items } => Value::Array(
                blueprint::TypedArrayValue::new(
                    table,
                    key(*ty)?,
                    items
                        .iter()
                        .map(|v| build(context, table, v, depth + 1))
                        .collect::<Result<_, _>>()?,
                )
                .map_err(error)?,
            ),
            AuthorValue::Struct { ty, fields } => Value::Struct(
                blueprint::TypedStructValue::new(
                    table,
                    key(*ty)?,
                    fields
                        .iter()
                        .map(|(id, v)| Ok((*id, build(context, table, v, depth + 1)?)))
                        .collect::<Result<_, ProgramCompileError>>()?,
                )
                .map_err(error)?,
            ),
            AuthorValue::Enum { ty, variant } => Value::Enum(
                blueprint::TypedEnumValue::new(table, key(*ty)?, *variant).map_err(error)?,
            ),
            AuthorValue::Integer(v) => Value::Int(*v),
            AuthorValue::Number(v) => Value::Float(*v),
            AuthorValue::Boolean(v) => Value::Bool(*v),
            AuthorValue::String(v) => Value::Str(v.clone()),
            AuthorValue::Text(v) => Value::Text(v.clone()),
            AuthorValue::Name(v) => Value::Name(v.clone()),
            AuthorValue::Color(v) => Value::Color(*v),
            AuthorValue::Vector(v) => Value::Vector(*v),
            AuthorValue::None | AuthorValue::Binding(_) => Value::None,
        })
    }
    build(context, table, value, 0)
}

/// Public constructor literals are interpreted in the trusted declaration's type
/// context; the supplied signature and resolved ports must already be verified.
/// No Binding or runtime handle can be manufactured by an author literal.
pub fn compile_public_literal(
    table: &TypeTable,
    signature: &CompiledPublicSignature,
    value: &AuthorValue,
    expected: &ValueType,
) -> Result<Value, ProgramCompileError> {
    compile_public_literal_with_context(table, signature, None, value, expected)
}

pub fn compile_public_literal_with_context(
    table: &TypeTable,
    signature: &CompiledPublicSignature,
    context: Option<&ResolvedTypeContext<'_>>,
    value: &AuthorValue,
    expected: &ValueType,
) -> Result<Value, ProgramCompileError> {
    fn build(
        table: &TypeTable,
        signature: &CompiledPublicSignature,
        context: Option<&ResolvedTypeContext<'_>>,
        value: &AuthorValue,
        expected: &ValueType,
        depth: usize,
        count: &mut usize,
    ) -> Result<Value, ProgramCompileError> {
        *count = count.saturating_add(1);
        if depth > 32 || *count > 16384 {
            return Err(error("literal budget exceeded"));
        }
        let resolve = |ty: PinType| -> Result<TypeKey, ProgramCompileError> {
            match ty {
                PinType::NamedType(id) => Ok(TypeKey {
                    source: TypeSource::Definition(signature.definition_source),
                    id,
                }),
                PinType::ImportedType { import: _, type_id } => Ok(TypeKey {
                    source: TypeSource::Definition(resolved_public_type_source(
                        signature, type_id,
                    )?),
                    id: type_id,
                }),
                PinType::LibraryType { import, type_id } => {
                    signature
                        .declaration
                        .type_contract(blueprint_definition::PublicTypeAddress::Library {
                            import,
                            type_id,
                        })
                        .map_err(|e| error(e.to_string()))?;
                    Ok(TypeKey {
                        source: TypeSource::Library(
                            signature
                                .library_type_sources
                                .get(&import)
                                .ok_or_else(|| error("public library source is missing"))?
                                .clone(),
                        ),
                        id: type_id,
                    })
                }
                PinType::ImportedLibraryType {
                    import,
                    library,
                    type_id,
                } => {
                    // These are the exporter’s own inner import addresses. A
                    // verified raw port supplies the complete association; a
                    // caller’s outer address still needs its separate context.
                    if signature.declaration.inputs.iter().chain(&signature.declaration.outputs).any(|port| {
                        matches!(port.data_type, PinType::ImportedLibraryType { import: actual, library: actual_library, .. }
                            if actual == import && actual_library == library)
                    }) {
                        signature.declaration.type_contract(blueprint_definition::PublicTypeAddress::Library {
                            import: library, type_id,
                        }).map_err(|e| error(e.to_string()))?;
                        return Ok(TypeKey {
                            source: TypeSource::Library(signature.library_type_sources.get(&library)
                                .ok_or_else(|| error("verified public library source is missing"))?.clone()),
                            id: type_id,
                        });
                    }
                    let context = context.ok_or_else(|| {
                        error("imported library literal requires actual outer import context")
                    })?;
                    let ValueType::Typed(key) = resolve_author_type_with_context(context, ty)?
                    else {
                        return Err(error("nominal library source required"));
                    };
                    Ok(key)
                }
                _ => Err(error("compound literal requires named type")),
            }
        };
        let result = match value {
            AuthorValue::Binding(_) => return Err(error("public literal cannot contain Binding")),
            AuthorValue::Array { ty, items } => {
                let key = resolve(*ty)?;
                if expected != &ValueType::Typed(key.clone()) {
                    return Err(error("literal source/type differs from public port"));
                }
                let Some(CompiledTypeDeclaration::Array {
                    element, max_items, ..
                }) = table.get(&key)
                else {
                    return Err(error("array declaration missing"));
                };
                if items.len() > *max_items as usize {
                    return Err(error("array capacity exceeded"));
                }
                Value::Array(
                    blueprint::TypedArrayValue::new(
                        table,
                        key,
                        items
                            .iter()
                            .map(|v| build(table, signature, context, v, element, depth + 1, count))
                            .collect::<Result<_, _>>()?,
                    )
                    .map_err(error)?,
                )
            }
            AuthorValue::Struct { ty, fields } => {
                let key = resolve(*ty)?;
                if expected != &ValueType::Typed(key.clone()) {
                    return Err(error("literal source/type differs from public port"));
                }
                let Some(CompiledTypeDeclaration::Struct { fields: decl }) = table.get(&key) else {
                    return Err(error("struct declaration missing"));
                };
                if fields.len() != decl.len() {
                    return Err(error("struct fields mismatch"));
                }
                let mut built = BTreeMap::new();
                for (id, field) in decl {
                    built.insert(
                        *id,
                        build(
                            table,
                            signature,
                            context,
                            fields
                                .get(id)
                                .ok_or_else(|| error("literal field missing"))?,
                            &field.data_type,
                            depth + 1,
                            count,
                        )?,
                    );
                }
                Value::Struct(blueprint::TypedStructValue::new(table, key, built).map_err(error)?)
            }
            AuthorValue::Enum { ty, variant } => {
                let key = resolve(*ty)?;
                if expected != &ValueType::Typed(key.clone()) {
                    return Err(error("literal source/type differs from public port"));
                }
                Value::Enum(blueprint::TypedEnumValue::new(table, key, *variant).map_err(error)?)
            }
            AuthorValue::Integer(v) => Value::Int(*v),
            AuthorValue::Number(v) => Value::Float(*v),
            AuthorValue::Boolean(v) => Value::Bool(*v),
            AuthorValue::String(v) => Value::Str(v.clone()),
            AuthorValue::Text(v) => Value::Text(v.clone()),
            AuthorValue::Name(v) => Value::Name(v.clone()),
            AuthorValue::Color(v) => Value::Color(*v),
            AuthorValue::Vector(v) => Value::Vector(*v),
            AuthorValue::None => Value::None,
        };
        if &result.value_type() != expected
            && !(matches!(result, Value::None)
                && matches!(
                    expected,
                    ValueType::Handle | ValueType::Resource | ValueType::Object | ValueType::Any
                ))
            && !(expected == &ValueType::Any && !matches!(result.value_type(), ValueType::Typed(_)))
        {
            return Err(error("literal type differs from public port"));
        }
        Ok(result)
    }
    let result = build(table, signature, context, value, expected, 0, &mut 0)?;
    blueprint::validate_typed_value(table, &result.value_type(), &result, Default::default())
        .map_err(error)?;
    Ok(result)
}

pub fn resolved_public_type_source(
    signature: &CompiledPublicSignature,
    id: TypeId,
) -> Result<DefinitionSourceKey, ProgramCompileError> {
    let address = signature
        .declaration
        .unique_definition_type_address(id)
        .map_err(|e| error(e.to_string()))?;
    let blueprint_definition::PublicTypeContract::Definition {
        source: declaration,
        ..
    } = signature
        .declaration
        .type_contract(address)
        .map_err(|e| error(e.to_string()))?
    else {
        return Err(error("Definition source required"));
    };
    let mut candidates = std::collections::BTreeSet::new();
    for source in
        std::iter::once(signature.definition_source).chain(signature.type_sources.values().copied())
    {
        if source.resource.project == declaration.project
            && source.resource.resource == declaration.asset
            && source.definition == declaration.definition
            && declaration.pinned_revision.is_none_or(|revision| {
                source.resource.version == blueprint::ResourceVersion::Published { revision }
            })
        {
            candidates.insert(source);
        }
    }
    if candidates.len() != 1 {
        return Err(error("Ambiguous or missing exact imported type source"));
    }
    Ok(*candidates.iter().next().unwrap())
}
