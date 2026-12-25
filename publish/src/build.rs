//! Saved author closure to a real precompiled `.cellapp`, never a renamed author package.
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use blueprint_program_codec::{ProgramCodecLimits, ProgramEncodeContext};
use cell_blueprint_function::{ImplementationRef, LibraryTarget};
use cell_project::{ProjectRevision, ProjectSessionPort};
use cell_release::{
    Application, BehaviorRecord, ChunkCodec, ChunkInput, ChunkRole, ConstructorBindingRecord,
    ContractRequirement, DomainCodec, ExactFunctionImplementation, Manifest, ReaderLimits,
    ReleaseReader, ResourceKey, ResourceRecord, ResourceVariant, RuntimeContract, SliceSource,
    TargetProfile,
};
use cell_storage::OperationContext;
use db::{AssetKind, BlobId};
use serde::Serialize;

use crate::{
    PublishContracts,
    compile::{self, CompiledRunInput},
    input::{self, FrozenAssetKey, FrozenRunAsset, FrozenRunInput, RunInputLimits, RunReadPolicy},
};

#[path = "publication_source.rs"]
mod source;
pub use source::PublicationSourceEvidence;

pub const PUBLICATION_REPORT_SCHEMA: &str = "cell.runtime_publication_report";
pub const PUBLICATION_REPORT_VERSION: u32 = 1;

/// The composition root supplies the same actual UI schema used by its runtime.
/// This callback performs pure widget/CSS/Slot validation, never creates a Player.
pub type UiValidator<'a> =
    &'a dyn Fn(&cell_ui::runtime::UiRuntimeData<ResourceKey>) -> Result<(), String>;
pub struct PublishOptions<'a> {
    pub title: String,
    pub target_profile: String,
    pub target: LibraryTarget,
    pub host_specs: &'a [blueprint::HostOperationSpec],
    pub contracts: PublishContracts<'a>,
    pub validate_ui: UiValidator<'a>,
    pub limits: ReaderLimits,
}

pub struct RuntimePublication {
    pub cellapp: Vec<u8>,
    pub report: PublicationReport,
    /// Non-blocking semantic warnings computed from the frozen source.
    pub lints: Vec<crate::lint::SemanticLintIssue>,
    /// Original in-process source identity; never serialized into the report/package.
    pub source: PublicationSourceEvidence,
}
#[derive(Clone, Debug, Serialize)]
pub struct PublicationReport {
    pub schema_id: String,
    pub schema_version: u32,
    pub project: db::ProjectId,
    pub project_revision: u64,
    pub frozen_fingerprint: BlobId,
    pub compiler_fingerprint: BlobId,
    pub content_id: BlobId,
    pub target_profile: String,
    pub resources: usize,
    pub chunks: usize,
    pub cellapp_bytes: usize,
    pub creates_execution_approval: bool,
}
impl PublicationReport {
    pub fn json(&self) -> Result<Vec<u8>, String> {
        if self.schema_id != PUBLICATION_REPORT_SCHEMA
            || self.schema_version != PUBLICATION_REPORT_VERSION
        {
            return Err("invalid runtime publication report identity".into());
        }
        // Fixed-size scalar report, no author paths, documents, grants or cursors.
        serde_json::to_vec_pretty(self).map_err(|error| error.to_string())
    }
}
fn domain(id: impl Into<String>) -> DomainCodec {
    DomainCodec {
        id: id.into(),
        version: 1,
    }
}
fn exact_key(input: &FrozenRunInput, key: FrozenAssetKey) -> Result<ResourceKey, String> {
    let asset = input
        .assets
        .get(&key)
        .ok_or("release source absent from frozen closure")?;
    let revision = key
        .pinned
        .ok_or("runtime publication requires exact saved source")?;
    if asset.saved_revision != Some(revision) || asset.author_revision.is_some() || asset.dirty {
        return Err("runtime publication cannot contain unsaved author content".into());
    }
    let content = asset
        .blobs
        .get("content")
        .ok_or("saved source has no primary content descriptor")?;
    if content.hash != asset.fingerprint || content.bytes != asset.bytes.len() as u64 {
        return Err("saved source bytes differ from exact revision metadata".into());
    }
    Ok(ResourceKey {
        source_project: input.project,
        asset: key.asset,
        revision,
    })
}
fn resolve_reference(
    input: &FrozenRunInput,
    asset: db::AssetId,
    pin: Option<db::AssetRevisionId>,
) -> Result<FrozenAssetKey, String> {
    let key = pin
        .map(|revision| FrozenAssetKey {
            asset,
            pinned: Some(revision),
        })
        .or_else(|| input.floating.get(&asset).copied())
        .ok_or("release reference has no exact saved resolution")?;
    if !input.assets.contains_key(&key) {
        return Err("release reference is outside frozen closure".into());
    }
    Ok(key)
}
fn kind_name(kind: &AssetKind) -> Result<String, String> {
    Ok(match kind {
        AssetKind::Blueprint => "blueprint",
        AssetKind::Scene => "scene",
        AssetKind::Prefab => "prefab",
        AssetKind::Effect => "cell.effect",
        AssetKind::Model => "model",
        AssetKind::Material => "material",
        AssetKind::Texture => "texture",
        AssetKind::Animation => "animation",
        AssetKind::Audio => "audio",
        AssetKind::Font => "font",
        AssetKind::Image => "image",
        AssetKind::Binary => "binary",
        AssetKind::Custom(name) => return Ok(name.clone()),
        _ => return Err("unsupported published resource kind".into()),
    }
    .into())
}
fn digest(text: &str) -> Result<BlobId, String> {
    let hex = text
        .strip_prefix("sha256:")
        .ok_or("invalid exact function SHA-256")?;
    format!("blob:{hex}").parse()
}
fn codec_limits(limits: &ReaderLimits) -> ProgramCodecLimits {
    ProgramCodecLimits {
        bytes: limits.max_decoded_chunk_bytes as usize,
        ..Default::default()
    }
}
struct BuildChunks {
    items: Vec<ChunkInput>,
    bytes: u64,
    maximum: u64,
    per_chunk: u64,
    count: usize,
}
fn add_chunk(
    chunks: &mut BuildChunks,
    id: String,
    role: ChunkRole,
    bytes: Vec<u8>,
) -> Result<String, String> {
    if bytes.len() as u64 > chunks.per_chunk || chunks.items.len() >= chunks.count {
        return Err("runtime publication per-chunk/count budget exceeded".into());
    }
    chunks.bytes = chunks
        .bytes
        .checked_add(bytes.len() as u64)
        .filter(|sum| *sum <= chunks.maximum)
        .ok_or("runtime publication cumulative retained payload budget exceeded")?;
    chunks.items.push(ChunkInput {
        id: id.clone(),
        role,
        codec: ChunkCodec::Deflate,
        bytes,
    });
    Ok(id)
}

