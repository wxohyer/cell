//! Resolve bindings, exact type sources and declared values before lowering any graph.
use super::*;

pub(super) fn resolve(
    input: &CompileDefinitionInput<'_>,
    types: &blueprint::TypeTable,
    context: &crate::typed_compiler::ResolvedTypeContext<'_>,
) -> Result<CompiledProgram, ProgramCompileError> {
    let CompileDefinitionInput {
        owner,
        definition,
        library_catalog,
        ..
    } = *input;
    let resolver = |ty: PinType| -> Result<ValueType, ProgramCompileError> {
        crate::typed_compiler::resolve_author_type_with_context(context, ty)
    };
    let mut program = CompiledProgram::new_with_source(owner, input.source).map_err(error)?;
    program.required_bindings = input.required_bindings.clone();
    if program.required_bindings.len() != definition.bindings.len() {
        return Err(error(
            "static required binding set differs from declaration",
        ));
    }
    for binding in &definition.bindings {
        let contract = program
            .required_bindings
            .get(&binding.id)
            .ok_or_else(|| error("static binding contract missing"))?;
        if !matches!(
            (binding.kind, contract),
            (
                BindingKind::Resource,
                blueprint::CompiledBindingRequirement::Resource { .. }
            ) | (
                BindingKind::LocalTarget,
                blueprint::CompiledBindingRequirement::Local { .. }
            )
        ) {
            return Err(error("static binding contract kind mismatch"));
        }
    }
    program.library_type_sources = context.library_imports.clone();
    program.types = crate::typed_compiler::compile_type_table(input.source, &definition.types)?;
    let references = crate::function_library::library_type_references(definition).map_err(error)?;
    let mut library_roots: BTreeMap<crate::LibraryImportId, BTreeSet<crate::TypeId>> =
        BTreeMap::new();
    for &ty in &references {
        if let PinType::LibraryType { import, type_id } = ty {
            library_roots.entry(import).or_default().insert(type_id);
        }
    }
    for (id, roots) in library_roots {
        let retained = definition
            .library_imports
            .iter()
            .find(|i| i.id == id)
            .ok_or_else(|| error("library type import missing"))?;
        let (_, library) =
            crate::function_library::resolve_library_type_source(retained, library_catalog)
                .map_err(error)?;
        let declarations =
            crate::function_library::reachable_library_type_declarations(&library, &roots)
                .map_err(error)?;
        merge_type_table(
            &mut program.types,
            blueprint::compile_library_type_table(
                context
                    .library_imports
                    .get(&id)
                    .ok_or_else(|| error("library type source missing"))?,
                &declarations,
            )
            .map_err(error)?,
        )?;
    }
    for (outer, signature) in input.imports {
        for retained in &signature.declaration.required_library_types {
            let (source, library) =
                crate::function_library::resolve_library_type_source(retained, library_catalog)
                    .map_err(error)?;
            let frozen = signature
                .library_type_sources
                .get(&retained.id)
                .ok_or_else(|| error("frozen public library type source missing"))?;
            if frozen != &source {
                return Err(error(
                    "frozen public library type provenance differs from actual catalog",
                ));
            }
            let mut roots = BTreeSet::new();
            for port in signature
                .declaration
                .inputs
                .iter()
                .chain(&signature.declaration.outputs)
            {
                match port.data_type {
                    PinType::LibraryType { import, type_id } if import == retained.id => {
                        roots.insert(type_id);
                    }
                    PinType::ImportedLibraryType {
                        library, type_id, ..
                    } if library == retained.id => {
                        roots.insert(type_id);
                    }
                    _ => {}
                }
            }
            for ty in &references {
                if let PinType::ImportedLibraryType {
                    import,
                    library,
                    type_id,
                } = *ty
                    && import == *outer
                    && library == retained.id
                {
                    roots.insert(type_id);
                }
            }
            let declarations =
                crate::function_library::reachable_library_type_declarations(&library, &roots)
                    .map_err(error)?;
            merge_type_table(
                &mut program.types,
                blueprint::compile_library_type_table(frozen, &declarations).map_err(error)?,
            )?;
        }
    }
    program.import_signatures = input
        .imports
        .iter()
        .map(|(id, s)| Ok((*id, normalize_compiled_signature(s)?)))
        .collect::<Result<_, ProgramCompileError>>()?;
    for signature in input.imports.values() {
        let table = crate::typed_compiler::compile_type_table(
            signature.definition_source,
            &signature.declaration.required_types,
        )?;
        for (key, value) in table {
            if let Some(prior) = program.types.insert(key, value.clone())
                && prior != value
            {
                return Err(error("conflicting frozen type contract"));
            }
        }
    }

    {
        let mut pending: Vec<_> = program.types.keys().cloned().collect();
        for signature in program.import_signatures.values() {
            pending.extend(
                signature
                    .inputs
                    .iter()
                    .chain(&signature.outputs)
                    .filter_map(|p| {
                        if let ValueType::Typed(key) = &p.ty {
                            Some(key.clone())
                        } else {
                            None
                        }
                    }),
            );
        }
        let mut visited = BTreeSet::new();
        while let Some(key) = pending.pop() {
            if !visited.insert(key.clone()) {
                continue;
            }
            let value = types
                .get(&key)
                .or_else(|| program.types.get(&key))
                .ok_or_else(|| error("exact imported type table missing"))?
                .clone();
            match &value {
                blueprint::CompiledTypeDeclaration::Array {
                    element: ValueType::Typed(key),
                    ..
                } => pending.push(key.clone()),
                blueprint::CompiledTypeDeclaration::Struct { fields } => {
                    pending.extend(fields.values().filter_map(|f| {
                        if let ValueType::Typed(key) = &f.data_type {
                            Some(key.clone())
                        } else {
                            None
                        }
                    }))
                }
                _ => {}
            }
            if let Some(prior) = program.types.insert(key, value.clone())
                && prior != value
            {
                return Err(error("conflicting exact frozen type source"));
            }
        }
        blueprint::validate_type_table(&program.types).map_err(error)?;
    }
    for import in &definition.imports {
        let normalized = program
            .import_signatures
            .get(&import.id)
            .ok_or_else(|| error("resolved code import contract missing"))?;
        let mut author = import.signature.clone();
        normalize_declaration_signature(&mut author, normalized.definition_source)?;
        if normalized.declaration != author {
            return Err(error(
                "resolved import signature differs from author projection",
            ));
        }
        if !matches!(
            program.required_bindings.get(&import.binding),
            Some(blueprint::CompiledBindingRequirement::Resource { .. })
        ) {
            return Err(error("import requires resource binding contract"));
        }
        program.import_templates.insert(
            import.id,
            blueprint::CompiledInterfaceImportTemplate {
                binding: import.binding,
                signature: normalized.declaration.clone(),
            },
        );
    }
    for graph in &definition.graphs {
        let mut locals = BTreeMap::new();
        for local in &graph.locals {
            let default = crate::typed_compiler::compile_author_value_with_context(
                definition,
                context,
                &program.types,
                &local.default,
                local.data_type,
            )?;
            locals.insert(
                local.id,
                blueprint::CompiledLocalVariable {
                    id: local.id,
                    name: local.name.clone(),
                    data_type: resolver(local.data_type)?,
                    default,
                },
            );
        }
        if !locals.is_empty() {
            program.locals.insert(graph.id, locals);
        }
    }
    for variable in &definition.variables {
        let value = &variable.default;
        value
            .validate_type(variable.data_type)
            .map_err(|e| error(e.to_string()))?;
        let ty = resolver(
            blueprint_definition::variable_type(definition, variable)
                .map_err(|e| error(e.to_string()))?,
        )?;
        if let AuthorValue::Binding(id) = value {
            let actual = match program
                .required_bindings
                .get(id)
                .ok_or_else(|| error("variable binding is unresolved"))?
            {
                blueprint::CompiledBindingRequirement::Local { .. } => ValueType::Handle,
                blueprint::CompiledBindingRequirement::Resource { .. } => ValueType::Resource,
            };

            if !ty.can_cast_from(&actual) {
                return Err(error(
                    "initial binding changes the declared variable signature",
                ));
            }
            program.variable_bindings.insert(variable.id, *id);
        }
        program.variables.insert(
            variable.id,
            (
                ty,
                crate::typed_compiler::compile_author_value_with_context(
                    definition,
                    context,
                    &program.types,
                    value,
                    variable.data_type,
                )?,
            ),
        );
    }
    for event in &definition.events {
        program
            .event_schemas
            .insert(event.id, entry_ports(&event.parameters, &resolver)?);
    }
    for interface in &definition.interfaces {
        if interface.kind == InterfaceKind::Event
            && interface.visibility == InterfaceVisibility::Public
            && let Some(event) = interface.event
        {
            program.public_events.insert(event);
        }
    }
    Ok(program)
}
fn normalize_declaration_signature(
    signature: &mut PublicInterfaceSignature,
    source: blueprint::DefinitionSourceKey,
) -> Result<(), ProgramCompileError> {
    let declaration = signature.declaration_source.unwrap_or(DeclarationSource {
        project: source.resource.project,
        asset: source.resource.resource,
        definition: source.definition,
        pinned_revision: match source.resource.version {
            blueprint::ResourceVersion::Published { revision } => Some(revision),
            _ => None,
        },
    });
    signature.declaration_source = Some(DeclarationSource {
        pinned_revision: match source.resource.version {
            blueprint::ResourceVersion::Published { revision } => Some(revision),
            _ => None,
        },
        ..declaration
    });
    let actual_pin = match source.resource.version {
        blueprint::ResourceVersion::Published { revision } => Some(revision),
        _ => None,
    };
    for library in &mut signature.required_library_types {
        if let Some(owner) = &mut library.reference_owner
            && owner.project == source.resource.project
            && owner.asset == source.resource.resource
            && owner.definition == source.definition
        {
            if owner.pinned_revision.is_some() && owner.pinned_revision != actual_pin {
                return Err(error(
                    "library reference owner pin differs from exact frozen code source",
                ));
            }
            owner.pinned_revision = actual_pin;
        }
    }
    if declaration.project != source.resource.project
        || declaration.asset != source.resource.resource
        || declaration.definition != source.definition
    {
        return Err(error(
            "cached declaration source differs from exact frozen code source",
        ));
    }
    if let Some(pin) = declaration.pinned_revision
        && source.resource.version != (blueprint::ResourceVersion::Published { revision: pin })
    {
        return Err(error("cached pin differs from exact code source"));
    }
    if signature.qualified.definition != source.definition {
        return Err(error("public definition/source mismatch"));
    }
    signature.qualified.project = source.resource.project;
    signature.qualified.owner_asset = source.resource.resource;
    Ok(())
}
/// Derived Library template identity; does not mutate persistent endpoint caches.
pub fn normalize_compiled_signature(
    signature: &blueprint::CompiledPublicSignature,
) -> Result<blueprint::CompiledPublicSignature, ProgramCompileError> {
    let mut result = signature.clone();
    normalize_declaration_signature(&mut result.declaration, result.definition_source)?;
    Ok(result)
}

