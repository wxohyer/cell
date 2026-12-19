//! Release loading and identity checks. No author session or compiler is linked.
use blueprint::{
    CompiledProgram, DefinitionSourceKey, FrozenResourceRef, InstanceBindingPlan, ResourceKind,
    ResourceVersion,
};
use blueprint_program_codec::{self as program_codec, ProgramCodecLimits};
use cell_release::{
    Manifest, RangeSource, ReaderLimits, ReleaseReader, ResourceKey, ResourceRecord,
};
use cell_storage::{ByteRange, OperationContext};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
    sync::{Arc, Mutex},
};

pub struct FileRangeSource {
    file: Mutex<File>,
    length: u64,
}
impl FileRangeSource {
    pub fn open(path: &Path) -> Result<Self, String> {
        let file =
            File::open(path).map_err(|e| format!("无法打开发布文件 {}：{e}", path.display()))?;
        let length = file.metadata().map_err(|e| e.to_string())?.len();
        Ok(Self {
            file: Mutex::new(file),
            length,
        })
    }
}
impl RangeSource for FileRangeSource {
    fn length(&self) -> cell_release::Result<u64> {
        Ok(self.length)
    }
    fn read_range(
        &self,
        range: ByteRange,
        context: &OperationContext,
    ) -> cell_release::Result<Vec<u8>> {
        context.check(range.length)?;
        let end = range
            .offset
            .checked_add(range.length)
            .filter(|end| *end <= self.length)
            .ok_or_else(|| {
                cell_release::ReleaseError::InvalidStructure(
                    "file range outside pinned package".into(),
                )
            })?;
        let length = usize::try_from(end - range.offset)
            .map_err(|_| cell_release::ReleaseError::BudgetExceeded("file range length".into()))?;
        let mut file = self.file.lock().map_err(|_| {
            cell_release::ReleaseError::InvalidStructure("poisoned release file source".into())
        })?;
        file.seek(SeekFrom::Start(range.offset))?;
        let mut bytes = vec![0; length];
        file.read_exact(&mut bytes)?;
        context.check(0)?;
        Ok(bytes)
    }
}
#[derive(Clone)]
pub enum LoadedDomain {
    Blueprint(Arc<CompiledProgram>),
    SourceMarker(Vec<DefinitionSourceKey>),
    Ui(cell_ui::runtime::UiRuntimeData<ResourceKey>),
    Scene(cell_3d::runtime::scene_data::SceneRuntimeData),
    Prefab(cell_3d::runtime::scene_data::PrefabRuntimeData),
    Asset,
    RawSource(cell_resources::runtime_source::RawRuntimeSource),
    FunctionPackage(Arc<cell_blueprint_function_wasm::package::ValidatedPackage>),
}
#[derive(Clone)]
pub struct LoadedBehavior {
    pub program: Arc<CompiledProgram>,
    pub plan: InstanceBindingPlan,
}
#[derive(Clone)]
pub struct LoadedResource {
    pub record: ResourceRecord,
    pub source: Option<FrozenResourceRef>,
    pub descriptor: Arc<[u8]>,
    pub domain: LoadedDomain,
    pub behavior: Option<LoadedBehavior>,
    pub payloads: BTreeMap<db::BlobId, Arc<[u8]>>,
    pub raw_source: Option<Arc<[u8]>>,
}
mod load_budget;
use load_budget::LoadAdmission;
pub use load_budget::LoadLimits;
pub struct LoadedPackage<S> {
    pub(crate) admission: Arc<LoadAdmission>,
    pub reader: Arc<ReleaseReader<S>>,
    pub manifest: Manifest,
    pub profile: String,
    pub resources: BTreeMap<ResourceKey, LoadedResource>,
    pub constructor_overrides: BTreeMap<
        (ResourceKey, cell_ui::UiInstanceId),
        BTreeMap<blueprint_definition::VariableId, blueprint::Value>,
    >,
}
pub fn resource_kind(kind: &str) -> Result<ResourceKind, String> {
    Ok(match kind {
        "blueprint" => ResourceKind::Blueprint,
        "blueprint_library" => ResourceKind::BlueprintLibrary,
        "ui" => ResourceKind::Ui,
        "scene" => ResourceKind::Scene,
        "prefab" => ResourceKind::Prefab,
        "model" => ResourceKind::Model,
        "material" => ResourceKind::Material,
        "texture" => ResourceKind::Texture,
        "animation" => ResourceKind::Animation,
        "audio" => ResourceKind::Audio,
        "cell.effect" => ResourceKind::Effect,
        "gaussian-splat" => ResourceKind::Gaussian,
        // These source kinds carry no Blueprint resource binding category.
        _ => return Err(format!("不支持的发布资源类型：{kind}")),
    })
}
pub fn frozen_resource(record: &ResourceRecord) -> Result<FrozenResourceRef, String> {
    Ok(FrozenResourceRef {
        project: record.key.source_project.into_raw(),
        resource: record.key.asset.into_raw(),
        kind: resource_kind(&record.kind)?,
        version: ResourceVersion::Published {
            revision: record.key.revision.into_raw(),
        },
    })
}
fn source_key(source: FrozenResourceRef) -> Result<ResourceKey, String> {
    let ResourceVersion::Published { revision } = source.version else {
        return Err("发布输入含未保存作者来源".into());
    };
    Ok(ResourceKey {
        source_project: db::ProjectId::from_raw(source.project),
        asset: db::AssetId::from_raw(source.resource),
        revision: db::AssetRevisionId::from_raw(revision),
    })
}
pub fn open_file(
    path: &Path,
    profile: &str,
    capabilities: &BTreeSet<String>,
) -> Result<LoadedPackage<FileRangeSource>, String> {
    open_file_with_context(path, profile, capabilities, OperationContext::default())
}
pub fn open_file_with_context(
    path: &Path,
    profile: &str,
    capabilities: &BTreeSet<String>,
    context: OperationContext,
) -> Result<LoadedPackage<FileRangeSource>, String> {
    context.check(0).map_err(|e| e.to_string())?;
    let source = FileRangeSource::open(path)?;
    let length = source.length;
    let reader = ReleaseReader::open(source, 0, length, ReaderLimits::default(), &context)
        .map_err(|e| e.to_string())?;
    load_with_context(reader, profile, capabilities, context)
}
pub fn load<S: RangeSource>(
    reader: ReleaseReader<S>,
    profile: &str,
    capabilities: &BTreeSet<String>,
) -> Result<LoadedPackage<S>, String> {
    load_with_context(reader, profile, capabilities, OperationContext::default())
}
pub fn load_with_context<S: RangeSource>(
    reader: ReleaseReader<S>,
    profile: &str,
    capabilities: &BTreeSet<String>,
    context: OperationContext,
) -> Result<LoadedPackage<S>, String> {
    load_with_limits(
        reader,
        profile,
        capabilities,
        context,
        LoadLimits::default(),
    )
}
pub fn load_with_limits<S: RangeSource>(
    reader: ReleaseReader<S>,
    profile: &str,
    capabilities: &BTreeSet<String>,
    context: OperationContext,
    limits: LoadLimits,
) -> Result<LoadedPackage<S>, String> {
    context.check(0).map_err(|e| e.to_string())?;
    validate_project_identity(&reader.index().manifest)?;
    let selected = select_profile(&reader.index().manifest, profile, capabilities)?;
    let admission = LoadAdmission::reserve(
        &reader.index().manifest,
        reader.index().header.manifest_length,
        &selected,
        capabilities,
        limits,
    )?;
    let manifest = reader.index().manifest.clone();
    let selected_profile = select_profile(&manifest, profile, capabilities)?;
    let profile = selected_profile.as_str();
    manifest
        .require_profile(profile, capabilities)
        .map_err(|e| e.to_string())?;
    if manifest.runtime_contract.program_abi != program_codec::PROGRAM_ABI {
        return Err("不支持的项目运行 ABI".into());
    }
    for codec in &manifest.runtime_contract.required_domain_codecs {
        if codec.version != 1 || !supported_codec(&codec.id) {
            return Err(format!(
                "不支持必需领域codec：{} v{}",
                codec.id, codec.version
            ));
        }
    }
    let limits = ProgramCodecLimits::default();
    let mut effect_audio = BTreeSet::new();
    let mut resources = BTreeMap::new();
    let mut programs = BTreeMap::<String, Arc<CompiledProgram>>::new();
    for record in &manifest.resources {
        context.check(0).map_err(|e| e.to_string())?;
        if record.domain_codec.version != 1 {
            return Err(format!("不支持的领域格式版本：{}", record.domain_codec.id));
        }
        let source = if matches!(
            record.kind.as_str(),
            "font" | "image" | "binary" | "blueprint_function_package"
        ) {
            None
        } else {
            Some(frozen_resource(record)?)
        };
        let chunk = reader
            .read_chunk(&record.runtime_descriptor_chunk, &context)
            .map_err(|e| e.to_string())?;
        let bytes: Arc<[u8]> = Arc::from(&*chunk);
        let domain = match record.domain_codec.id.as_str() {
            program_codec::PROGRAM_SCHEMA_ID => {
                if record.kind != "blueprint" {
                    return Err("程序 descriptor 与资源类型不一致".into());
                }
                let program = decode_program_chunk(
                    &reader,
                    &record.runtime_descriptor_chunk,
                    &mut programs,
                    &context,
                    &admission,
                )?;
                LoadedDomain::Blueprint(program)
            }
            program_codec::SOURCE_SCHEMA_ID => {
                LoadedDomain::SourceMarker(program_codec::decode_source_metadata(
                    &bytes,
                    source.ok_or("来源marker不是可引用资源")?,
                    limits,
                )?)
            }
            "cell.ui_runtime" => {
                if record.kind != "ui" {
                    return Err("UI descriptor 类型不一致".into());
                }
                LoadedDomain::Ui(
                    cell_ui::runtime_codec::decode_runtime(
                        &bytes,
                        cell_ui::LayoutBudget::default(),
                    )
                    .map_err(|e| format!("{}: {}", e.field, e.reason))?,
                )
            }
            "cell.scene_runtime" => {
                if record.kind != "scene" {
                    return Err("场景 descriptor 类型不一致".into());
                }
                LoadedDomain::Scene(
                    cell_3d::runtime::scene_data::SceneRuntimeData::decode(
                        &bytes,
                        Default::default(),
                    )
                    .map_err(|e| e.to_string())?,
                )
            }
            "cell.prefab_runtime" => {
                if record.kind != "prefab" {
                    return Err("Prefab descriptor 类型不一致".into());
                }
                LoadedDomain::Prefab(
                    cell_3d::runtime::scene_data::PrefabRuntimeData::decode(
                        &bytes,
                        Default::default(),
                    )
                    .map_err(|e| e.to_string())?,
                )
            }
            "cell.blueprint_function_package" => {
                if record.kind != "blueprint_function_package" {
                    return Err("函数包descriptor类型不一致".into());
                }
                LoadedDomain::FunctionPackage(Arc::new(
                    cell_blueprint_function_wasm::package::read_zip(&bytes)
                        .map_err(|e| e.to_string())?,
                ))
            }
            cell_resources::runtime_source::RAW_RUNTIME_SOURCE_SCHEMA_ID => {
                let data = cell_resources::runtime_source::RawRuntimeSource::decode(
                    &bytes,
                    Default::default(),
                )
                .map_err(|e| e.to_string())?;
                if !media_kind_matches(&data.format, &record.kind) {
                    return Err("raw源format与资源类型不一致".into());
                }
                LoadedDomain::RawSource(data)
            }
            _ => {
                let document = cell_3d::asset::AssetDocument::decode(&bytes)
                    .map_err(|e| format!("未知或损坏的运行资源：{e}"))?;
                if document.schema_id != record.domain_codec.id
                    || document.kind() != asset_kind(&record.kind)
                {
                    return Err("资源实际 codec/类型与 Manifest 不一致".into());
                }
                if let cell_3d::asset::AssetData::Effect(effect) = &document.data {
                    for track in effect.sound_clips() {
                        let key = ResourceKey {
                            source_project: record.key.source_project,
                            asset: track.asset,
                            revision: track.revision.ok_or("特效音轨缺少确切版本")?,
                        };
                        if !record.dependencies.contains(&key) {
                            return Err("特效音轨缺少匹配的发行声音依赖".into());
                        }
                        effect_audio.insert(key);
                    }
                }
                LoadedDomain::Asset
            }
        };
        let behavior = if let Some(links) = &record.behavior {
            let program = decode_program_chunk(
                &reader,
                &links.program_chunk,
                &mut programs,
                &context,
                &admission,
            )?;
            if let LoadedDomain::Blueprint(descriptor) = &domain {
                let left = manifest
                    .chunks
                    .iter()
                    .find(|chunk| chunk.id == record.runtime_descriptor_chunk)
                    .ok_or("Blueprint descriptor块缺失")?;
                let right = manifest
                    .chunks
                    .iter()
                    .find(|chunk| chunk.id == links.program_chunk)
                    .ok_or("Blueprint行为程序块缺失")?;
                if !Arc::ptr_eq(descriptor, &program) && left.decoded_sha256 != right.decoded_sha256
                {
                    return Err("Blueprint descriptor与实际行为程序不同".into());
                }
            }
            let data = reader
                .read_chunk(&links.binding_plan_chunk, &context)
                .map_err(|e| e.to_string())?;
            let plan = program_codec::decode_binding_plan(&data, &program, limits)?;
            let expected = source.ok_or("辅助载荷不能拥有运行行为")?;
            if plan.endpoint_source != expected
                || plan.binding_owner.project != expected.project
                || plan.binding_owner.asset != expected.resource
            {
                return Err("行为绑定计划的宿主与 Manifest 资源不一致".into());
            }
            let marker = match &domain {
                LoadedDomain::Scene(data) => data.behavior,
                LoadedDomain::Prefab(data) => data.scene.behavior,
                _ => None,
            };
            if let Some(marker) = marker {
                if plan.binding_owner.slot != marker.slot_id
                    || plan.definition_source.definition != marker.definition
                {
                    return Err("场景行为 Slot/Definition 与发行绑定不一致".into());
                }
            }
            Some(LoadedBehavior { program, plan })
        } else {
            if matches!(&domain, LoadedDomain::Blueprint(_))
                || matches!(&domain,LoadedDomain::Scene(data) if data.behavior.is_some())
                || matches!(&domain,LoadedDomain::Prefab(data) if data.scene.behavior.is_some())
            {
                return Err("领域内容声明行为但 Manifest 缺少实例计划".into());
            }
            None
        };
        let mut payloads = BTreeMap::<db::BlobId, Arc<[u8]>>::new();
        let mut ordered_parts = Vec::<Arc<[u8]>>::new();
        if let Some(variant) = record
            .variants
            .iter()
            .filter(|v| {
                v.target_profile == profile && v.requires.iter().all(|r| capabilities.contains(r))
            })
            .min_by_key(|v| v.fallback_order)
        {
            for id in &variant.payload_chunks {
                let data = reader.read_chunk(id, &context).map_err(|e| e.to_string())?;
                let blob = db::BlobId::for_bytes(&data);
                let bytes = payloads
                    .entry(blob)
                    .or_insert_with(|| Arc::from(&*data))
                    .clone();
                ordered_parts.push(bytes);
            }
        } else if !record.variants.is_empty() {
            return Err(format!("资源没有适用的 {profile} 变体"));
        }
        let raw_source = if let LoadedDomain::RawSource(metadata) = &domain {
            let parts = ordered_parts.iter().map(AsRef::as_ref).collect::<Vec<_>>();
            Some(Arc::from(
                metadata
                    .assemble_parts(&parts, Default::default(), &context)
                    .map_err(|e| e.to_string())?,
            ))
        } else {
            None
        };
        if raw_source.is_some() {
            // assemble_parts already verified ordered parts and their whole-source hash.
            // Only the assembled immutable source is consumed after this point; the
            // conservative load credits still cover the construction overlap.
            payloads.clear();
            ordered_parts.clear();
        }
        if resources
            .insert(
                record.key.clone(),
                LoadedResource {
                    record: record.clone(),
                    source,
                    descriptor: bytes,
                    domain,
                    behavior,
                    payloads,
                    raw_source,
                },
            )
            .is_some()
        {
            return Err("发行资源重复完整身份".into());
        }
    }
    // The referenced source may follow its Effect in the manifest. Check the
    // assembled, integrity-verified bytes, not just a claimed kind or asset ID.
    for key in effect_audio {
        let audio = resources.get(&key).ok_or("特效音轨的发行资源缺失")?;
        if audio.record.kind != "audio"
            || audio
                .raw_source
                .as_ref()
                .is_none_or(|bytes| bytes.is_empty())
        {
            return Err("特效音轨没有可用的发行声音数据".into());
        }
    }
    let constructor_overrides = load_constructor_overrides(&reader, &resources, &context)?;
    let package = LoadedPackage {
        admission,
        reader: Arc::new(reader),
        manifest,
        profile: profile.into(),
        resources,
        constructor_overrides,
    };
    package.validate_cross_references(&context)?;
    Ok(package)
}
fn decode_program_chunk<S: RangeSource>(
    reader: &ReleaseReader<S>,
    id: &str,
    cache: &mut BTreeMap<String, Arc<CompiledProgram>>,
    context: &OperationContext,
    admission: &Arc<LoadAdmission>,
) -> Result<Arc<CompiledProgram>, String> {
    if let Some(program) = cache.get(id) {
        return Ok(program.clone());
    }
    let data = reader.read_chunk(id, context).map_err(|e| e.to_string())?;
    let candidate = program_codec::decode_program_candidate(&data, Default::default())?;
    let cost = candidate.cost().derived_credits;
    admission.add_program(cost)?;
    let program = candidate.into_program(cost)?;
    cache.insert(id.into(), program.clone());
    Ok(program)
}
impl<S: RangeSource> LoadedPackage<S> {
    fn validate_cross_references(&self, context: &OperationContext) -> Result<(), String> {
        let mut actual_hosts = BTreeSet::new();
        let mut checked_programs = BTreeSet::new();
        for resource in self.resources.values() {
            context.check(0).map_err(|e| e.to_string())?;
            if let LoadedDomain::Ui(data) = &resource.domain {
                if let Some(behavior) = &resource.behavior {
                    for slot in data
                        .public_slots
                        .values()
                        .filter(|slot| slot.cardinality == cell_ui::UiSlotCardinality::Single)
                    {
                        let default = data
                            .nodes
                            .get(&slot.target)
                            .and_then(|node| node.children.first())
                            .map(|link| link.child.into_raw())
                            .ok_or("Single公开Slot缺少默认节点")?;
                        if behavior.plan.bindings.values().any(|binding|matches!(binding,blueprint::ResolvedBinding::Local(local) if local.kind==blueprint::ObjectKind::UiWidget&&local.object==default)){return Err("可替换Single Slot默认节点不能被私有行为绑定".into());}
                    }
                }
                cell_ui::runtime_codec::validate_runtime_references(data, |key| {
                    let actual = self.resources.get(key).ok_or_else(|| {
                        cell_ui::runtime_codec::UiRuntimeCodecError::new(
                            "resource",
                            "运行UI依赖缺失",
                        )
                    })?;
                    if !matches!(actual.domain, LoadedDomain::Ui(_)) {
                        return Err(cell_ui::runtime_codec::UiRuntimeCodecError::new(
                            "resource",
                            "UI资源依赖类型错误",
                        ));
                    }
                    Ok(key.asset.into_raw())
                })
                .map_err(|e| format!("{}: {}", e.field, e.reason))?;
            }
            let spatial = match &resource.domain {
                LoadedDomain::Scene(scene) => Some(scene),
                LoadedDomain::Prefab(prefab) => Some(&prefab.scene),
                _ => None,
            };
            if let Some(scene) = spatial {
                let current = scene.current_version_map().map_err(|e| e.to_string())?;
                for component in &scene.components {
                    let cell_3d::document::SceneComponentKind::UiSurface(surface) = &component.kind
                    else {
                        continue;
                    };
                    let Some(source) = surface.source else {
                        continue;
                    };
                    let revision = source
                        .revision
                        .or_else(|| current.get(&source.asset).map(|version| version.revision))
                        .ok_or("UI 表面缺少确切版本")?;
                    let key = ResourceKey {
                        source_project: resource.record.key.source_project,
                        asset: source.asset,
                        revision,
                    };
                    if !resource.record.dependencies.contains(&key) {
                        return Err("UI 表面来源缺少显式发行依赖".into());
                    }
                    let Some(LoadedDomain::Ui(ui)) = self.resources.get(&key).map(|r| &r.domain)
                    else {
                        return Err("UI 表面来源缺失或类型不符".into());
                    };
                    if let Some(node) = surface.node
                        && !ui.nodes.contains_key(&node)
                    {
                        return Err(format!("UI 表面引用的节点 {node} 不在确切发行 UI 中"));
                    }
                }
            }
            if let Some(behavior) = &resource.behavior {
                // Shared programs have the same frozen package references. Check
                // them once during inspection too, before any execution policy.
                if checked_programs.insert(Arc::as_ptr(&behavior.program)) {
                    self.validate_external_calls(&behavior.program)?;
                }
                self.require_definition_source(behavior.plan.definition_source)?;
                let code = source_key(behavior.plan.definition_source.resource)?;
                if code != resource.record.key {
                    if behavior.plan.definition_source.resource.kind
                        != ResourceKind::BlueprintLibrary
                        || !resource.record.dependencies.contains(&code)
                    {
                        return Err("共享行为来源必须为显式依赖中的确切BlueprintLibrary".into());
                    }
                }
                for spec in &behavior.program.required_specs {
                    let bytes = program_codec::encode_host_contract(spec, Default::default())?;
                    actual_hosts.insert(cell_release::ContractRequirement {
                        id: program_codec::host_contract_key(spec.operation).into(),
                        version: spec.version,
                        sha256: db::BlobId::for_bytes(&bytes),
                    });
                }
                for key in behavior.program.types.keys() {
                    if let blueprint::TypeSource::Definition(source) = &key.source {
                        self.require_definition_source(*source)?;
                    }
                }
                for signature in behavior
                    .program
                    .public_signatures
                    .values()
                    .chain(behavior.program.import_signatures.values())
                {
                    self.require_definition_source(signature.definition_source)?;
                    for source in signature.type_sources.values() {
                        self.require_definition_source(*source)?;
                    }
                }
                for binding in behavior.plan.bindings.values() {
                    if let blueprint::ResolvedBinding::Resource(source) = binding {
                        let key = source_key(*source)?;
                        if self
                            .resources
                            .get(&key)
                            .is_none_or(|r| r.source != Some(*source))
                        {
                            return Err("行为绑定资源不在精确发行闭包".into());
                        }
                    }
                }
                for import in behavior.plan.imports.values() {
                    let key = source_key(import.endpoint_source)?;
                    if !self.resources.contains_key(&key) {
                        return Err("公开接口端点不在精确发行闭包".into());
                    }
                }
            }
        }
        if actual_hosts
            != self
                .manifest
                .runtime_contract
                .required_host_specs
                .iter()
                .cloned()
                .collect()
        {
            return Err("Manifest Host 合同集合与实际程序不同".into());
        }
        Ok(())
    }
    fn validate_external_calls(&self, program: &CompiledProgram) -> Result<(), String> {
        for call in &program.required_library_calls {
            let reference = call.reference();
            if !matches!(
                reference.implementation,
                cell_blueprint_function::ImplementationRef::Wasm { .. }
            ) {
                continue;
            }
            let source = call.package_source().ok_or("外部调用缺少精确函数包来源")?;
            let key = ResourceKey {
                source_project: db::ProjectId::from_raw(source.project),
                asset: db::AssetId::from_raw(source.asset),
                revision: db::AssetRevisionId::from_raw(source.revision),
            };
            let Some(LoadedDomain::FunctionPackage(archive)) =
                self.resources.get(&key).map(|r| &r.domain)
            else {
                return Err("外部调用的精确函数包不在发行闭包中".into());
            };
            if archive
                .callable_ref(&reference.identity.function_id)
                .as_ref()
                != Some(reference)
                || !archive
                    .library()
                    .functions
                    .iter()
                    .any(|spec| spec == call.spec())
            {
                return Err("外部调用与发行归档中的实现或合同不一致".into());
            }
        }
        Ok(())
    }
    fn require_definition_source(&self, source: DefinitionSourceKey) -> Result<(), String> {
        let key = source_key(source.resource)?;
        let record = self.resources.get(&key).ok_or("程序来源不在精确发行闭包")?;
        if record.source != Some(source.resource) {
            return Err("程序来源资源类型不一致".into());
        }
        if let LoadedDomain::SourceMarker(sources) = &record.domain {
            if !sources.contains(&source) {
                return Err("程序定义不在来源 marker 完整锚点中".into());
            }
        }
        Ok(())
    }
    pub fn verify_all(&self) -> Result<(), String> {
        self.reader
            .verify_all(&OperationContext::default())
            .map_err(|e| e.to_string())
    }
}