/// Freezes the last saved baseline. This never issues Save or any Project Command.
/// Returned bytes are complete and fully verified; callers publish with atomic replace.
pub async fn publish_saved_main(
    session: &dyn ProjectSessionPort,
    expected: ProjectRevision,
    options: PublishOptions<'_>,
    context: OperationContext,
) -> Result<RuntimePublication, String> {
    let frozen = Arc::new(
        input::resolve_main(
            session,
            expected,
            RunReadPolicy::SavedPublished,
            RunInputLimits::default(),
            context.clone(),
        )
        .await
        .map_err(|error| error.to_string())?,
    );
    let compiled = compile::prepare_run(
        frozen,
        options.host_specs,
        options.contracts.builtin_catalog,
    )?;
    build_from_compiled(&compiled, session, options, context).await
}

/// Shared compiled input is also used by editor preview. Publication additionally
/// requires SavedPublished, exact bytes and the original immutable baseline.
pub async fn build_from_compiled(
    compiled: &CompiledRunInput,
    session: &dyn ProjectSessionPort,
    options: PublishOptions<'_>,
    context: OperationContext,
) -> Result<RuntimePublication, String> {
    build_from_compiled_with_dynamic(compiled, session, options, context, vec![]).await
}

pub(crate) async fn build_from_compiled_with_dynamic(
    compiled: &CompiledRunInput,
    session: &dyn ProjectSessionPort,
    options: PublishOptions<'_>,
    context: OperationContext,
    dynamic_resource_sets: Vec<cell_release::DynamicResourceSet>,
) -> Result<RuntimePublication, String> {
    options
        .limits
        .validate()
        .map_err(|error| error.to_string())?;
    if options.title.len() > 64 * 1024
        || options.target_profile.is_empty()
        || options.target_profile.len() > 1024
    {
        return Err("publication title/profile budget exceeded".into());
    }
    let input = &compiled.frozen;
    if session.manifest().project_id != input.project {
        return Err("publication session belongs to another Project".into());
    }
    if input.policy != RunReadPolicy::SavedPublished {
        return Err("release requires SavedPublished input".into());
    }
    context.check(0).map_err(|error| error.to_string())?;
    // Revalidate public compiled inputs once before processing; per-reference
    // checks below never repeatedly hash a large source body.
    for (key, asset) in &input.assets {
        exact_key(input, *key)?;
        if asset.key != *key || BlobId::for_bytes(&asset.bytes) != asset.fingerprint {
            return Err("compiled publication contains altered frozen source bytes".into());
        }
    }
    if compiled
        .programs
        .keys()
        .any(|key| !input.assets.contains_key(key))
        || compiled
            .binding_plans
            .keys()
            .any(|key| !compiled.programs.contains_key(key))
    {
        return Err("compiled publication has an unknown program or binding owner".into());
    }
    let mut chunks = BuildChunks {
        items: Vec::new(),
        bytes: 0,
        maximum: options.limits.max_package_bytes.min(128 * 1024 * 1024),
        per_chunk: options.limits.max_decoded_chunk_bytes,
        count: options.limits.max_chunks,
    };
    let mut program_chunks = BTreeMap::new();
    let mut records = Vec::new();
    let mut codecs = BTreeSet::new();
    let mut hosts = BTreeMap::new();
    let mut functions = BTreeSet::new();
    // build_from_compiled also accepts caller-provided inputs. The program codec
    // checks the static catalog, but only the retained archive proves which
    // executable, ABI and entry actually implement a call at its pinned source.
    let mut external_calls = BTreeMap::<FrozenAssetKey, BTreeMap<_, _>>::new();
    let mut capabilities = BTreeSet::new();
    let mut licenses = Vec::new();
    let program_limits = codec_limits(&options.limits);
    let mut current = BTreeMap::new();
    for (asset, key) in &input.floating {
        let source = exact_key(input, *key)?;
        if source.asset != *asset {
            return Err("floating publication reference resolves to a different asset".into());
        }
        current.insert(
            *asset,
            cell_3d::projection::ResourceVersion {
                asset: *asset,
                revision: source.revision,
            },
        );
    }
    for program in compiled.programs.values() {
        program.validate()?;
        for spec in &program.required_specs {
            if !options.host_specs.contains(spec) {
                return Err("program uses an unregistered Host contract".into());
            }
            let bytes = blueprint_program_codec::encode_host_contract(spec, program_limits)?;
            let id = blueprint_program_codec::host_contract_key(spec.operation).to_owned();
            let requirement = ContractRequirement {
                id: id.clone(),
                version: spec.version,
                sha256: BlobId::for_bytes(&bytes),
            };
            if hosts
                .get(&id)
                .is_some_and(|previous| previous != &requirement)
            {
                return Err("inconsistent exact Host requirements".into());
            }
            hosts.insert(id, requirement);
        }
        for call in &program.required_library_calls {
            let reference = call.reference();
            let (implementation_sha256, profile) = match &reference.implementation {
                ImplementationRef::Builtin { targets, .. } => {
                    if !targets.contains(&options.target) {
                        return Err("builtin does not support publication target".into());
                    }
                    (options.contracts.authorize_builtin)(&compiled.library_catalog, call)?;
                    (
                        BlobId::for_bytes(
                            &blueprint_program_codec::encode_function_implementation(
                                &reference.implementation,
                                program_limits,
                            )?,
                        ),
                        "builtin".to_owned(),
                    )
                }
                ImplementationRef::Wasm {
                    module_digest,
                    profile,
                    ..
                } => {
                    if !(options.contracts.supports_function_profile)(options.target, profile) {
                        return Err("external function profile unsupported on target".into());
                    }
                    let source = call
                        .package_source()
                        .ok_or("external call lacks exact source")?;
                    let key = FrozenAssetKey {
                        asset: db::AssetId::from_raw(source.asset),
                        pinned: Some(db::AssetRevisionId::from_raw(source.revision)),
                    };
                    if source.project != input.project.into_raw()
                        || external_calls
                            .entry(key)
                            .or_default()
                            .insert(reference.identity.function_id.as_str(), reference)
                            .is_some_and(|previous| previous != reference)
                    {
                        return Err(
                            "inconsistent external callable source or implementation".into()
                        );
                    }
                    (digest(module_digest)?, profile.clone())
                }
            };
            capabilities.extend(call.spec().capabilities.iter().cloned());
            functions.insert(ExactFunctionImplementation {
                library: format!(
                    "{}/{}",
                    reference.identity.library.namespace, reference.identity.library.id
                ),
                function_id: reference.identity.function_id.clone(),
                version: reference.identity.library.version.clone(),
                contract_sha256: digest(&reference.identity.contract_digest)?,
                implementation_sha256,
                profile,
            });
        }
    }
    if capabilities.contains(cell_release::RESERVED_PATHTRACE_CAPABILITY) {
        return Err("UnsupportedCapability: render.pathtrace".into());
    }
    for (key, asset) in &input.assets {
        context.check(0).map_err(|error| error.to_string())?;
        let source = exact_key(input, *key)?;
        let prefix = format!("{}:{}", source.asset, source.revision);
        let mut descriptor_id = format!("{prefix}:descriptor");
        let behavior = if let Some(program) = compiled.programs.get(key) {
            let program_id = if asset.kind == AssetKind::Blueprint {
                descriptor_id.clone()
            } else {
                format!("{prefix}:program")
            };
            let program_role = if asset.kind == AssetKind::Blueprint {
                ChunkRole::RuntimeDescriptor
            } else {
                ChunkRole::RuntimePayload
            };
            let bytes = blueprint_program_codec::encode_program(
                program,
                ProgramEncodeContext {
                    library_catalog: &compiled.library_catalog,
                },
                program_limits,
            )?;
            let decoded = blueprint_program_codec::decode_program(&bytes, program_limits)?;
            if decoded.definition_source != program.definition_source
                || decoded.owner != program.owner
            {
                return Err("program codec source mismatch".into());
            }
            let program_id = add_program_chunk(
                &mut chunks,
                &mut program_chunks,
                program_id,
                program_role,
                bytes,
            )?;
            if asset.kind == AssetKind::Blueprint {
                descriptor_id = program_id.clone();
            }
            let plan = compiled
                .binding_plans
                .get(key)
                .ok_or("runtime program lacks binding plan")?;
            let expected_endpoint = compile::frozen_reference(input, key.asset, key.pinned)?;
            if plan.endpoint_source != expected_endpoint
                || plan.binding_owner.project != expected_endpoint.project
                || plan.binding_owner.asset != expected_endpoint.resource
            {
                return Err("behavior plan does not belong to its exact runtime resource".into());
            }
            let plan_bytes =
                blueprint_program_codec::encode_binding_plan(plan, program, program_limits)?;
            blueprint_program_codec::decode_binding_plan(&plan_bytes, &decoded, program_limits)?;
            let binding_id = add_chunk(
                &mut chunks,
                format!("{prefix}:bindings"),
                ChunkRole::RuntimePayload,
                plan_bytes,
            )?;
            codecs.insert(domain(blueprint_program_codec::BINDING_PLAN_SCHEMA_ID));
            codecs.insert(domain(blueprint_program_codec::PROGRAM_SCHEMA_ID));
            Some(BehaviorRecord {
                program_chunk: program_id,
                binding_plan_chunk: binding_id,
            })
        } else {
            None
        };
        let mut payloads = Vec::new();
        let mut constructor_bindings = Vec::new();
        let resource_codec = match &asset.kind {
            AssetKind::Blueprint => {
                if behavior.is_none() {
                    return Err("Blueprint entry has no compiled program".into());
                }
                domain(blueprint_program_codec::PROGRAM_SCHEMA_ID)
            }
            AssetKind::Custom(name) if name == "ui" => {
                let document = ui_editor::UiProjectAdapter::new()
                    .decode_layout(&asset.bytes)
                    .map_err(|error| error.to_string())?;
                let nodes = document
                    .nodes
                    .into_iter()
                    .map(|(id, node)| {
                        let resource_instance = node
                            .resource_instance
                            .map(|instance| {
                                let key = resolve_reference(
                                    input,
                                    instance.resource.asset,
                                    instance.resource.pinned_revision,
                                )?;
                                Ok::<_, String>(cell_ui::UiResourceInstance {
                                    instance: instance.instance,
                                    resource: exact_key(input, key)?,
                                    properties: instance.properties,
                                })
                            })
                            .transpose()?;
                        Ok::<_, String>((
                            id,
                            cell_ui::UiLayoutNode {
                                resource_instance,
                                id: node.id,
                                tag: node.tag,
                                name: node.name,
                                text: node.text,
                                visible: node.visible,
                                attributes: node.attributes,
                                children: node.children,
                            },
                        ))
                    })
                    .collect::<Result<BTreeMap<_, _>, _>>()?;
                let mut data = cell_ui::runtime::UiRuntimeData {
                    plot_curves: document.plot_curves,
                    property_bindings: document.property_bindings,
                    root: document.root,
                    nodes,
                    stylesheet: document.stylesheet,
                    public_slots: document.public_slots,
                };
                cell_ui::runtime_codec::validate_runtime_references(&data, |reference| {
                    if reference.source_project != input.project
                        || !input
                            .assets
                            .get(&FrozenAssetKey {
                                asset: reference.asset,
                                pinned: Some(reference.revision),
                            })
                            .is_some_and(|asset| asset.kind == AssetKind::Custom("ui".into()))
                    {
                        return Err(cell_ui::runtime_codec::UiRuntimeCodecError::new(
                            "resource",
                            "UI reference not in exact UI closure",
                        ));
                    }
                    Ok(reference.asset.into_raw())
                })
                .map_err(|error| error.to_string())?;
                for node in data.nodes.values_mut() {
                    let Some(mount) = &mut node.resource_instance else {
                        continue;
                    };
                    let target = FrozenAssetKey {
                        asset: mount.resource.asset,
                        pinned: Some(mount.resource.revision),
                    };
                    let overrides =
                        compile::constructor_overrides(compiled, target, &mount.properties)?;
                    if let Some(program) = compiled.programs.get(&target) {
                        let mut plan = compiled
                            .binding_plans
                            .get(&target)
                            .ok_or("constructor target lacks original binding plan")?
                            .clone();
                        // The separately encoded plan only represents this mount's overrides;
                        // absent entries continue using target defaults at installation.
                        plan.initial_values = overrides;
                        let bytes = blueprint_program_codec::encode_binding_plan(
                            &plan,
                            program,
                            program_limits,
                        )?;
                        blueprint_program_codec::decode_binding_plan(
                            &bytes,
                            program,
                            program_limits,
                        )?;
                        let id = add_chunk(
                            &mut chunks,
                            format!("{prefix}:constructor:{}", mount.instance),
                            ChunkRole::RuntimePayload,
                            bytes,
                        )?;
                        constructor_bindings.push(ConstructorBindingRecord {
                            instance: mount.instance.into_raw(),
                            target: mount.resource.clone(),
                            binding_plan_chunk: id,
                        });
                    } else if !overrides.is_empty() {
                        return Err("UI constructor has values but no target program".into());
                    }
                    // Values now live only in the compiled per-mount binding plan.
                    mount.properties.clear();
                }
                (options.validate_ui)(&data)?;
                let bytes = cell_ui::runtime_codec::encode_runtime(&data, Default::default())
                    .map_err(|error| error.to_string())?;
                let _: cell_ui::runtime::UiRuntimeData<ResourceKey> =
                    cell_ui::runtime_codec::decode_runtime(&bytes, Default::default())
                        .map_err(|error| error.to_string())?;
                add_chunk(
                    &mut chunks,
                    descriptor_id.clone(),
                    ChunkRole::RuntimeDescriptor,
                    bytes,
                )?;
                domain(cell_ui::runtime_codec::UI_RUNTIME_SCHEMA_ID)
            }
            AssetKind::Scene => {
                let scene = scene_editor::SceneProjectAdapter::new()
                    .decode(&asset.bytes)
                    .map_err(|error| error.to_string())?;
                let data =
                    cell_3d::runtime::scene_data::SceneRuntimeData::from_scene(&scene, &current)
                        .map_err(|error| error.to_string())?;
                let bytes = data
                    .encode(Default::default())
                    .map_err(|error| error.to_string())?;
                cell_3d::runtime::scene_data::SceneRuntimeData::decode(&bytes, Default::default())
                    .map_err(|error| error.to_string())?;
                add_chunk(
                    &mut chunks,
                    descriptor_id.clone(),
                    ChunkRole::RuntimeDescriptor,
                    bytes,
                )?;
                domain(cell_3d::runtime::scene_data::SCENE_RUNTIME_SCHEMA)
            }
            AssetKind::Prefab => {
                let prefab = scene_editor::PrefabProjectAdapter::new()
                    .decode(&asset.bytes)
                    .map_err(|error| error.to_string())?;
                let data =
                    cell_3d::runtime::scene_data::PrefabRuntimeData::from_prefab(&prefab, &current)
                        .map_err(|error| error.to_string())?;
                let bytes = data
                    .encode(Default::default())
                    .map_err(|error| error.to_string())?;
                cell_3d::runtime::scene_data::PrefabRuntimeData::decode(&bytes, Default::default())
                    .map_err(|error| error.to_string())?;
                add_chunk(
                    &mut chunks,
                    descriptor_id.clone(),
                    ChunkRole::RuntimeDescriptor,
                    bytes,
                )?;
                domain(cell_3d::runtime::scene_data::PREFAB_RUNTIME_SCHEMA)
            }
            AssetKind::Custom(name) if name == "blueprint_library" => {
                let library = blueprint_editor::library_document::decode_library(&asset.bytes)
                    .map_err(|error| error.to_string())?;
                let source = blueprint::DefinitionSourceKey {
                    resource: compile::frozen_reference(input, key.asset, key.pinned)?,
                    definition: library.definition.id,
                };
                let bytes =
                    blueprint_program_codec::encode_source_metadata(&[source], program_limits)?;
                blueprint_program_codec::decode_source_metadata(
                    &bytes,
                    source.resource,
                    program_limits,
                )?;
                add_chunk(
                    &mut chunks,
                    descriptor_id.clone(),
                    ChunkRole::RuntimeDescriptor,
                    bytes,
                )?;
                domain(blueprint_program_codec::SOURCE_SCHEMA_ID)
            }
            AssetKind::Custom(name) if name == "blueprint_function_package" => {
                let (archive, package) =
                    read_function_archive(input, session, *key, asset, &context).await?;
                if let Some(required) = external_calls.remove(key) {
                    for (function, reference) in required {
                        if package.callable_ref(function).as_ref() != Some(reference) {
                            return Err("external call differs from its exact saved archive".into());
                        }
                    }
                }
                for module in package.modules().values() {
                    if !(options.contracts.supports_function_profile)(
                        options.target,
                        &module.section().profile,
                    ) {
                        return Err("function package contains unsupported target module".into());
                    }
                }
                let license = package
                    .files()
                    .get(&package.manifest().license)
                    .ok_or("function license absent")?;
                licenses.push(add_chunk(
                    &mut chunks,
                    format!("{prefix}:license"),
                    ChunkRole::License,
                    license.to_vec(),
                )?);
                add_chunk(
                    &mut chunks,
                    descriptor_id.clone(),
                    ChunkRole::RuntimeDescriptor,
                    archive,
                )?;
                domain("cell.blueprint_function_package")
            }
            AssetKind::Model | AssetKind::Material | AssetKind::Texture | AssetKind::Animation => {
                publish_3d(
                    input,
                    session,
                    *key,
                    asset,
                    &current,
                    &context,
                    &prefix,
                    &descriptor_id,
                    &mut chunks,
                    &mut payloads,
                )
                .await?
            }
            AssetKind::Effect => {
                publish_3d(
                    input,
                    session,
                    *key,
                    asset,
                    &current,
                    &context,
                    &prefix,
                    &descriptor_id,
                    &mut chunks,
                    &mut payloads,
                )
                .await?
            }
            AssetKind::Custom(name) if name == "cell.effect" => {
                publish_3d(
                    input,
                    session,
                    *key,
                    asset,
                    &current,
                    &context,
                    &prefix,
                    &descriptor_id,
                    &mut chunks,
                    &mut payloads,
                )
                .await?
            }
            AssetKind::Custom(name) if name == "gaussian-splat" => {
                let extension = std::path::Path::new(asset.path.as_str())
                    .extension()
                    .and_then(|value| value.to_str())
                    .ok_or("Gaussian source has no declared format extension")?
                    .to_ascii_lowercase();
                let format = cell_3d::gaussian_decode::GaussianFormat::from_extension(&extension)
                    .ok_or("UnsupportedCapability: Gaussian source format")?;
                let limits = cell_3d::gaussian_decode::GaussianDecodeLimits::default();
                let count =
                    cell_3d::gaussian_decode::gaussian_splat_capacity(&asset.bytes, format, limits)
                        .map_err(|error| error.to_string())?;
                let decoded = count
                    .checked_mul(std::mem::size_of::<cell_3d::gaussian::GaussianSplat>())
                    .ok_or("Gaussian decoded memory estimate overflow")?;
                if decoded as u64 + chunks.bytes + 128 * 1024 * 1024 > 512 * 1024 * 1024 {
                    return Err("publication Gaussian CPU/source budget exceeded".into());
                }
                cell_3d::gaussian_decode::decode_gaussian(&asset.bytes, format, limits)
                    .map_err(|error| error.to_string())?;
                publish_raw_source(
                    asset,
                    format!("media.gaussian.{extension}"),
                    &prefix,
                    &descriptor_id,
                    &mut chunks,
                    &mut payloads,
                )?
            }
            AssetKind::Audio | AssetKind::Font | AssetKind::Image | AssetKind::Binary => {
                let format = match asset.kind {
                    AssetKind::Audio => "media.audio",
                    AssetKind::Font => "media.font",
                    AssetKind::Image => "media.image",
                    _ => "media.binary",
                };
                publish_raw_source(
                    asset,
                    format.into(),
                    &prefix,
                    &descriptor_id,
                    &mut chunks,
                    &mut payloads,
                )?
            }
            _ => {
                return Err(format!(
                    "UnsupportedCapability: published resource {:?}",
                    asset.kind
                ));
            }
        };
        codecs.insert(resource_codec.clone());
        let dependencies = asset
            .references
            .iter()
            .map(|reference| {
                exact_key(
                    input,
                    resolve_reference(input, reference.asset, reference.pinned_revision)?,
                )
            })
            .collect::<Result<BTreeSet<_>, String>>()?
            .into_iter()
            .collect();
        records.push(ResourceRecord {
            key: source,
            kind: kind_name(&asset.kind)?,
            domain_codec: resource_codec,
            runtime_descriptor_chunk: descriptor_id,
            behavior,
            constructor_bindings,
            dependencies,
            variants: if payloads.is_empty() {
                vec![]
            } else {
                vec![ResourceVariant {
                    id: "default".into(),
                    target_profile: options.target_profile.clone(),
                    requires: vec![],
                    payload_chunks: payloads,
                    fallback_order: 0,
                }]
            },
        });
    }
    if !external_calls.is_empty() {
        return Err("external call has no saved function archive in the release".into());
    }
    // Recheck the exact immutable baseline after every lazy data read. Unknown or
    // changed baselines reject the candidate without publishing or saving anything.
    let snapshot = session
        .current_explorer_snapshot()
        .map_err(|error| error.to_string())?;
    if snapshot.project_id != input.project
        || snapshot.generation != input.project_revision.value()
        || session.author_cursor().map_err(|error| error.to_string())? != input.author_cursor
    {
        return Err("runtime publication source baseline changed".into());
    }
    context.check(0).map_err(|error| error.to_string())?;
    let startup_set = records.iter().map(|record| record.key.clone()).collect();
    let manifest = Manifest {
        schema_id: cell_release::MANIFEST_SCHEMA_ID.into(),
        schema_version: 1,
        content_id: BlobId::for_bytes(b"pending"),
        application: Application {
            id: input.project,
            title: options.title,
            entry_resource: exact_key(input, input.root)?,
            window_defaults: None,
        },
        runtime_contract: RuntimeContract {
            program_abi: blueprint_program_codec::PROGRAM_ABI,
            required_domain_codecs: codecs.into_iter().collect(),
            required_host_specs: hosts.into_values().collect(),
            exact_function_implementations: functions.into_iter().collect(),
            required_capabilities: capabilities.into_iter().collect(),
        },
        target_profiles: vec![TargetProfile {
            id: options.target_profile.clone(),
            required_capabilities: vec![],
            resource_formats: vec![],
        }],
        resources: records,
        dynamic_resource_sets,
        startup_set,
        chunks: vec![],
        optional_symbols: vec![],
        license_chunks: licenses,
    };
    let cellapp = cell_release::encode_package(manifest, chunks.items, &options.limits, &context)
        .map_err(|error| error.to_string())?;
    let reader = ReleaseReader::open(
        SliceSource(&cellapp),
        0,
        cellapp.len() as u64,
        options.limits,
        &context,
    )
    .map_err(|error| error.to_string())?;
    reader
        .verify_all(&context)
        .map_err(|error| error.to_string())?;
    let report = PublicationReport {
        schema_id: PUBLICATION_REPORT_SCHEMA.into(),
        schema_version: 1,
        project: input.project,
        project_revision: input.project_revision.value(),
        frozen_fingerprint: input.fingerprint,
        compiler_fingerprint: compiled.compiler_fingerprint,
        content_id: reader.index().manifest.content_id,
        target_profile: options.target_profile,
        resources: reader.index().manifest.resources.len(),
        chunks: reader.index().manifest.chunks.len(),
        cellapp_bytes: cellapp.len(),
        creates_execution_approval: false,
    };
    report.json()?;
    drop(reader);
    let source = PublicationSourceEvidence::from_frozen(input)?;
    let lints = crate::lint::lint_compiled_input(compiled);
    Ok(RuntimePublication {
        cellapp,
        report,
        lints,
        source,
    })
}