pub fn compiled_import_sources(
    imports: &BTreeMap<ImportId, blueprint::CompiledPublicSignature>,
) -> Result<BTreeMap<ImportId, blueprint::DefinitionSourceKey>, ProgramCompileError> {
    let mut sources = BTreeMap::new();
    for (id, signature) in imports {
        if let Some(old) = sources.insert(*id, signature.definition_source)
            && old != signature.definition_source
        {
            return Err(error("Ambiguous imported type context"));
        }
        for (id, source) in &signature.type_sources {
            if let Some(old) = sources.insert(*id, *source)
                && old != *source
            {
                return Err(error("Ambiguous nested imported type context"));
            }
        }
    }
    Ok(sources)
}

fn merge_type_table(
    target: &mut blueprint::TypeTable,
    incoming: blueprint::TypeTable,
) -> Result<(), ProgramCompileError> {
    for (key, value) in incoming {
        if let Some(prior) = target.insert(key, value.clone())
            && prior != value
        {
            return Err(error("conflicting library type declaration"));
        }
        if target.len() > 64 {
            return Err(error("combined program type table exceeds 64"));
        }
    }
    Ok(())
}
pub fn compiled_library_sources(
    direct: &BTreeMap<crate::LibraryImportId, std::sync::Arc<blueprint::LibraryTypeSource>>,
    imports: &BTreeMap<ImportId, blueprint::CompiledPublicSignature>,
) -> Result<
    BTreeMap<crate::LibraryImportId, std::sync::Arc<blueprint::LibraryTypeSource>>,
    ProgramCompileError,
> {
    let mut sources = direct.clone();
    for signature in imports.values() {
        for (id, source) in &signature.library_type_sources {
            if let Some(prior) = sources.insert(*id, source.clone())
                && prior != *source
            {
                return Err(error("ambiguous forwarded library type source"));
            }
        }
    }
    Ok(sources)
}