fn load_constructor_overrides<S: RangeSource>(
    reader: &ReleaseReader<S>,
    resources: &BTreeMap<ResourceKey, LoadedResource>,
    context: &OperationContext,
) -> Result<
    BTreeMap<
        (ResourceKey, cell_ui::UiInstanceId),
        BTreeMap<blueprint_definition::VariableId, blueprint::Value>,
    >,
    String,
> {
    let mut result = BTreeMap::new();
    for (key, parent) in resources {
        let LoadedDomain::Ui(data) = &parent.domain else {
            if !parent.record.constructor_bindings.is_empty() {
                return Err("非UI资源含UI构造计划".into());
            }
            continue;
        };
        let mut used = BTreeSet::new();
        for node in data.nodes.values() {
            let Some(mount) = &node.resource_instance else {
                continue;
            };
            if !mount.properties.is_empty() {
                return Err("发布UI仍含未编译的作者构造参数".into());
            }
            let target = resources
                .get(&mount.resource)
                .ok_or("UI构造目标不在精确发行闭包")?;
            let mut entries = parent
                .record
                .constructor_bindings
                .iter()
                .filter(|entry| entry.instance == mount.instance.into_raw());
            let entry = entries.next();
            if entries.next().is_some() {
                return Err("UI实例重复构造计划".into());
            }
            let overrides = if let Some(behavior) = &target.behavior {
                let entry = entry.ok_or("行为UI实例缺少已编译构造计划")?;
                if entry.target != mount.resource {
                    return Err("UI构造计划目标与实际实例不同".into());
                }
                used.insert(entry.instance);
                let bytes = reader
                    .read_chunk(&entry.binding_plan_chunk, context)
                    .map_err(|e| e.to_string())?;
                let plan = program_codec::decode_binding_plan(
                    &bytes,
                    &behavior.program,
                    Default::default(),
                )?;
                if plan.binding_owner != behavior.plan.binding_owner
                    || plan.endpoint_source != behavior.plan.endpoint_source
                    || plan.definition_source != behavior.plan.definition_source
                    || plan.bindings != behavior.plan.bindings
                    || plan.imports != behavior.plan.imports
                {
                    return Err("UI构造覆盖改变了原目标来源/绑定".into());
                }
                plan.initial_values
            } else {
                if entry.is_some() {
                    return Err("无行为UI目标含执行构造计划".into());
                }
                BTreeMap::new()
            };
            if result
                .insert((key.clone(), mount.instance), overrides)
                .is_some()
            {
                return Err("运行UI重复实例构造身份".into());
            }
        }
        if used.len() != parent.record.constructor_bindings.len() {
            return Err("UI存在未关联实例的构造计划".into());
        }
    }
    Ok(result)
}