async fn read_function_archive(
    input: &FrozenRunInput,
    session: &dyn ProjectSessionPort,
    key: FrozenAssetKey,
    asset: &FrozenRunAsset,
    context: &OperationContext,
) -> Result<
    (
        Vec<u8>,
        cell_blueprint_function_wasm::package::ValidatedPackage,
    ),
    String,
> {
    let document = blueprint_editor::decode_function_package_document(&asset.bytes)
        .map_err(|error| error.to_string())?;
    let mut bytes = vec![0; document.archive_len as usize];
    for chunk in &document.chunks {
        let payload = input
            .read_payload_at(
                session,
                key,
                &chunk.role,
                context.clone(),
                Some(input.project_revision),
            )
            .await
            .map_err(|error| error.to_string())?;
        if payload.len() as u64 != chunk.len || BlobId::for_bytes(&payload) != chunk.blob {
            return Err("function archive chunk differs from validated descriptor".into());
        }
        let end = chunk
            .offset
            .checked_add(chunk.len)
            .filter(|end| *end <= bytes.len() as u64)
            .ok_or("function archive chunk range")?;
        bytes[chunk.offset as usize..end as usize].copy_from_slice(&payload);
    }
    let package = document
        .read_archive(&bytes)
        .map_err(|error| error.to_string())?;
    Ok((bytes, package))
}

