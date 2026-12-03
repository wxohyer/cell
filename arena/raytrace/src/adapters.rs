//! Read-only canonical Cell resources and bounded self-contained source adapters.
use crate::input::*;
use crate::source_observation::{SourceEvent, SourceOutcome, SourcePhase, emit};
use crate::{
    cpu_budget::{CpuBudget, CpuReservation},
    cpu_resources as layout,
};
use cell_3d::{asset::*, projection::*};
use cell_3d_tools::{
    BlobSink, DependencyRequest, ImportControl, ImportError, ImportFuture, ImportOptions,
    SourceResolver,
};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use db::{AssetId, AssetRevisionId, BlobId};
use render::three_d::SceneRenderSource;
use std::{collections::BTreeMap, sync::Arc};

const MAX_INPUT_BYTES: usize = 64 * 1024 * 1024;
const MAX_DECODED_BYTES: u64 = 128 * 1024 * 1024;

struct NoExternal;
impl SourceResolver for NoExternal {
    fn resolve<'a>(&'a mut self, _request: &'a DependencyRequest) -> ImportFuture<'a, Arc<[u8]>> {
        Box::pin(async {
            Err(ImportError::Unsupported(
                "only self-contained GLB is supported; external dependencies are disabled".into(),
            ))
        })
    }
}
struct MemorySink {
    blocks: BTreeMap<BlobId, Arc<Vec<u8>>>,
    bytes: usize,
    budget: Option<CpuBudget>,
    containers: Option<CpuReservation>,
}
impl MemorySink {
    fn new(budget: Option<&CpuBudget>) -> TraceResult<Self> {
        Ok(Self {
            blocks: BTreeMap::new(),
            bytes: 0,
            budget: budget.cloned(),
            containers: budget
                .map(|b| {
                    b.reserve(std::mem::size_of::<FrozenResources>() + layout::ARC_HEADER)
                        .map_err(|e| e.to_string())
                })
                .transpose()?,
        })
    }
}
impl BlobSink for MemorySink {
    fn emit<'a>(&'a mut self, bytes: &'a [u8]) -> ImportFuture<'a, BlobId> {
        Box::pin(async move {
            let id = BlobId::for_bytes(bytes);
            if !self.blocks.contains_key(&id) {
                if self
                    .bytes
                    .checked_add(bytes.len())
                    .is_none_or(|v| v > 256 * 1024 * 1024)
                {
                    return Err(ImportError::Budget("in-memory GLB blocks"));
                }
                let mut phase = self
                    .budget
                    .as_ref()
                    .map(|b| {
                        let payload = layout::add(
                            bytes.len(),
                            std::mem::size_of::<Vec<u8>>() + layout::ARC_HEADER,
                        )?;
                        let nodes =
                            layout::inserted_node::<BlobId, Arc<Vec<u8>>>(self.blocks.len())?;
                        b.reserve(layout::add(payload, nodes)?)
                            .map_err(|e| e.to_string())
                    })
                    .transpose()
                    .map_err(ImportError::Unsupported)?;
                let mut copy = Vec::new();
                copy.try_reserve_exact(bytes.len())
                    .map_err(|_| ImportError::Budget("frozen block allocation"))?;
                copy.extend_from_slice(bytes);
                let copy = Arc::new(copy);
                if let Some(p) = &mut phase {
                    p.bind_arc(
                        &copy,
                        std::mem::size_of::<Vec<u8>>() + layout::ARC_HEADER + copy.capacity(),
                    )
                    .map_err(|e| ImportError::Unsupported(e.to_string()))?;
                }
                self.bytes += bytes.len();
                self.blocks.insert(id, copy);
                if let Some(p) = phase {
                    self.containers
                        .as_mut()
                        .unwrap()
                        .merge(p)
                        .map_err(|e| ImportError::Unsupported(e.to_string()))?;
                }
            }
            Ok(id)
        })
    }
}
#[derive(Debug)]
pub struct FrozenResources {
    assets: BTreeMap<AssetId, (AssetRevisionId, AssetData)>,
    models: BTreeMap<AssetId, Arc<Versioned<ModelAsset>>>,
    blocks: BTreeMap<BlobId, Arc<Vec<u8>>>,
    primitives: BTreeMap<PrimitiveKey, Arc<VerifiedPrimitive>>,
    mips: BTreeMap<ResourceVersion, Arc<VerifiedTextureMips>>,
    /// Unique blob and verified decoded allocations; excludes canonical metadata/Arc headers.
    payload_bytes: u64,
}
impl FrozenResources {
    pub fn payload_bytes(&self) -> u64 {
        self.payload_bytes
    }
    /// Direct fields and conservative BTree node bounds. Shared Arc payloads
    /// are registered independently so consumers can retain children alone.
    fn direct_layout_bytes(&self) -> TraceResult<usize> {
        let mut n = std::mem::size_of::<Self>() + layout::ARC_HEADER;
        n = layout::add(
            n,
            layout::tree::<AssetId, (AssetRevisionId, AssetData)>(self.assets.len())?,
        )?;
        n = layout::add(
            n,
            layout::tree::<AssetId, Arc<Versioned<ModelAsset>>>(self.models.len())?,
        )?;
        n = layout::add(n, layout::tree::<BlobId, Arc<Vec<u8>>>(self.blocks.len())?)?;
        n = layout::add(
            n,
            layout::tree::<PrimitiveKey, Arc<VerifiedPrimitive>>(self.primitives.len())?,
        )?;
        n = layout::add(
            n,
            layout::tree::<ResourceVersion, Arc<VerifiedTextureMips>>(self.mips.len())?,
        )?;
        for (_, asset) in self.assets.values() {
            n = layout::add(n, layout::asset_heap(asset)?)?;
        }
        for key in self.primitives.keys() {
            n = layout::add(n, key.primitive.heap_capacity_bytes())?;
        }
        Ok(n)
    }
}
impl SceneRenderSource for FrozenResources {
    fn model_owner(&self, v: ResourceVersion) -> Option<render::three_d::SourceModelOwner> {
        let model = self.models.get(&v.asset)?;
        (model.version == v).then(|| render::three_d::SourceModelOwner::Versioned(model.clone()))
    }
    fn decoded_primitive(&self, key: &PrimitiveKey) -> Option<Arc<VerifiedPrimitive>> {
        self.primitives.get(key).cloned()
    }
    fn decoded_mips(&self, v: ResourceVersion) -> Option<Arc<VerifiedTextureMips>> {
        self.mips.get(&v).cloned()
    }
    fn resolve(&self, r: &AssetRef) -> Option<ResourceVersion> {
        if let Some(model) = self.models.get(&r.asset) {
            return (r.revision.is_none() || r.revision == Some(model.version.revision))
                .then_some(model.version);
        }
        let (revision, _) = self.assets.get(&r.asset)?;
        (r.revision.is_none() || r.revision == Some(*revision)).then_some(ResourceVersion {
            asset: r.asset,
            revision: *revision,
        })
    }
    fn model(&self, v: ResourceVersion) -> Option<&ModelAsset> {
        let model = self.models.get(&v.asset)?;
        (model.version == v).then_some(&model.document)
    }
    fn material(&self, v: ResourceVersion) -> Option<&MaterialAsset> {
        match self.assets.get(&v.asset)? {
            (r, AssetData::Material(m)) if *r == v.revision => Some(m),
            _ => None,
        }
    }
    fn texture(&self, v: ResourceVersion) -> Option<&TextureAsset> {
        match self.assets.get(&v.asset)? {
            (r, AssetData::Texture(m)) if *r == v.revision => Some(m),
            _ => None,
        }
    }
    fn block(&self, b: &DataBlock) -> Option<&[u8]> {
        self.blocks.get(&b.blob).map(|bytes| bytes.as_slice())
    }
}
fn prepare_verified_resources(
    source: &mut FrozenResources,
    model: &Versioned<ModelAsset>,
    projection: &ModelProjection,
    budget: Option<&CpuBudget>,
    containers: &mut Option<CpuReservation>,
    cancelled: &dyn Fn() -> bool,
    observer: Option<&dyn Fn(SourceEvent)>,
) -> TraceResult<()> {
    let mut decoded_bytes = 0u64;
    let mut texture_versions = std::collections::BTreeSet::new();
    let admit = |decoded: u64, requested: u64| {
        decoded
            .checked_add(requested)
            .filter(|v| *v <= MAX_DECODED_BYTES)
            .ok_or("canonical decoded preview budget exceeded")
    };
    for draw in &projection.draws {
        if cancelled() {
            return Err("canonical preview preparation cancelled".into());
        }
        if !source.primitives.contains_key(&draw.geometry) {
            let bytes = model
                .document
                .primitive_output_bytes(&draw.geometry.primitive)
                .map_err(|e| e.to_string())?;
            admit(decoded_bytes, bytes)?;
            let mut phase = budget
                .map(|b| {
                    let output =
                        layout::primitive_output_layout(&model.document, &draw.geometry.primitive)?;
                    let node = layout::inserted_node::<PrimitiveKey, Arc<VerifiedPrimitive>>(
                        source.primitives.len(),
                    )?;
                    b.reserve(layout::add(
                        layout::add(output, node)?,
                        draw.geometry.primitive.as_str().len(),
                    )?)
                    .map_err(|e| e.to_string())
                })
                .transpose()?;
            emit(
                observer,
                SourceEvent::Begin(SourcePhase::VerifiedPrimitiveDecode),
            );
            let proof = Arc::new(
                model
                    .document
                    .decode_verified_primitive(&draw.geometry.primitive, bytes, |b| source.block(b))
                    .map_err(|e| e.to_string())?,
            );
            emit(
                observer,
                SourceEvent::End(SourcePhase::VerifiedPrimitiveDecode, SourceOutcome::Success),
            );
            decoded_bytes = admit(decoded_bytes, proof.retained_bytes())?;
            if let Some(p) = &mut phase {
                layout::register_primitive(&proof, p)?;
            }
            source.primitives.insert(draw.geometry.clone(), proof);
            if let Some(p) = phase {
                containers
                    .as_mut()
                    .unwrap()
                    .merge(p)
                    .map_err(|e| e.to_string())?;
            }
        }
        if let Some(reference) = draw.material {
            let version = resolve(source, reference)?;
            for binding in &source
                .material(version)
                .ok_or("missing frozen Material")?
                .textures
            {
                texture_versions.insert(resolve(source, binding.texture)?);
            }
        }
    }
    for version in texture_versions {
        if cancelled() {
            return Err("canonical texture preparation cancelled".into());
        }
        let texture = source.texture(version).ok_or("missing frozen Texture")?;
        let bytes = texture.mip_output_bytes().map_err(|e| e.to_string())?;
        admit(decoded_bytes, bytes)?;
        let mut phase = budget
            .map(|b| {
                b.reserve(layout::add(
                    layout::mip_output_peak(texture)?,
                    layout::inserted_node::<ResourceVersion, Arc<VerifiedTextureMips>>(
                        source.mips.len(),
                    )?,
                )?)
                .map_err(|e| e.to_string())
            })
            .transpose()?;
        emit(
            observer,
            SourceEvent::Begin(SourcePhase::VerifiedTextureDecode),
        );
        let proof = Arc::new(
            texture
                .decode_verified_mips(bytes, |b| source.block(b))
                .map_err(|e| e.to_string())?,
        );
        emit(
            observer,
            SourceEvent::End(SourcePhase::VerifiedTextureDecode, SourceOutcome::Success),
        );
        decoded_bytes = admit(decoded_bytes, proof.retained_bytes())?;
        if let Some(p) = &mut phase {
            layout::register_mips(&proof, p)?;
        }
        source.mips.insert(version, proof);
        if let Some(p) = phase {
            containers
                .as_mut()
                .unwrap()
                .merge(p)
                .map_err(|e| e.to_string())?;
        }
    }
    if cancelled() {
        return Err("canonical preview preparation cancelled".into());
    }
    let blob_bytes = source
        .blocks
        .values()
        .try_fold(0u64, |sum, b| sum.checked_add(b.len() as u64))
        .ok_or("canonical blob byte overflow")?;
    source.payload_bytes = blob_bytes
        .checked_add(decoded_bytes)
        .filter(|v| *v <= 384 * 1024 * 1024)
        .ok_or("canonical preview payload budget exceeded")?;
    Ok(())
}

