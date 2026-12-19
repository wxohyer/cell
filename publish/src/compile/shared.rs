//! Frozen declaration code and concrete endpoint plans never share author ownership.
use super::*;
use blueprint::{
    BindingOwner, CompiledBindingRequirement, CompiledPublicSignature, DefinitionSourceKey,
    EntryPort, InstanceBindingPlan, OwnerLocalSource, ResolvedBinding, ResolvedPublicImport,
    TypeTable,
};
use blueprint_editor::{
    BehaviorAttachment, BehaviorSource, BindingRequirement, DeclarationSource, LibraryHostKind,
    LibraryRequirements, PinType,
};
#[derive(Clone)]
pub struct EndpointDefinition {
    pub definition: BlueprintDefinition,
    pub source: DefinitionSourceKey,
    pub requirements: Option<LibraryRequirements<cell_project::ProjectDomainAssetReference>>,
    pub resources: BTreeMap<blueprint_editor::BindingId, cell_project::ProjectDomainAssetReference>,
    /// Only a concrete attachment has a binding site; library code has no Slot.
    pub binding_owner: Option<BindingOwner>,
}
pub(super) fn asset_for_reference(
    input: &FrozenRunInput,
    reference: FrozenResourceRef,
) -> Result<&FrozenRunAsset, String> {
    let key = FrozenAssetKey {
        asset: db::AssetId::from_raw(reference.resource),
        pinned: match reference.version {
            ResourceVersion::Published { revision } => {
                Some(db::AssetRevisionId::from_raw(revision))
            }
            _ => None,
        },
    };
    if let Some(asset) = input.assets.get(&key)
        && frozen_reference(input, key.asset, key.pinned)? == reference
    {
        return Ok(asset);
    }
    input
        .assets
        .iter()
        .find_map(|(key, asset)| {
            (frozen_reference(input, key.asset, key.pinned).ok() == Some(reference))
                .then_some(asset)
        })
        .ok_or_else(|| "精确冻结声明来源缺失".into())
}
fn resolve_attachment<R, L>(
    input: &FrozenRunInput,
    asset: &FrozenRunAsset,
    attachment: &BehaviorAttachment<R, L>,
    family: LibraryHostKind,
    resource: impl Fn(&R) -> cell_project::ProjectDomainAssetReference,
) -> Result<EndpointDefinition, String> {
    let mut resources: BTreeMap<_, _> = attachment
        .slot
        .resources
        .iter()
        .map(|(id, r)| (*id, resource(r)))
        .collect();
    let (definition, source, requirements) = match &attachment.source {
        BehaviorSource::Inline { definition } => (
            (**definition).clone(),
            DefinitionSourceKey {
                resource: frozen_reference(input, asset.key.asset, asset.key.pinned)?,
                definition: definition.id,
            },
            None,
        ),
        BehaviorSource::Shared {
            resource: reference,
            definition,
        } => {
            let reference = resource(reference);
            let frozen = frozen_reference(input, reference.asset, reference.pinned_revision)?;
            if frozen.kind != ResourceKind::BlueprintLibrary {
                return Err("共享行为代码必须来自真正蓝图库".into());
            }
            let library = blueprint_editor::library_document::decode_library(
                &asset_for_reference(input, frozen)?.bytes,
            )
            .map_err(|e| e.to_string())?;
            if library.definition.id != *definition {
                return Err("共享定义身份已经失效".into());
            }
            if library.requirements.host_kind != family
                && library.requirements.host_kind != LibraryHostKind::Utility
            {
                return Err("蓝图库宿主合同与实际端点不匹配".into());
            }
            for (id, requirement) in &library.requirements.bindings {
                if let BindingRequirement::Resource {
                    default: Some(default),
                    ..
                } = requirement
                {
                    resources.entry(*id).or_insert_with(|| default.clone());
                }
            }
            let source = DefinitionSourceKey {
                resource: frozen,
                definition: *definition,
            };
            (library.definition, source, Some(library.requirements))
        }
    };
    attachment
        .validate_resolved(&definition, Default::default())
        .map_err(|e| e.to_string())?;
    Ok(EndpointDefinition {
        definition,
        source,
        requirements,
        resources,
        binding_owner: Some(BindingOwner {
            project: input.project.into_raw(),
            asset: asset.key.asset.into_raw(),
            slot: attachment.slot_id,
        }),
    })
}
pub fn read(
    input: &FrozenRunInput,
    asset: &FrozenRunAsset,
) -> Result<Option<EndpointDefinition>, String> {
    Ok(match &asset.kind {
        AssetKind::Blueprint => {
            let doc = blueprint_editor::decode_program(&asset.bytes).map_err(|e| e.to_string())?;
            Some(resolve_attachment(
                input,
                asset,
                &doc.attachment,
                LibraryHostKind::Blueprint,
                Clone::clone,
            )?)
        }
        AssetKind::Custom(kind) if kind == "blueprint_library" => {
            let doc = blueprint_editor::library_document::decode_library(&asset.bytes)
                .map_err(|e| e.to_string())?;
            let source = DefinitionSourceKey {
                resource: frozen_reference(input, asset.key.asset, asset.key.pinned)?,
                definition: doc.definition.id,
            };
            let resources = doc
                .requirements
                .bindings
                .iter()
                .filter_map(|(id, r)| {
                    if let BindingRequirement::Resource {
                        default: Some(resource),
                        ..
                    } = r
                    {
                        Some((*id, resource.clone()))
                    } else {
                        None
                    }
                })
                .collect();
            Some(EndpointDefinition {
                definition: doc.definition,
                source,
                requirements: Some(doc.requirements),
                resources,
                binding_owner: None,
            })
        }
        AssetKind::Custom(kind) if kind == "ui" => {
            let doc = ui_editor::UiProjectAdapter::new()
                .decode_layout(&asset.bytes)
                .map_err(|e| e.to_string())?;
            doc.attachment
                .as_ref()
                .map(|a| resolve_attachment(input, asset, a, LibraryHostKind::Ui, Clone::clone))
                .transpose()?
        }
        AssetKind::Scene | AssetKind::Prefab => {
            let prefab = asset.kind == AssetKind::Prefab;
            let doc = if prefab {
                scene_editor::PrefabProjectAdapter::new()
                    .decode(&asset.bytes)
                    .map_err(|e| e.to_string())?
                    .scene
            } else {
                scene_editor::SceneProjectAdapter::new()
                    .decode(&asset.bytes)
                    .map_err(|e| e.to_string())?
            };
            let reference = |r: &cell_3d::document::SceneBehaviorResource| {
                cell_project::ProjectDomainAssetReference {
                    asset: r.asset,
                    pinned_revision: r.revision,
                    expected_kind: Some(r.kind.clone()),
                }
            };
            if let Some(a) = &doc.attachment {
                Some(resolve_attachment(
                    input,
                    asset,
                    a,
                    if prefab {
                        LibraryHostKind::Prefab
                    } else {
                        LibraryHostKind::Scene
                    },
                    reference,
                )?)
            } else {
                None
            }
        }
        kind if matches!(kind, AssetKind::Effect)
            || matches!(kind, AssetKind::Custom(name) if name == "cell.effect") =>
        {
            let doc = scene_editor::EffectAdapter::new()
                .decode(&asset.bytes)
                .map_err(|e| e.to_string())?;
            let cell_3d::asset::AssetData::Effect(effect) = &doc.data else {
                return Err("期望 cell.effect 描述文档".into());
            };
            let reference = |r: &cell_3d::effects::EffectBehaviorResource| {
                cell_project::ProjectDomainAssetReference {
                    asset: r.asset,
                    pinned_revision: r.revision,
                    expected_kind: Some(r.kind.clone()),
                }
            };
            effect
                .attachment
                .as_ref()
                .map(|a| resolve_attachment(input, asset, a, LibraryHostKind::Effect, reference))
                .transpose()?
        }
        _ => None,
    })
}
fn declaration_source(source: DefinitionSourceKey) -> DeclarationSource {
    DeclarationSource {
        project: source.resource.project,
        asset: source.resource.resource,
        definition: source.definition,
        pinned_revision: match source.resource.version {
            ResourceVersion::Published { revision } => Some(revision),
            _ => None,
        },
    }
}
pub fn signature(
    input: &FrozenRunInput,
    catalog: &[blueprint_editor::LibraryCatalogEntry],
    endpoint: FrozenResourceRef,
    qualified: blueprint_editor::QualifiedInterface,
    depth: usize,
) -> Result<CompiledPublicSignature, String> {
    let mut resolved = port_signature(input, catalog, endpoint, qualified, depth)?;
    let contexts = import_context_sources(input, catalog, endpoint)?;
    for (id, source) in contexts {
        if resolved
            .type_sources
            .insert(id, source)
            .is_some_and(|prior| prior != source)
        {
            return Err("Ambiguous imported type context source".into());
        }
    }
    Ok(resolved)
}
/// Resolve nominal port types separately from the complete lexical import closure.
/// Scalar self/resource cycles must not turn into recursive signature calls.
fn port_signature(
    input: &FrozenRunInput,
    catalog: &[blueprint_editor::LibraryCatalogEntry],
    endpoint: FrozenResourceRef,
    qualified: blueprint_editor::QualifiedInterface,
    depth: usize,
) -> Result<CompiledPublicSignature, String> {
    if depth > 64 {
        return Err("类型来源解析深度超出预算".into());
    }
    if qualified.project != input.project.into_raw() || qualified.owner_asset != endpoint.resource {
        return Err("公开端点完整身份不匹配".into());
    }
    let record = read(input, asset_for_reference(input, endpoint)?)?.ok_or("公开端点没有定义")?;
    if record.definition.id != qualified.definition {
        return Err("公开定义身份不匹配".into());
    }
    let raw = blueprint_editor::public_interface_signature_with_source(
        &record.definition,
        qualified,
        declaration_source(record.source),
    )
    .map_err(|e| e.to_string())?;
    let mut types = BTreeMap::new();
    let mut type_sources = BTreeMap::new();
    for pin in raw.inputs.iter().chain(&raw.outputs) {
        if let PinType::ImportedType { import, .. } | PinType::ImportedLibraryType { import, .. } =
            pin.data_type
        {
            if types.contains_key(&import) {
                continue;
            }
            let declaration = record
                .definition
                .imports
                .iter()
                .find(|i| i.id == import)
                .ok_or("类型导入缺失")?;
            let resolved = if let Some(resource) = record.resources.get(&declaration.binding) {
                let mut q = declaration.signature.qualified;
                q.owner_asset = resource.asset.into_raw();
                port_signature(
                    input,
                    catalog,
                    frozen_reference(input, resource.asset, resource.pinned_revision)?,
                    q,
                    depth + 1,
                )?
            } else {
                cache_contract(input, catalog, &declaration.signature, depth + 1, false)?
            };
            validate_cache(&declaration.signature, &resolved)?;
            type_sources.insert(import, resolved.definition_source);
            for (context, source) in &resolved.type_sources {
                if let Some(old) = type_sources.insert(*context, *source)
                    && old != *source
                {
                    return Err("Ambiguous imported type context source".into());
                }
            }
            types.insert(import, resolved);
        }
    }
    let mut library_type_sources = BTreeMap::new();
    for retained in &raw.required_library_types {
        let (source, _) =
            blueprint_editor::function_library::resolve_library_type_source(retained, catalog)?;
        if library_type_sources
            .insert(retained.id, source.clone())
            .is_some_and(|old| old != source)
        {
            return Err("公开库类型来源身份冲突".into());
        }
    }
    let context = blueprint_editor::typed_compiler::ResolvedTypeContext {
        definition: record.source,
        public_imports: &types,
        library_imports: &library_type_sources,
    };
    let ports = |ports: &[blueprint_editor::PortDeclaration]| -> Result<Vec<EntryPort>, String> {
        ports
            .iter()
            .map(|p| {
                Ok(EntryPort {
                    id: p.id,
                    name: p.name.clone(),
                    ty: blueprint_editor::typed_compiler::resolve_author_type_with_context(
                        &context,
                        p.data_type,
                    )
                    .map_err(|e| e.to_string())?,
                })
            })
            .collect()
    };
    Ok(CompiledPublicSignature {
        definition_source: record.source,
        inputs: ports(&raw.inputs)?,
        outputs: ports(&raw.outputs)?,
        declaration: raw,
        type_sources,
        library_type_sources,
    })
}
fn import_context_sources(
    input: &FrozenRunInput,
    catalog: &[blueprint_editor::LibraryCatalogEntry],
    endpoint: FrozenResourceRef,
) -> Result<BTreeMap<blueprint_editor::ImportId, DefinitionSourceKey>, String> {
    use std::collections::VecDeque;
    let endpoint_limit = input.assets.len();
    let context_limit = input.payload_bytes_limit
        / (std::mem::size_of::<(blueprint_editor::ImportId, DefinitionSourceKey)>().max(1) as u64);
    let mut queue = VecDeque::from([endpoint]);
    let mut queued = std::collections::BTreeSet::from([endpoint]);
    let mut visited = std::collections::BTreeSet::new();
    let mut sources = BTreeMap::new();
    while let Some(endpoint) = queue.pop_front() {
        let record =
            read(input, asset_for_reference(input, endpoint)?)?.ok_or("公开端点没有定义")?;
        // Distinct host endpoints may use one Library with different resource bindings.
        if !visited.insert((endpoint, record.source)) {
            continue;
        }
        if visited.len() > endpoint_limit {
            return Err("导入上下文端点闭包超出冻结资源预算".into());
        }
        let mut imports = BTreeMap::new();
        for declaration in &record.definition.imports {
            let (next, qualified) =
                if let Some(reference) = record.resources.get(&declaration.binding) {
                    let next = frozen_reference(input, reference.asset, reference.pinned_revision)?;
                    let mut qualified = declaration.signature.qualified;
                    qualified.owner_asset = next.resource;
                    (next, qualified)
                } else {
                    cache_endpoint(input, &declaration.signature)?
                };
            let actual = port_signature(input, catalog, next, qualified, 0)?;
            let original = cache_contract(input, catalog, &declaration.signature, 0, false)?;
            if blueprint_editor::normalize_compiled_signature(&actual).map_err(|e| e.to_string())?
                != blueprint_editor::normalize_compiled_signature(&original)
                    .map_err(|e| e.to_string())?
            {
                return Err("不同端点没有同一精确蓝图库合同".into());
            }
            imports.insert(declaration.id, actual);
            if queued.insert(next) {
                if queued.len() > endpoint_limit {
                    return Err("导入上下文端点闭包超出冻结资源预算".into());
                }
                queue.push_back(next);
            }
        }
        let local =
            blueprint_editor::compiled_import_sources(&imports).map_err(|e| e.to_string())?;
        for (id, source) in local {
            if !sources.contains_key(&id) && (sources.len() as u64) >= context_limit {
                return Err("导入上下文来源超出冻结载荷预算".into());
            }
            if sources
                .insert(id, source)
                .is_some_and(|prior| prior != source)
            {
                return Err("Ambiguous imported type context source".into());
            }
        }
    }
    Ok(sources)
}
pub(super) fn validate_cache(
    cache: &blueprint_editor::PublicInterfaceSignature,
    resolved: &CompiledPublicSignature,
) -> Result<(), String> {
    let mut actual = resolved.declaration.clone();
    let source = cache
        .declaration_source
        .ok_or("公开接口缓存缺少完整声明来源")?;
    let actual_code_owner = actual.declaration_source;
    if source.pinned_revision.is_none()
        && let Some(actual_source) = &mut actual.declaration_source
    {
        actual_source.pinned_revision = None;
    }
    // A floating cache pins its code only when the run freezes. Normalize the
    // direct readonly import owner by that same verified identity; forwarding
    // owners belong to other declarations and keep their original pin policy.
    for retained in &mut actual.required_library_types {
        let Some(expected) = cache
            .required_library_types
            .iter()
            .find(|entry| entry.id == retained.id)
            .and_then(|entry| entry.reference_owner)
        else {
            continue;
        };
        if expected.pinned_revision.is_none()
            && let (Some(owner), Some(actual_owner)) =
                (retained.reference_owner.as_mut(), actual_code_owner)
            && owner.project == actual_owner.project
            && owner.asset == actual_owner.asset
            && owner.definition == actual_owner.definition
            && owner.project == expected.project
            && owner.asset == expected.asset
            && owner.definition == expected.definition
        {
            owner.pinned_revision = None;
        }
    }
    if actual.declaration_source != Some(source)
        || cache.qualified.project != source.project
        || cache.qualified.definition != source.definition
    {
        return Err("声明来源合同不匹配".into());
    }
    actual.qualified.owner_asset = cache.qualified.owner_asset;
    if *cache != actual {
        return Err("公开接口缓存与真实授权声明不匹配".into());
    }
    Ok(())
}
fn contract_for_cache(
    input: &FrozenRunInput,
    catalog: &[blueprint_editor::LibraryCatalogEntry],
    cache: &blueprint_editor::PublicInterfaceSignature,
    depth: usize,
) -> Result<CompiledPublicSignature, String> {
    cache_contract(input, catalog, cache, depth, true)
}
fn cache_endpoint(
    input: &FrozenRunInput,
    cache: &blueprint_editor::PublicInterfaceSignature,
) -> Result<(FrozenResourceRef, blueprint_editor::QualifiedInterface), String> {
    let source = cache
        .declaration_source
        .ok_or("公开接口缓存缺少完整声明来源")?;
    let asset = db::AssetId::from_raw(source.asset);
    let pin = source.pinned_revision.map(db::AssetRevisionId::from_raw);
    let resource = frozen_reference(input, asset, pin)?;
    let mut qualified = cache.qualified;
    qualified.owner_asset = asset.into_raw();
    Ok((resource, qualified))
}
fn cache_contract(
    input: &FrozenRunInput,
    catalog: &[blueprint_editor::LibraryCatalogEntry],
    cache: &blueprint_editor::PublicInterfaceSignature,
    depth: usize,
    full_context: bool,
) -> Result<CompiledPublicSignature, String> {
    let (resource, qualified) = cache_endpoint(input, cache)?;
    let result = if full_context {
        signature(input, catalog, resource, qualified, depth)?
    } else {
        port_signature(input, catalog, resource, qualified, depth)?
    };
    validate_cache(cache, &result)?;
    Ok(result)
}
pub fn frozen_types(input: &FrozenRunInput) -> Result<TypeTable, String> {
    let mut table = TypeTable::new();
    for asset in input.assets.values() {
        if let Some(record) = read(input, asset)? {
            for (key, value) in blueprint_editor::typed_compiler::compile_type_table(
                record.source,
                &record.definition.types,
            )
            .map_err(|e| e.to_string())?
            {
                if let Some(old) = table.insert(key, value.clone())
                    && old != value
                {
                    return Err("同一冻结类型来源出现冲突声明".into());
                }
            }
        }
    }
    Ok(table)
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CodeKey {
    source: DefinitionSourceKey,
    module: String,
    imports: db::BlobId,
}

pub struct AttachmentCompileContext<'a> {
    pub input: &'a FrozenRunInput,
    pub specs: &'a [HostOperationSpec],
    pub library_catalog: &'a [blueprint_editor::LibraryCatalogEntry],
    pub table: &'a TypeTable,
    pub cache: &'a mut BTreeMap<CodeKey, Arc<CompiledProgram>>,
    pub trial: Option<(
        blueprint_editor::GraphId,
        Option<blueprint_editor::NodeId>,
        bool,
    )>,
}