#[allow(clippy::too_many_arguments)]
async fn publish_3d(
    input: &FrozenRunInput,
    session: &dyn ProjectSessionPort,
    key: FrozenAssetKey,
    asset: &FrozenRunAsset,
    current: &BTreeMap<db::AssetId, cell_3d::projection::ResourceVersion>,
    context: &OperationContext,
    prefix: &str,
    descriptor_id: &str,
    chunks: &mut BuildChunks,
    payloads: &mut Vec<String>,
) -> Result<DomainCodec, String> {
    let original = if scene_editor::is_effect_asset_kind(&asset.kind) {
        scene_editor::EffectAdapter::new()
            .decode(&asset.bytes)
            .map_err(|error| error.to_string())?
    } else {
        cell_3d::asset::AssetDocument::decode(&asset.bytes).map_err(|error| error.to_string())?
    };
    if !scene_editor::asset_kinds_compatible(&asset.kind, &original.kind()) {
        return Err("3D descriptor kind differs from exact source directory".into());
    }
    // Public compiled inputs can supply a stale reference list. An unrelated
    // audio in the same closure must not substitute for the Effect's own edge.
    if let cell_3d::asset::AssetData::Effect(effect) = &original.data {
        for track in effect.sound_clips() {
            let target = &input.assets[&resolve_reference(input, track.asset, track.revision)?];
            if target.kind != AssetKind::Audio
                || target.bytes.is_empty()
                || !asset.references.iter().any(|reference| {
                    reference.asset == track.asset
                        && reference.pinned_revision == track.revision
                        && reference.expected_kind == Some(AssetKind::Audio)
                })
            {
                return Err("effect soundtrack lacks its matching saved Audio dependency".into());
            }
        }
    }
    let document = original
        .freeze_runtime_references(current)
        .map_err(|error| error.to_string())?;
    for block in document.blobs() {
        let bytes = input
            .read_payload_at(
                session,
                key,
                &block.role,
                context.clone(),
                Some(input.project_revision),
            )
            .await
            .map_err(|error| error.to_string())?;
        document
            .validate_blob(&block.role, &bytes)
            .map_err(|error| error.to_string())?;
        payloads.push(add_chunk(
            chunks,
            format!("{prefix}:blob:{}", block.role),
            ChunkRole::RuntimePayload,
            bytes,
        )?);
    }
    add_chunk(
        chunks,
        descriptor_id.to_owned(),
        ChunkRole::RuntimeDescriptor,
        document.encode().map_err(|error| error.to_string())?,
    )?;
    Ok(domain(document.schema_id))
}