pub fn asset_kind(kind: &str) -> db::AssetKind {
    match kind {
        "blueprint" => db::AssetKind::Blueprint,
        "scene" => db::AssetKind::Scene,
        "prefab" => db::AssetKind::Prefab,
        "effect" | "cell.effect" => db::AssetKind::Effect,
        "model" => db::AssetKind::Model,
        "material" => db::AssetKind::Material,
        "texture" => db::AssetKind::Texture,
        "animation" => db::AssetKind::Animation,
        "audio" => db::AssetKind::Audio,
        "font" => db::AssetKind::Font,
        "image" => db::AssetKind::Image,
        "binary" => db::AssetKind::Binary,
        other => db::AssetKind::Custom(other.into()),
    }
}
fn media_kind_matches(codec: &str, kind: &str) -> bool {
    matches!(
        (codec, kind),
        ("media.binary", "binary")
            | ("media.audio", "audio")
            | ("media.font", "font")
            | ("media.image", "image")
            | (
                "media.gaussian.splat" | "media.gaussian.ply" | "media.gaussian.ksplat",
                "gaussian-splat"
            )
    )
}
fn supported_codec(id: &str) -> bool {
    matches!(
        id,
        program_codec::PROGRAM_SCHEMA_ID
            | program_codec::BINDING_PLAN_SCHEMA_ID
            | program_codec::SOURCE_SCHEMA_ID
            | "cell.ui_runtime"
            | "cell.scene_runtime"
            | "cell.prefab_runtime"
            | "cell.model"
            | "cell.material"
            | "cell.texture"
            | "cell.animation"
            | "cell.effect"
            | "cell.blueprint_function_package"
            | cell_resources::runtime_source::RAW_RUNTIME_SOURCE_SCHEMA_ID
    )
}