pub fn compile_attachment<R, L>(
    context: AttachmentCompileContext<'_>,
    asset: &FrozenRunAsset,
    attachment: &BehaviorAttachment<R, L>,
    family: LibraryHostKind,
    module: CompileModuleKind,
    resource: impl Fn(&R) -> cell_project::ProjectDomainAssetReference,
    local: impl Fn(&L) -> Result<(ObjectKind, cell_id::CellId), String>,
) -> Result<(Arc<CompiledProgram>, InstanceBindingPlan), String> {
    let AttachmentCompileContext {
        input,
        specs,
        library_catalog,
        table,
        cache,
        trial,
    } = context;
    let mut record = resolve_attachment(input, asset, attachment, family, resource)?;
    if let Some((graph, selected, interactive)) = trial {
        let select = if interactive {
            blueprint_editor::program_compiler::graph_run_definition
        } else {
            blueprint_editor::program_compiler::trial_definition
        };
        record.definition = select(&record.definition, graph, selected).map_err(|error| {
            format!(
                "{}：{}",
                asset.path.as_str(),
                error.describe(&record.definition)
            )
        })?;
    }
    let binding_owner = BindingOwner {
        project: input.project.into_raw(),
        asset: asset.key.asset.into_raw(),
        slot: attachment.slot_id,
    };
    let endpoint_source = frozen_reference(input, asset.key.asset, asset.key.pinned)?;
    let mut bindings = BTreeMap::new();
    for (id, r) in &record.resources {
        let frozen = frozen_reference(input, r.asset, r.pinned_revision)?;
        if r.expected_kind
            .as_ref()
            .is_some_and(|k| resource_kind(k).ok() != Some(frozen.kind))
        {
            return Err("实际资源绑定类别不匹配".into());
        }
        bindings.insert(*id, ResolvedBinding::Resource(frozen));
    }
    for (id, l) in &attachment.slot.targets {
        let (kind, object) = local(l)?;
        bindings.insert(
            *id,
            ResolvedBinding::Local(OwnerLocalSource {
                owner: binding_owner,
                kind,
                object,
            }),
        );
    }
    let mut required = BTreeMap::new();
    for declaration in &record.definition.bindings {
        let requirement = if let Some(requirements) = &record.requirements {
            match requirements
                .bindings
                .get(&declaration.id)
                .ok_or("缺少抽象绑定合同")?
            {
                BindingRequirement::Local { object_kind } => CompiledBindingRequirement::Local {
                    object_kind: *object_kind,
                },
                BindingRequirement::Resource { resource_kind, .. } => {
                    CompiledBindingRequirement::Resource {
                        resource_kind: *resource_kind,
                    }
                }
            }
        } else {
            match bindings.get(&declaration.id).ok_or_else(|| {
                format!(
                    "资源 {} 的运行绑定“{}”未完成（{}）；请撤销控件删除或重新绑定后再测试",
                    asset.path.as_str(),
                    declaration.name,
                    declaration.id
                )
            })? {
                ResolvedBinding::Local(l) => CompiledBindingRequirement::Local {
                    object_kind: l.kind,
                },
                ResolvedBinding::Resource(r) => CompiledBindingRequirement::Resource {
                    resource_kind: r.kind,
                },
            }
        };
        match (&requirement, bindings.get(&declaration.id)) {
            (
                CompiledBindingRequirement::Local { object_kind },
                Some(ResolvedBinding::Local(l)),
            ) if *object_kind == l.kind => {}
            (
                CompiledBindingRequirement::Resource { resource_kind },
                Some(ResolvedBinding::Resource(r)),
            ) if *resource_kind == r.kind => {}
            _ => return Err("实例绑定与蓝图库抽象类别不匹配".into()),
        };
        required.insert(declaration.id, requirement);
    }
    let mut imports = BTreeMap::new();
    let mut resolved_imports = BTreeMap::new();
    for import in &record.definition.imports {
        let Some(ResolvedBinding::Resource(endpoint)) = bindings.get(&import.binding) else {
            return Err("公开导入需要实际资源绑定".into());
        };
        let mut qualified = import.signature.qualified;
        qualified.owner_asset = endpoint.resource;
        let resolved = signature(input, library_catalog, *endpoint, qualified, 0)?;
        let endpoint_binding_owner = read(input, asset_for_reference(input, *endpoint)?)?
            .and_then(|record| record.binding_owner)
            .ok_or("公开导入端点缺少行为 Slot 身份，请检查目标资源的当前行为声明")?;
        // A redirected endpoint must prove the same exact code source and ABI;
        // the cached concrete endpoint remains untouched in the author image.
        let original = contract_for_cache(input, library_catalog, &import.signature, 0)?;
        let normalized =
            blueprint_editor::normalize_compiled_signature(&resolved).map_err(|e| e.to_string())?;
        if normalized
            != blueprint_editor::normalize_compiled_signature(&original)
                .map_err(|e| e.to_string())?
        {
            return Err("不同端点没有同一精确蓝图库合同".into());
        }
        imports.insert(import.id, normalized.clone());
        resolved_imports.insert(
            import.id,
            ResolvedPublicImport {
                endpoint_source: *endpoint,
                definition_source: resolved.definition_source,
                qualified,
                signature: normalized,
                binding_owner: endpoint_binding_owner,
            },
        );
    }
    let module = if record
        .requirements
        .as_ref()
        .is_some_and(|r| r.host_kind == LibraryHostKind::Utility)
    {
        CompileModuleKind::Utility
    } else {
        module
    };
    let codekey = CodeKey {
        source: record.source,
        module: format!("{module:?}:{trial:?}"),
        imports: db::BlobId::for_bytes(format!("{imports:?}").as_bytes()),
    };
    let program = if let Some(program) = cache.get(&codekey) {
        program.clone()
    } else {
        let owner = SourceOwner {
            project: record.source.resource.project,
            resource: record.source.resource.resource,
            definition: record.source.definition,
        };
        let compiled = Arc::new(
            blueprint_editor::compile_definition_with_types(
                blueprint_editor::CompileDefinitionInput {
                    owner,
                    source: record.source,
                    definition: &record.definition,
                    required_bindings: &required,
                    host_specs: specs,
                    library_catalog,
                    imports: &imports,
                    module,
                },
                table,
            )
            .map_err(|error| {
                format!(
                    "{}：{}",
                    asset.path.as_str(),
                    error.describe(&record.definition)
                )
            })?,
        );
        cache.insert(codekey, compiled.clone());
        compiled
    };
    let mut initial_values = BTreeMap::new();
    let mut variable_bindings = program.variable_bindings.clone();
    for (id, value) in &attachment.slot.initial_values {
        let variable = record
            .definition
            .variables
            .iter()
            .find(|v| v.id == *id)
            .ok_or("初始变量已经失效")?;
        if let blueprint_editor::AuthorValue::Binding(binding) = value {
            if !bindings.contains_key(binding) {
                return Err("初始变量绑定未完成".into());
            }
            variable_bindings.insert(*id, *binding);
            initial_values.insert(*id, blueprint::Value::None);
        } else {
            variable_bindings.remove(id);
            initial_values.insert(
                *id,
                blueprint_editor::typed_compiler::compile_author_value_with_context(
                    &record.definition,
                    &blueprint_editor::typed_compiler::ResolvedTypeContext {
                        definition: record.source,
                        public_imports: &imports,
                        library_imports: &program.library_type_sources,
                    },
                    &program.types,
                    value,
                    variable.data_type,
                )
                .map_err(|e| e.to_string())?,
            );
        }
    }
    Ok((
        program,
        InstanceBindingPlan {
            binding_owner,
            endpoint_source,
            definition_source: record.source,
            bindings,
            initial_values,
            imports: resolved_imports,
            variable_bindings,
        },
    ))
}