pub use crate::dynamic::{DynamicResourceSelection, publish_saved_main_with_dynamic};

fn publish_raw_source(
    asset: &FrozenRunAsset,
    format: String,
    prefix: &str,
    descriptor_id: &str,
    chunks: &mut BuildChunks,
    payloads: &mut Vec<String>,
) -> Result<DomainCodec, String> {
    use cell_resources::runtime_source::{
        RAW_RUNTIME_SOURCE_SCHEMA_ID, RawRuntimeSource, RawSourceLimits,
    };
    let limits = RawSourceLimits {
        max_part_bytes: chunks.per_chunk.min(16 * 1024 * 1024),
        ..Default::default()
    };
    let source = RawRuntimeSource::for_bytes(format, &asset.bytes, limits.max_part_bytes, limits)
        .map_err(|error| error.to_string())?;
    for (index, range) in source
        .ranges(limits)
        .map_err(|error| error.to_string())?
        .into_iter()
        .enumerate()
    {
        payloads.push(add_chunk(
            chunks,
            format!("{prefix}:source:{index}"),
            ChunkRole::RuntimePayload,
            asset.bytes[range].to_vec(),
        )?);
    }
    let bytes = source.encode(limits).map_err(|error| error.to_string())?;
    RawRuntimeSource::decode(&bytes, limits).map_err(|error| error.to_string())?;
    add_chunk(
        chunks,
        descriptor_id.to_owned(),
        ChunkRole::RuntimeDescriptor,
        bytes,
    )?;
    Ok(domain(RAW_RUNTIME_SOURCE_SCHEMA_ID))
}