#[cfg(test)]
pub(crate) mod tests;

/// Labels order equally compatible profiles; only actual capabilities/formats
/// determine eligibility. An explicit override still receives the same checks.
pub fn select_profile(
    manifest: &Manifest,
    requested: &str,
    capabilities: &BTreeSet<String>,
) -> Result<String, String> {
    let supported = |profile: &&cell_release::TargetProfile| {
        profile
            .required_capabilities
            .iter()
            .chain(&manifest.runtime_contract.required_capabilities)
            .all(|capability| {
                capability != cell_release::RESERVED_PATHTRACE_CAPABILITY
                    && capabilities.contains(capability)
            })
            && profile.resource_formats.iter().all(|format| {
                matches!(
                    format.as_str(),
                    "rgba8_unorm"
                        | "rgba16_float"
                        | "cell.model"
                        | "cell.material"
                        | "cell.texture"
                        | "cell.animation"
                        | "cell.effect"
                        | "media.audio"
                        | "media.font"
                        | "media.image"
                        | "media.binary"
                        | "media.gaussian.splat"
                        | "media.gaussian.ply"
                        | "media.gaussian.ksplat"
                )
            })
    };
    let mut candidates = manifest
        .target_profiles
        .iter()
        .filter(|profile| requested.is_empty() || profile.id == requested)
        .filter(supported)
        .collect::<Vec<_>>();
    let preference = |id: &str| match id {
        "native.raster" => 0,
        "native" => 1,
        "portable.raster" => 2,
        "web.raster" => 3,
        "web" => 4,
        _ => 5,
    };
    candidates.sort_by(|a, b| (preference(&a.id), &a.id).cmp(&(preference(&b.id), &b.id)));
    candidates
        .first()
        .map(|profile| profile.id.clone())
        .ok_or_else(|| {
            if requested.is_empty() {
                "发布项目没有与本机能力/资源格式兼容的目标".into()
            } else {
                format!("指定目标 {requested} 不存在或当前宿主不支持其能力/资源格式")
            }
        })
}

/// v1 Player has one project namespace; reject before projecting to asset+pin.
pub(crate) fn validate_project_identity(manifest: &Manifest) -> Result<(), String> {
    let project = manifest.application.id;
    let check = |key: &ResourceKey| {
        if key.source_project == project {
            Ok(())
        } else {
            Err("当前运行器不支持跨项目发行资源来源".to_string())
        }
    };
    check(&manifest.application.entry_resource)?;
    let mut projected = BTreeSet::new();
    for record in &manifest.resources {
        check(&record.key)?;
        if !projected.insert((record.key.asset, record.key.revision)) {
            return Err("发行资源投影后的身份重复".into());
        }
        for key in &record.dependencies {
            check(key)?;
        }
        for binding in &record.constructor_bindings {
            check(&binding.target)?;
        }
    }
    for key in &manifest.startup_set {
        check(key)?;
    }
    Ok(())
}