/// Both renderers consume this same immutable canonical import/projection. No author Scene is
/// synthesized and the original prepared GLB remains a separate Host-owned source snapshot.
#[derive(Clone, Debug)]
pub struct CanonicalPreview {
    resources: Arc<FrozenResources>,
    model: Arc<Versioned<ModelAsset>>,
    projection: Arc<ModelProjection>,
}
impl CanonicalPreview {
    pub fn resources(&self) -> &FrozenResources {
        &self.resources
    }
    pub fn model(&self) -> &Versioned<ModelAsset> {
        &self.model
    }
    pub fn projection(&self) -> &ModelProjection {
        &self.projection
    }
}

pub async fn import_glb(bytes: &[u8]) -> TraceResult<TraceScene> {
    import_glb_with_cancel(bytes, &|| false).await
}
pub async fn import_glb_with_cancel(
    bytes: &[u8],
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<TraceScene> {
    Arc::try_unwrap(import_preview(bytes, None, cancelled).await?.scene)
        .map_err(|_| "unbudgeted preview scene unexpectedly shared".into())
}

#[derive(Clone, Debug)]
pub struct ImportedPreview {
    pub scene: Arc<TraceScene>,
    pub source: Arc<crate::source_camera::SourceViewMetadata>,
    pub canonical: Arc<CanonicalPreview>,
}

/// Imports geometry and source camera metadata from exactly the same byte snapshot.
/// The canonical importer is the sole authority on selected_scene and node identity.
pub async fn import_preview(
    bytes: &[u8],
    selected_scene: Option<u32>,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<ImportedPreview> {
    import_preview_impl(bytes, selected_scene, cancelled, None, &[], None).await
}
/// Accounts immutable canonical output before its allocation. Importer/parser,
/// validation scratch remain separate working sets.
pub async fn import_preview_with_budget(
    bytes: &[u8],
    selected_scene: Option<u32>,
    cancelled: &dyn Fn() -> bool,
    budget: &CpuBudget,
) -> TraceResult<ImportedPreview> {
    import_preview_with_budget_and_observer(bytes, selected_scene, cancelled, budget, None).await
}
/// Canonical importer observations remain borrowed until this future completes.
pub async fn import_preview_with_budget_and_observer(
    bytes: &[u8],
    selected_scene: Option<u32>,
    cancelled: &dyn Fn() -> bool,
    budget: &CpuBudget,
    observer: Option<&dyn Fn(SourceEvent)>,
) -> TraceResult<ImportedPreview> {
    import_preview_impl(
        bytes,
        selected_scene,
        cancelled,
        Some(budget),
        &[],
        observer,
    )
    .await
}
#[cfg(not(target_arch = "wasm32"))]
pub(crate) async fn import_preview_with_budget_and_notes(
    bytes: &[u8],
    selected_scene: Option<u32>,
    cancelled: &dyn Fn() -> bool,
    budget: &CpuBudget,
    notes: &[String],
) -> TraceResult<ImportedPreview> {
    import_preview_with_budget_and_notes_and_observer(
        bytes,
        selected_scene,
        cancelled,
        budget,
        notes,
        None,
    )
    .await
}
#[cfg(not(target_arch = "wasm32"))]
pub(crate) async fn import_preview_with_budget_and_notes_and_observer(
    bytes: &[u8],
    selected_scene: Option<u32>,
    cancelled: &dyn Fn() -> bool,
    budget: &CpuBudget,
    notes: &[String],
    observer: Option<&dyn Fn(SourceEvent)>,
) -> TraceResult<ImportedPreview> {
    import_preview_impl(
        bytes,
        selected_scene,
        cancelled,
        Some(budget),
        notes,
        observer,
    )
    .await
}
async fn import_preview_impl(
    bytes: &[u8],
    selected_scene: Option<u32>,
    cancelled: &dyn Fn() -> bool,
    budget: Option<&CpuBudget>,
    notes: &[String],
    observer: Option<&dyn Fn(SourceEvent)>,
) -> TraceResult<ImportedPreview> {
    emit(observer, SourceEvent::Begin(SourcePhase::CanonicalImport));
    if bytes.len() > MAX_INPUT_BYTES || bytes.get(..4) != Some(b"glTF".as_slice()) {
        return Err("expected a self-contained GLB up to 64 MiB".into());
    }
    // Admit the importer's raw Value tree before its first parse. The separately
    // typed glTF document, ImportDraft and validation scratch remain additional
    // working sets; the formal Meter is not a whole-allocation peak proof.
    // This scan also refuses internal serde keys that recursively expand strings.
    let raw_json_upper =
        crate::cpu_json::peak_upper(crate::source_camera::json_bytes(bytes)?, cancelled)?;
    let import_json_phase = budget
        .map(|b| b.reserve(raw_json_upper).map_err(|e| e.to_string()))
        .transpose()?;
    let mut options = ImportOptions::new("raytrace.readonly", "model.glb");
    options.selected_scene = selected_scene;
    options.limits.max_root_bytes = MAX_INPUT_BYTES as u64;
    options.limits.max_input_bytes = MAX_INPUT_BYTES as u64;
    options.limits.max_json_bytes = 4 * 1024 * 1024;
    options.limits.max_decoded_bytes = MAX_DECODED_BYTES;
    options.limits.max_output_bytes = 256 * 1024 * 1024;
    options.limits.max_working_bytes = 256 * 1024 * 1024;
    options.limits.max_indices = 600_000;
    options.limits.max_vertices = 600_000;
    options.limits.max_assets = 1024;
    options.limits.max_objects = 4096;
    options.limits.max_image_dimension = 4096;
    options.limits.max_image_pixels = 4_194_304;
    let mut sink = MemorySink::new(budget)?;
    let mut ids = SystemIdGenerator;
    let draft = cell_3d_tools::import_static_gltf(
        bytes,
        &options,
        &mut NoExternal,
        &mut sink,
        &mut ids,
        &ImportControl::new(cancelled),
    )
    .await
    .map_err(|e| e.to_string())?;
    // Parsed/raw is private to the completed importer future and is now gone.
    drop(import_json_phase);
    if cancelled() {
        return Err("GLB import cancelled".into());
    }
    // Optional material extensions may be representational losses in Cell's importer. The
    // experiment refuses such files instead of claiming its image preserves their appearance.
    let losses: Vec<_> = draft
        .outcomes
        .iter()
        .flat_map(|o| &o.losses)
        .filter(|l| l.feature.starts_with("KHR_") || l.feature.starts_with("EXT_"))
        .map(|l| format!("{}: {}", l.feature, l.description))
        .collect();
    if !losses.is_empty() {
        return Err(format!("unsupported GLB extensions: {}", losses.join("; ")));
    }
    let identities: BTreeMap<_, _> = draft
        .assets
        .iter()
        .map(|a| {
            (
                a.key.clone(),
                (ids.generate::<AssetId>(), ids.generate::<AssetRevisionId>()),
            )
        })
        .collect();
    // Locals drop in reverse declaration order: failed/cancelled imports must
    // destroy direct container metadata before refunding its reservation.
    let mut containers = sink.containers;
    let mut source = FrozenResources {
        assets: BTreeMap::new(),
        models: BTreeMap::new(),
        blocks: sink.blocks,
        primitives: BTreeMap::new(),
        mips: BTreeMap::new(),
        payload_bytes: 0,
    };
    let mut model_id = None;
    for asset in &draft.assets {
        if cancelled() {
            return Err("GLB import cancelled".into());
        }
        let is_model = matches!(asset.document.data, ResourceDraftData::Model(_));
        let mut phase = budget
            .map(|b| {
                let heap = layout::resolved_heap_upper(&asset.document.data)?;
                let direct = if is_model {
                    layout::add(
                        std::mem::size_of::<Versioned<ModelAsset>>() + layout::ARC_HEADER,
                        layout::inserted_node::<AssetId, Arc<Versioned<ModelAsset>>>(
                            source.models.len(),
                        )?,
                    )?
                } else {
                    layout::inserted_node::<AssetId, (AssetRevisionId, AssetData)>(
                        source.assets.len(),
                    )?
                };
                b.reserve(layout::add(heap, direct)?)
                    .map_err(|e| e.to_string())
            })
            .transpose()?;
        let bindings = asset
            .bindings
            .iter()
            .map(|(role, key)| {
                identities
                    .get(key)
                    .map(|(asset, _)| {
                        (
                            role.clone(),
                            AssetRef {
                                asset: *asset,
                                revision: None,
                            },
                        )
                    })
                    .ok_or_else(|| "unresolved import binding".to_owned())
            })
            .collect::<TraceResult<BTreeMap<_, _>>>()?;
        let doc = asset
            .document
            .resolve(&bindings)
            .map_err(|e| e.to_string())?;
        let (id, revision) = identities[&asset.key];
        if matches!(doc.data, AssetData::Model(_)) {
            if model_id.is_some() {
                return Err("multiple model roots are not supported".into());
            }
            model_id = Some(ResourceVersion {
                asset: id,
                revision,
            });
        }
        if let AssetData::Model(model) = doc.data {
            let model = Arc::new(Versioned {
                version: ResourceVersion {
                    asset: id,
                    revision,
                },
                document: model,
            });
            if let Some(p) = &mut phase {
                p.bind_arc(
                    &model,
                    layout::add(
                        std::mem::size_of::<Versioned<ModelAsset>>() + layout::ARC_HEADER,
                        layout::model_heap(&model.document)?,
                    )?,
                )
                .map_err(|e| e.to_string())?;
            }
            source.models.insert(id, model);
        } else {
            source.assets.insert(id, (revision, doc.data));
        }
        if let Some(p) = phase {
            containers
                .as_mut()
                .unwrap()
                .merge(p)
                .map_err(|e| e.to_string())?;
        }
    }
    let version = model_id.ok_or("GLB produced no Model")?;
    let model = source
        .models
        .get(&version.asset)
        .ok_or("missing imported Model")?
        .clone();
    emit(observer, SourceEvent::Begin(SourcePhase::SourceMetadata));
    let mut metadata_phase = budget
        .map(|b| {
            b.reserve(crate::source_camera::metadata_output_upper()?)
                .map_err(|e| e.to_string())
        })
        .transpose()?;
    let metadata = Arc::new(if let Some(budget) = budget {
        crate::source_camera::from_import_with_budget(
            bytes,
            &draft,
            &model.document,
            cancelled,
            budget,
        )?
    } else {
        crate::source_camera::from_import(bytes, &draft, &model.document, cancelled)?
    });
    if let Some(p) = &mut metadata_phase {
        p.bind_arc(&metadata, crate::source_camera::metadata_layout(&metadata)?)
            .map_err(|e| e.to_string())?;
    }
    drop(metadata_phase);
    emit(
        observer,
        SourceEvent::End(SourcePhase::SourceMetadata, SourceOutcome::Success),
    );
    if model.document.skinning.is_some() {
        return Err(
            "skinned models require explicit frozen-pose geometry; first version is static".into(),
        );
    }
    emit(observer, SourceEvent::Begin(SourcePhase::Projection));
    let mut projection_phase = budget
        .map(|b| {
            b.reserve(layout::projection_output_peak(&model.document)?)
                .map_err(|e| e.to_string())
        })
        .transpose()?;
    let projection = Arc::new(
        project_static_model(&model, ProjectionLimits::default(), cancelled)
            .map_err(|e| e.to_string())?,
    );
    if let Some(p) = &mut projection_phase {
        p.bind_arc(&projection, layout::projection_layout(&projection)?)
            .map_err(|e| e.to_string())?;
    }
    drop(projection_phase);
    emit(
        observer,
        SourceEvent::End(SourcePhase::Projection, SourceOutcome::Success),
    );
    prepare_verified_resources(
        &mut source,
        &model,
        &projection,
        budget,
        &mut containers,
        cancelled,
        observer,
    )?;
    emit(observer, SourceEvent::Begin(SourcePhase::TraceAdaptation));
    let allocation = TraceAllocation::new(&source, &projection, &draft, notes, cancelled)?;
    let mut trace_phase = budget
        .map(|b| {
            b.reserve(allocation.output_upper)
                .map_err(|e| e.to_string())
        })
        .transpose()?;
    let mut result = trace_from_projection_allocated(
        &model,
        &projection,
        &source,
        Some(&allocation),
        cancelled,
    )?;
    result.name = draft.prefab.name;
    for warning in draft.warnings {
        result
            .diagnostics
            .push(diagnostic_pair(&warning.code, &warning.message)?);
    }
    for loss in draft.outcomes.into_iter().flat_map(|o| o.losses) {
        result
            .diagnostics
            .push(diagnostic_pair(&loss.feature, &loss.description)?);
    }
    for note in notes {
        if cancelled() {
            return Err("GLB diagnostic copy cancelled".into());
        }
        result.diagnostics.push(copy_text(note)?);
    }
    let result = Arc::new(result);
    if let Some(p) = &mut trace_phase {
        p.bind_arc(
            &result,
            layout::add(
                crate::cpu_scene::retained_scene_bytes(&result)?,
                layout::ARC_HEADER,
            )?,
        )
        .map_err(|e| e.to_string())?;
    }
    drop(trace_phase);
    emit(
        observer,
        SourceEvent::End(SourcePhase::TraceAdaptation, SourceOutcome::Success),
    );
    let resources = Arc::new(source);
    if let Some(p) = &mut containers {
        p.bind_arc(&resources, resources.direct_layout_bytes()?)
            .map_err(|e| e.to_string())?;
    }
    drop(containers);
    let mut preview_phase = budget
        .map(|b| {
            b.reserve(std::mem::size_of::<CanonicalPreview>() + layout::ARC_HEADER)
                .map_err(|e| e.to_string())
        })
        .transpose()?;
    let canonical = Arc::new(CanonicalPreview {
        resources,
        model,
        projection,
    });
    if let Some(p) = &mut preview_phase {
        p.bind_arc(
            &canonical,
            std::mem::size_of::<CanonicalPreview>() + layout::ARC_HEADER,
        )
        .map_err(|e| e.to_string())?;
    }
    emit(
        observer,
        SourceEvent::End(SourcePhase::CanonicalImport, SourceOutcome::Success),
    );
    Ok(ImportedPreview {
        scene: result,
        source: metadata,
        canonical,
    })
}

struct TraceAllocation {
    meshes: usize,
    instances: usize,
    materials: usize,
    textures: usize,
    lights: usize,
    diagnostics: usize,
    output_upper: usize,
}
impl TraceAllocation {
    fn new(
        source: &FrozenResources,
        projection: &ModelProjection,
        draft: &cell_3d_tools::ImportDraft,
        notes: &[String],
        cancelled: &dyn Fn() -> bool,
    ) -> TraceResult<Self> {
        use std::mem::size_of;
        let meshes = source.primitives.len();
        let instances = projection.draws.len();
        let textures = source.mips.len();
        let mut materials = 1;
        let mut fixed_diagnostics = 1;
        let mut heap = draft.prefab.name.capacity();
        for (key, proof) in &source.primitives {
            if cancelled() {
                return Err("Trace layout scan cancelled".into());
            }
            heap = layout::add(
                heap,
                crate::cpu_scene::geometry_bytes(proof, true, cancelled)?,
            )?;
            heap = layout::add(heap, key.primitive.as_str().len())?;
        }
        for proof in source.mips.values() {
            if cancelled() {
                return Err("Trace texture layout scan cancelled".into());
            }
            heap = layout::add(
                heap,
                layout::multiply(proof.len(), size_of::<DecodedTextureMip>())?,
            )?;
            for mip in proof.iter() {
                heap = layout::add(heap, mip.capacity_bytes() as usize)?;
            }
        }
        for (_, asset) in source.assets.values() {
            if cancelled() {
                return Err("Trace material layout scan cancelled".into());
            }
            if let AssetData::Material(m) = asset {
                materials = layout::add(materials, 1)?;
                if matches!(m.alpha, AlphaMode::Blend) {
                    fixed_diagnostics = layout::add(fixed_diagnostics, 1)?;
                }
                for binding in &m.textures {
                    if binding.usage == TextureUsage::Occlusion {
                        fixed_diagnostics = layout::add(fixed_diagnostics, 1)?;
                    }
                }
            }
        }
        let model = source
            .models
            .values()
            .next()
            .ok_or("Trace source has no model")?;
        let lights = model
            .document
            .lighting
            .as_ref()
            .map_or(0, |l| l.bindings.len());
        let mut diagnostics = fixed_diagnostics;
        heap = layout::add(heap, layout::multiply(materials, 32)?)?;
        heap = layout::add(heap, layout::multiply(fixed_diagnostics, 256)?)?;
        for warning in &draft.warnings {
            diagnostics = layout::add(diagnostics, 1)?;
            heap = layout::add(
                heap,
                layout::add(layout::add(warning.code.len(), warning.message.len())?, 2)?,
            )?;
        }
        for loss in draft.outcomes.iter().flat_map(|o| &o.losses) {
            diagnostics = layout::add(diagnostics, 1)?;
            heap = layout::add(
                heap,
                layout::add(layout::add(loss.feature.len(), loss.description.len())?, 2)?,
            )?;
        }
        diagnostics = layout::add(diagnostics, notes.len())?;
        for note in notes {
            heap = layout::add(heap, note.len())?;
        }
        let mut output_upper =
            size_of::<TraceScene>() + layout::ARC_HEADER + size_of::<[f32; 3]>() + 32;
        for (count, slot) in [
            (meshes, size_of::<TraceMesh>()),
            (instances, size_of::<TraceInstance>()),
            (materials, size_of::<TraceMaterial>()),
            (textures, size_of::<TraceTexture>()),
            (lights, size_of::<TraceLight>()),
            (diagnostics, size_of::<String>()),
        ] {
            output_upper = layout::add(output_upper, layout::multiply(count, slot)?)?;
        }
        output_upper = layout::add(output_upper, heap)?;
        Ok(Self {
            meshes,
            instances,
            materials,
            textures,
            lights,
            diagnostics,
            output_upper,
        })
    }
}
fn copy_text(text: &str) -> TraceResult<String> {
    let mut result = String::new();
    result
        .try_reserve_exact(text.len())
        .map_err(|_| "Trace text allocation failed")?;
    result.push_str(text);
    Ok(result)
}
fn diagnostic_pair(code: &str, message: &str) -> TraceResult<String> {
    let mut result = String::new();
    result
        .try_reserve_exact(layout::add(layout::add(code.len(), message.len())?, 2)?)
        .map_err(|_| "Trace diagnostic allocation failed")?;
    result.push_str(code);
    result.push_str(": ");
    result.push_str(message);
    Ok(result)
}
/// Consumes the caller's frozen, authorized canonical resource set; never reads a Project head.
pub fn from_model(
    model: &Versioned<ModelAsset>,
    source: &dyn SceneRenderSource,
) -> TraceResult<TraceScene> {
    from_model_with_cancel(model, source, &|| false)
}
pub fn from_model_with_cancel(
    model: &Versioned<ModelAsset>,
    source: &dyn SceneRenderSource,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<TraceScene> {
    if model.document.skinning.is_some() {
        return Err(
            "skinned models require explicit frozen-pose geometry; first version is static".into(),
        );
    }
    let projection = project_static_model(model, ProjectionLimits::default(), cancelled)
        .map_err(|e| e.to_string())?;
    trace_from_projection(model, &projection, source, cancelled)
}
fn trace_from_projection(
    model: &Versioned<ModelAsset>,
    projection: &ModelProjection,
    source: &dyn SceneRenderSource,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<TraceScene> {
    trace_from_projection_allocated(model, projection, source, None, cancelled)
}
fn trace_from_projection_allocated(
    model: &Versioned<ModelAsset>,
    projection: &ModelProjection,
    source: &dyn SceneRenderSource,
    allocation: Option<&TraceAllocation>,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<TraceScene> {
    let mut result = TraceScene {
        name: "Imported model".into(),
        ..Default::default()
    };
    if let Some(a) = allocation {
        result
            .meshes
            .try_reserve_exact(a.meshes)
            .map_err(|_| "Trace meshes allocation failed")?;
        result
            .instances
            .try_reserve_exact(a.instances)
            .map_err(|_| "Trace instances allocation failed")?;
        result
            .materials
            .try_reserve_exact(a.materials)
            .map_err(|_| "Trace materials allocation failed")?;
        result
            .textures
            .try_reserve_exact(a.textures)
            .map_err(|_| "Trace textures allocation failed")?;
        result
            .lights
            .try_reserve_exact(a.lights)
            .map_err(|_| "Trace lights allocation failed")?;
        result
            .diagnostics
            .try_reserve_exact(a.diagnostics)
            .map_err(|_| "Trace diagnostics allocation failed")?;
    }
    result.materials.push(TraceMaterial {
        name: "Default material".into(),
        base_color: [1.; 4],
        metallic: 0.,
        roughness: 0.8,
        ..Default::default()
    });
    let mut meshes = BTreeMap::<LocalId, usize>::new();
    let mut materials = BTreeMap::<ResourceVersion, usize>::new();
    let mut textures = BTreeMap::<ResourceVersion, usize>::new();
    let mut decoded = 0u64;
    for draw in &projection.draws {
        if cancelled() {
            return Err("model adaptation cancelled".into());
        }
        if draw.skin_palette.is_some() {
            return Err("skinned draw cannot be silently flattened".into());
        }
        let mesh = if let Some(i) = meshes.get(&draw.geometry.primitive) {
            *i
        } else {
            let budget = model
                .document
                .primitive_output_bytes(&draw.geometry.primitive)
                .map_err(|e| e.to_string())?;
            decoded = decoded
                .checked_add(budget)
                .ok_or("decode budget overflow")?;
            if decoded > MAX_DECODED_BYTES {
                return Err("decoded model budget exceeded".into());
            }
            let geometry = if let Some(verified) = source.decoded_primitive(&draw.geometry) {
                if verified.fingerprint()
                    != model
                        .document
                        .primitive_fingerprint(&draw.geometry.primitive)
                        .map_err(|e| e.to_string())?
                {
                    return Err("frozen primitive proof does not match Model".into());
                }
                (*verified).clone()
            } else {
                model
                    .document
                    .decode_primitive(&draw.geometry.primitive, budget, |b| source.block(b))
                    .map_err(|e| e.to_string())?
            };
            let i = result.meshes.len();
            result.meshes.push(TraceMesh {
                name: draw.geometry.primitive.as_str().into(),
                geometry,
            });
            meshes.insert(draw.geometry.primitive.clone(), i);
            i
        };
        let material = if let Some(reference) = draw.material {
            let version = resolve(source, reference)?;
            if let Some(index) = materials.get(&version) {
                *index
            } else {
                let canonical = source.material(version).ok_or("missing frozen Material")?;
                let adapted = adapt_material(
                    canonical,
                    source,
                    &mut textures,
                    &mut result,
                    &mut decoded,
                    cancelled,
                )?;
                let index = result.materials.len();
                result.materials.push(adapted);
                materials.insert(version, index);
                index
            }
        } else {
            0
        };
        let columns = draw.world.columns();
        let mut world = IDENTITY;
        for c in 0..4 {
            world[c][..3].copy_from_slice(&columns[c]);
        }
        result.instances.push(TraceInstance {
            mesh,
            material,
            world,
        });
    }
    add_model_lights(&model.document, &mut result, cancelled)?;
    if let Some(bounds) = projection.bounds {
        let extent: [f64; 3] = std::array::from_fn(|i| bounds.max[i] - bounds.min[i]);
        if bounds
            .min
            .iter()
            .chain(bounds.max.iter())
            .any(|v| !v.is_finite())
            || extent.iter().any(|v| !v.is_finite() || *v < 0.)
        {
            return Err("invalid model bounds for default camera fitting".into());
        }
        let center: [f64; 3] = std::array::from_fn(|i| bounds.min[i] + extent[i] * 0.5);
        let direction: [f64; 3] = [1.5, 0.85, 2.8];
        let length = direction.iter().map(|v| v * v).sum::<f64>().sqrt();
        let back = direction.map(|v| v / length);
        let horizontal_length = (back[0] * back[0] + back[2] * back[2]).sqrt();
        let right = [
            back[2] / horizontal_length,
            0.,
            -back[0] / horizontal_length,
        ];
        let up = [
            back[1] * right[2] - back[2] * right[1],
            back[2] * right[0] - back[0] * right[2],
            back[0] * right[1] - back[1] * right[0],
        ];
        let tangent = 20.0f64.to_radians().tan();
        let mut distance = 0.0f64;
        // Square default viewport: fit all model AABB corners in both camera axes.
        // This keeps the current viewing direction without a bounding-sphere margin
        // that leaves elongated models unnecessarily small. Stage bounds are not used.
        for corner in 0..8 {
            let delta: [f64; 3] = std::array::from_fn(|i| {
                if corner & (1 << i) == 0 {
                    -extent[i] * 0.5
                } else {
                    extent[i] * 0.5
                }
            });
            let dot = |axis: [f64; 3]| (0..3).map(|i| delta[i] * axis[i]).sum::<f64>();
            distance = distance.max(dot(back) + dot(right).abs() / tangent);
            distance = distance.max(dot(back) + dot(up).abs() / tangent);
        }
        distance = (distance * 1.1).max(1e-4);
        let position: [f32; 3] = std::array::from_fn(|i| (center[i] + back[i] * distance) as f32);
        if position.iter().any(|v| !v.is_finite()) {
            return Err("fitted model camera exceeds f32 range".into());
        }
        result.default_camera = TraceCamera {
            position,
            target: center.map(|x| x as f32),
            up: [0., 1., 0.],
            fov_y: 40.,
            ..TraceCamera::default()
        };
    }
    result.diagnostics.push(
        "Static self-contained source: no animation, skinning, glass or MatCap conversion.".into(),
    );
    Ok(result)
}
fn resolve(source: &dyn SceneRenderSource, r: AssetRef) -> TraceResult<ResourceVersion> {
    let v = source
        .resolve(&r)
        .ok_or("missing frozen resource revision")?;
    if v.asset != r.asset || r.revision.is_some_and(|rev| rev != v.revision) {
        return Err("resource resolver changed exact identity".into());
    }
    Ok(v)
}
fn adapt_material(
    c: &MaterialAsset,
    source: &dyn SceneRenderSource,
    textures: &mut BTreeMap<ResourceVersion, usize>,
    scene: &mut TraceScene,
    decoded: &mut u64,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<TraceMaterial> {
    let mut m = render::pathtrace::material_input::map_material(c, |binding| {
        if cancelled() {
            return Err("texture adaptation cancelled".into());
        }
        let version = resolve(source, binding.texture)?;
        let index = if let Some(i) = textures.get(&version) {
            *i
        } else {
            let t = source.texture(version).ok_or("missing frozen texture")?;
            t.validate().map_err(|e| e.to_string())?;
            if t.format != cell_3d::asset::PixelFormat::Rgba8Unorm {
                return Err(format!(
                    "texture {version:?} ({:?}): RGBA16F is unsupported for this pathtrace material profile",
                    binding.usage
                ));
            }
            let bytes = t.mips.iter().try_fold(0u64, |sum, mip| {
                sum.checked_add(mip.width as u64 * mip.height as u64 * 4)
                    .ok_or("texture byte overflow")
            })?;
            *decoded = decoded.checked_add(bytes).ok_or("texture byte overflow")?;
            let base = t.mips.first().ok_or("texture without base mip")?;
            let base_bytes = base.width as u64 * base.height as u64 * 4;
            if *decoded > MAX_DECODED_BYTES
                || base_bytes > 16 * 1024 * 1024
                || bytes > 32 * 1024 * 1024
            {
                return Err("texture decode budget exceeded".into());
            }
            let proof = source.decoded_mips(version);
            if let Some(verified) = &proof {
                if verified.fingerprint() != t.mip_fingerprint().map_err(|e| e.to_string())? {
                    return Err("frozen mip proof does not match Texture".into());
                }
            }
            let mut mips = Vec::new();
            mips.try_reserve_exact(t.mips.len())
                .map_err(|_| "texture chain allocation failed")?;
            for level in 0..t.mips.len() {
                if cancelled() {
                    return Err("texture adaptation cancelled".into());
                }
                let image = if let Some(verified) = &proof {
                    verified
                        .get(level)
                        .ok_or("frozen texture proof has missing mip")?
                        .as_ref()
                        .clone()
                } else {
                    t.decode_mip(level, bytes, |b| source.block(b))
                        .map_err(|e| e.to_string())?
                };
                mips.push(image);
            }
            let i = scene.textures.len();
            scene.textures.push(TraceTexture::Authored { mips });
            textures.insert(version, i);
            i
        };
        Ok(index)
    })?;
    m.name = "GLB PBR".into();
    if m.alpha_blend {
        scene.diagnostics.push("Alpha Blend uses stochastic coverage; this does not simulate glass refraction or volume transmission.".into());
    }
    if c.textures
        .iter()
        .any(|binding| binding.usage == TextureUsage::Occlusion)
    {
        scene.diagnostics.push(
            "Occlusion texture intentionally omitted: paths compute geometric indirect occlusion."
                .into(),
        );
    }
    Ok(m)
}
fn add_model_lights(
    model: &ModelAsset,
    scene: &mut TraceScene,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<()> {
    let Some(lighting) = &model.lighting else {
        return Ok(());
    };
    let targets: Vec<_> = lighting
        .bindings
        .iter()
        .map(|binding| binding.node.clone())
        .collect();
    let worlds = crate::source_camera::canonical_worlds(model, &targets, cancelled)?;
    for binding in &lighting.bindings {
        let w = *worlds.get(&binding.node).ok_or("light node missing")?;
        let p = w.transform_point([0.; 3]).map(|x| x as f32);
        let direction = w.transform_vector([0., 0., -1.]).map(|x| x as f32);
        let light = &lighting
            .lights
            .iter()
            .find(|l| l.id == binding.light)
            .ok_or("light declaration missing")?
            .light;
        use cell_3d::light::PunctualLight as L;
        let rgb = light.color().map(|v| (v * light.intensity()) as f32);
        scene.lights.push(match light {
            L::Point { range_meters, .. } => TraceLight::Point {
                position: p,
                intensity: rgb,
                range: range_meters.map(|x| x as f32),
            },
            L::Directional { .. } => TraceLight::Directional {
                direction,
                radiance: rgb,
            },
            L::Spot {
                range_meters,
                inner_cone_angle_rad,
                outer_cone_angle_rad,
                ..
            } => TraceLight::Spot {
                position: p,
                direction,
                intensity: rgb,
                range: range_meters.map(|x| x as f32),
                inner_angle: *inner_cone_angle_rad as f32,
                outer_angle: *outer_cone_angle_rad as f32,
            },
        });
    }
    Ok(())
}

/// Reads only a Radiance HDR byte stream, with dimensions checked before float allocation.
pub fn import_hdr(bytes: &[u8]) -> TraceResult<TraceEnvironment> {
    crate::environment_decode::import_hdr(bytes)
}

#[cfg(test)]
mod hdr_material_tests {
    use super::*;
    #[test]
    fn hdr_material_refusal_precedes_rgba8_budget_or_decode_without_a_mip_proof() {
        let mut ids = SystemIdGenerator;
        let version = ResourceVersion {
            asset: ids.generate::<AssetId>(),
            revision: ids.generate::<AssetRevisionId>(),
        };
        // Logical >32MiB RGBA8 old-budget limit, with no payload/proof. Metadata
        // is valid; the consumer must report format+source rather than budget.
        let texture = TextureAsset {
            encoding: cell_3d::asset::TextureEncoding::Raw,
            format: PixelFormat::Rgba16Float,
            origin: PixelOrigin::TopLeft,
            blocks: vec![DataBlock {
                role: "pixels".into(),
                blob: BlobId::for_bytes(b"unread-payload"),
                len: 4 * 1024 * 1024,
            }],
            mips: vec![TextureMip {
                width: 4096,
                height: 4096,
                chunks: (0..32)
                    .map(|_| BlobSpan {
                        role: "pixels".into(),
                        offset: 0,
                        len: 4 * 1024 * 1024,
                    })
                    .collect(),
            }],
        };
        texture.validate().unwrap();
        let source = FrozenResources {
            assets: BTreeMap::from([(
                version.asset,
                (version.revision, AssetData::Texture(texture)),
            )]),
            models: Default::default(),
            blocks: Default::default(),
            primitives: Default::default(),
            mips: Default::default(),
            payload_bytes: 0,
        };
        let material = MaterialAsset {
            model: MaterialModel::Pbr {
                base_color: [1.; 4],
                metallic: 0.,
                roughness: 0.5,
                emissive: [0.; 3],
                normal_scale: 1.,
                occlusion_strength: 1.,
                extensions: cell_3d::asset::PbrExtensions::NEUTRAL,
            },
            alpha: AlphaMode::Opaque,
            double_sided: false,
            textures: vec![TextureBinding {
                id: LocalId::new("base").unwrap(),
                texture: AssetRef {
                    asset: version.asset,
                    revision: Some(version.revision),
                },
                usage: TextureUsage::BaseColor,
                color_space: ColorSpace::Srgb,
                channels: TextureChannels::Rgba,
                uv_set: 0,
                transform: TextureTransform {
                    offset: [0.; 2],
                    scale: [1.; 2],
                    rotation: 0.,
                },
                sampler: Sampler {
                    wrap_u: WrapMode::Repeat,
                    wrap_v: WrapMode::Repeat,
                    min: FilterMode::Linear,
                    mag: FilterMode::Linear,
                    mip: None,
                },
            }],
        };
        let mut scene = TraceScene::default();
        let mut decoded = 0;
        let mut indices = BTreeMap::new();
        let error = adapt_material(
            &material,
            &source,
            &mut indices,
            &mut scene,
            &mut decoded,
            &|| false,
        )
        .unwrap_err();
        assert!(
            error.contains("RGBA16F is unsupported")
                && error.contains("BaseColor")
                && error.contains(&format!("{version:?}")),
            "{error}"
        );
        assert_eq!(decoded, 0);
        assert!(scene.textures.is_empty() && indices.is_empty());
    }
}

#[cfg(test)]
mod pbr_extension_tests {
    use super::*;
    #[test]
    fn extensions_are_preserved_and_missing_specular_resources_are_rejected() {
        let source = FrozenResources {
            assets: Default::default(),
            models: Default::default(),
            blocks: Default::default(),
            primitives: Default::default(),
            mips: Default::default(),
            payload_bytes: 0,
        };
        let mut material = MaterialAsset {
            model: MaterialModel::Pbr {
                base_color: [1.; 4],
                metallic: 1.,
                roughness: 0.5,
                emissive: [0.; 3],
                normal_scale: 1.,
                occlusion_strength: 1.,
                extensions: Default::default(),
            },
            alpha: AlphaMode::Opaque,
            double_sided: false,
            textures: vec![],
        };
        let mut scene = TraceScene::default();
        let mut textures = BTreeMap::new();
        let mut decoded = 0;
        for extension in [
            PbrExtensions {
                ior: 0.,
                ..Default::default()
            },
            PbrExtensions {
                specular_weight: 0.,
                ..Default::default()
            },
            PbrExtensions {
                specular_color: [2.; 3],
                ..Default::default()
            },
        ] {
            let MaterialModel::Pbr { extensions, .. } = &mut material.model else {
                panic!()
            };
            *extensions = extension;
            let mapped = adapt_material(
                &material,
                &source,
                &mut textures,
                &mut scene,
                &mut decoded,
                &|| false,
            )
            .unwrap();
            assert_eq!(mapped.extensions, extension);
        }
        let MaterialModel::Pbr { extensions, .. } = &mut material.model else {
            panic!()
        };
        *extensions = Default::default();
        adapt_material(
            &material,
            &source,
            &mut textures,
            &mut scene,
            &mut decoded,
            &|| false,
        )
        .unwrap();
        let mut ids = SystemIdGenerator;
        for (usage, color_space, channels) in [
            (
                TextureUsage::SpecularWeight,
                ColorSpace::Linear,
                TextureChannels::Alpha,
            ),
            (
                TextureUsage::SpecularColor,
                ColorSpace::Srgb,
                TextureChannels::Rgb,
            ),
        ] {
            material.textures = vec![TextureBinding {
                id: LocalId::new("specular").unwrap(),
                texture: AssetRef {
                    asset: ids.generate(),
                    revision: None,
                },
                usage,
                color_space,
                channels,
                uv_set: 0,
                transform: TextureTransform {
                    offset: [0.; 2],
                    scale: [1.; 2],
                    rotation: 0.,
                },
                sampler: Sampler {
                    wrap_u: WrapMode::Repeat,
                    wrap_v: WrapMode::Repeat,
                    min: FilterMode::Linear,
                    mag: FilterMode::Linear,
                    mip: None,
                },
            }];
            assert!(
                adapt_material(
                    &material,
                    &source,
                    &mut textures,
                    &mut scene,
                    &mut decoded,
                    &|| false
                )
                .unwrap_err()
                .contains("missing frozen resource revision")
            );
        }
        assert_eq!(decoded, 0);
        assert!(textures.is_empty() && scene.textures.is_empty());
    }
}