fn add_program_chunk(
    chunks: &mut BuildChunks,
    cache: &mut BTreeMap<(BlobId, bool), String>,
    id: String,
    role: ChunkRole,
    bytes: Vec<u8>,
) -> Result<String, String> {
    if !matches!(
        role,
        ChunkRole::RuntimeDescriptor | ChunkRole::RuntimePayload
    ) {
        return Err("invalid compiled program chunk role".into());
    }
    let key = (
        BlobId::for_bytes(&bytes),
        role == ChunkRole::RuntimeDescriptor,
    );
    if let Some(existing) = cache.get(&key) {
        let original = chunks
            .items
            .iter()
            .find(|chunk| chunk.id == *existing)
            .ok_or("program chunk cache references missing bytes")?;
        if original.role != role || original.bytes != bytes {
            return Err("compiled program payload digest collision or role conflict".into());
        }
        return Ok(existing.clone());
    }
    let id = add_chunk(chunks, id, role, bytes)?;
    cache.insert(key, id.clone());
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_program_chunks_compare_actual_bytes_and_never_merge_roles() {
        let mut chunks = BuildChunks {
            items: vec![],
            bytes: 0,
            maximum: 1024,
            per_chunk: 1024,
            count: 16,
        };
        let mut cache = BTreeMap::new();
        let a = add_program_chunk(
            &mut chunks,
            &mut cache,
            "a".into(),
            ChunkRole::RuntimePayload,
            b"shared program".to_vec(),
        )
        .unwrap();
        let b = add_program_chunk(
            &mut chunks,
            &mut cache,
            "b".into(),
            ChunkRole::RuntimePayload,
            b"shared program".to_vec(),
        )
        .unwrap();
        assert_eq!(a, b);
        assert_eq!(chunks.items.len(), 1);
        let descriptor = add_program_chunk(
            &mut chunks,
            &mut cache,
            "descriptor".into(),
            ChunkRole::RuntimeDescriptor,
            b"shared program".to_vec(),
        )
        .unwrap();
        assert_ne!(a, descriptor);
        assert_eq!(chunks.items.len(), 2);
        // Exercise the digest-collision branch without pretending to create a
        // cryptographic SHA-256 collision or trusting a claimed digest string.
        cache.insert((BlobId::for_bytes(b"different program"), false), a);
        assert!(
            add_program_chunk(
                &mut chunks,
                &mut cache,
                "collision".into(),
                ChunkRole::RuntimePayload,
                b"different program".to_vec()
            )
            .is_err()
        );
        assert_eq!(chunks.items.len(), 2);
    }
}
