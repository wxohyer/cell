//! Authorized, immutable static scene input. A failed load never replaces the caller's snapshot.
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use crate::scene_read_port::{
    ProjectSceneReadPort, SceneAuthorInput, SceneProjectionCatalog, SceneReadBlob,
    SceneSnapshotReadPort, SceneSourceProvenance,
};
use cell_3d::{asset::*, document::*, projection::*};
use cell_project::{
    ProjectRevision, ProjectSessionErrorCode as Code, ProjectSessionPortError as Error,
    ProjectSessionQueryPort,
};
use cell_storage::OperationContext;
use db::{AssetId, AssetKind, BlobId, ProjectId};

#[path = "scene_load_plan.rs"]
mod load_plan;
#[path = "projection_task.rs"]
mod projection_task;
#[cfg(all(test, feature = "memory-first-authoring"))]
#[path = "scalar_author_image_tests.rs"]
mod scalar_author_image_tests;
pub use load_plan::{
    SceneLoadPlan, SceneLoadProgress, SceneLoadStepBudget, SceneResourceReadiness,
};

const OP: &str = "load 3D resource snapshot";
fn error(code: Code, message: impl Into<String>) -> Error {
    Error::new(code, OP, message)
}
fn invalid(message: impl std::fmt::Display) -> Error {
    error(Code::InvalidRequest, message.to_string())
}
fn payload_invalid(message: impl std::fmt::Display) -> Error {
    Error::new(
        Code::InvalidRequest,
        "verify 3D payload",
        message.to_string(),
    )
}

#[derive(Clone, Copy, Debug)]
pub struct SceneSnapshotLimits {
    pub max_author_bytes: u64,
    pub max_descriptor_bytes: u64,
    pub max_resource_bytes: u64,
    pub max_resources: usize,
    pub max_blocks: usize,
    pub projection: ProjectionLimits,
}
impl Default for SceneSnapshotLimits {
    fn default() -> Self {
        Self {
            max_author_bytes: 16 * 1024 * 1024,
            max_descriptor_bytes: 32 * 1024 * 1024,
            max_resource_bytes: 512 * 1024 * 1024,
            max_resources: 2048,
            max_blocks: 4096,
            projection: ProjectionLimits::default(),
        }
    }
}
/// The exact project publication and bounded operation shared by one snapshot load.
#[derive(Clone, Debug)]
pub struct SceneSnapshotRequest {
    pub project: ProjectId,
    pub revision: ProjectRevision,
    pub limits: SceneSnapshotLimits,
    pub context: OperationContext,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SceneSnapshotStats {
    pub descriptor_bytes_read: u64,
    pub resource_bytes_read: u64,
    pub reused_resource_bytes: u64,
    pub unique_resource_bytes: u64,
    /// Re-authorization reads between progressive batches, separate from the descriptor graph.
    pub authorization_bytes_read: u64,
    /// Payload identity scans performed by this loader (descriptor hashes and decoder work excluded).
    pub payload_content_hashes: u64,
    pub payload_content_hash_bytes: u64,
    /// This loader's descriptor/role checks, including Model typed streams; decoder work excluded.
    pub payload_role_validations: u64,
}
#[derive(Clone, Debug)]
pub struct SceneResourceSnapshot {
    pub project: ProjectId,
    pub project_revision: ProjectRevision,
    pub scene_asset: AssetId,
    pub author_revision: u64,
    pub author_dirty: bool,
    /// None is an explicitly unproven pure projection fixture; run input must retain Some.
    pub provenance: Option<crate::SceneSnapshotProvenance>,
    pub scene: SceneDocument,
    pub resources: SceneProjectionResources,
    pub effects: BTreeMap<ResourceVersion, Arc<cell_3d::effects::EffectAsset>>,
    /// Exact Model versions for FX proxies; these must never shadow a renderer's current Model.
    pub effect_models: BTreeMap<ResourceVersion, Arc<ModelAsset>>,
    pub materials: BTreeMap<ResourceVersion, Arc<MaterialAsset>>,
    pub textures: BTreeMap<ResourceVersion, Arc<TextureAsset>>,
    pub animations: BTreeMap<ResourceVersion, Arc<cell_3d::animation::AnimationAsset>>,
    pub gaussians: BTreeMap<ResourceVersion, Arc<cell_3d::gaussian::GaussianCloud>>,
    /// Authorized raw audio, keyed by the exact frozen resource version.
    pub audios: BTreeMap<ResourceVersion, Arc<[u8]>>,
    pub blocks: BTreeMap<BlobId, Arc<[u8]>>,
    pub current_versions: BTreeMap<AssetId, ResourceVersion>,
    pub projection: SceneProjection,
    pub stats: SceneSnapshotStats,
    pub demand: cell_3d::display::ResourceDemand,
    pub prepared: crate::PreparedResources,
    /// View residency only; never an author revision or animation time input.
    pub residency_generation: u64,
    pub readiness: BTreeMap<ResourceVersion, SceneResourceReadiness>,
}
impl SceneResourceSnapshot {
    pub fn author_provenance(&self) -> Option<&SceneSourceProvenance> {
        self.provenance.as_ref().map(|source| &source.author)
    }
    pub fn resource_provenance(&self, version: ResourceVersion) -> Option<&SceneSourceProvenance> {
        self.provenance
            .as_ref()
            .and_then(|source| source.resources.get(&version))
    }
    pub fn resource_provenances(
        &self,
    ) -> Option<&BTreeMap<ResourceVersion, SceneSourceProvenance>> {
        self.provenance.as_ref().map(|source| &source.resources)
    }
    /// Reproject a confirmed scalar Scene edit from the one session author body.
    /// The immutable Model/Material/Texture representations remain shared; callers
    /// may use this only for operations that cannot change resource references.
    /// Returned author provenance has no session cursor. Accepted session images use
    /// `with_scalar_author_image` to retain their complete author lease.
    pub fn with_scalar_author_body(
        &self,
        bytes: &[u8],
        author_revision: u64,
        author_dirty: bool,
        limits: ProjectionLimits,
    ) -> Result<Self, Error> {
        if bytes.len() as u64 > SceneSnapshotLimits::default().max_author_bytes {
            return Err(error(
                Code::BudgetExceeded,
                "Scene author body exceeds display budget",
            ));
        }
        // ProjectSession has already accepted this author body. The projection validates all
        // metadata and reuses only matching sealed generator results, so TRS edits do not remesh.
        let scene: SceneDocument = serde_json::from_slice(bytes).map_err(invalid)?;
        let mut resources = self.resources.clone();
        resources.generated = self.projection.generated.clone();
        let projection =
            project_static_scene(&scene, &resources, limits, &|| false).map_err(invalid)?;
        let mut updated = self.clone();
        updated.scene = scene;
        updated.resources.generated = projection.generated.clone();
        updated
            .prepared
            .prepare_generated(&projection)
            .map_err(editor_resources::into_project_error)?;
        updated.projection = projection;
        updated.author_revision = author_revision;
        updated.author_dirty = author_dirty;
        if let Some(source) = updated.provenance.as_mut() {
            let saved_revision = match source.author {
                SceneSourceProvenance::Published { revision, .. } => Some(revision),
                SceneSourceProvenance::Author { saved_revision, .. } => saved_revision,
            };
            source.author = SceneSourceProvenance::Author {
                project_revision: self.project_revision,
                document_revision: author_revision,
                fingerprint: BlobId::for_bytes(bytes),
                dirty: author_dirty,
                saved_revision,
                author_cursor: None,
            };
        }
        Ok(updated)
    }

    /// Reproject an accepted Scene image while retaining its exact session author lease.
    /// The caller obtains the image from the bound ProjectSession and verifies its live cursor;
    /// only scalar operations with unchanged resource references may reuse this residency.
    /// This path still decodes the complete Scene body and retains the existing snapshot stats.
    #[cfg(feature = "memory-first-authoring")]
    pub fn with_scalar_author_image(
        &self,
        image: &cell_project::ProjectSessionAuthorImage,
        limits: ProjectionLimits,
    ) -> Result<Self, Error> {
        if image.project != self.project
            || image.asset != self.scene_asset
            || image.document.domain != "cell.scene"
            || self
                .provenance
                .as_ref()
                .is_none_or(|source| source.root_domain != image.document.domain)
        {
            return Err(error(
                Code::InvalidTarget,
                "Scene author image identity or domain mismatch",
            ));
        }
        if image.published_revision != self.project_revision {
            return Err(error(
                Code::RevisionConflict,
                "Scene author image published revision mismatch",
            ));
        }
        let mut updated = self.with_scalar_author_body(
            &image.document.bytes,
            image.document.revision,
            image.document.dirty,
            limits,
        )?;
        match updated.provenance.as_mut().map(|source| &mut source.author) {
            Some(SceneSourceProvenance::Author { author_cursor, .. }) => {
                *author_cursor = Some(image.cursor);
            }
            _ => return Err(invalid("scalar projection has no Scene author provenance")),
        }
        Ok(updated)
    }

    /// Scene/Prefab v1 references float to the Catalog version frozen for this load. Explicit
    /// Material/Texture pins stay exact; multiple pinned versions can coexist. Headers are always
    /// authorized anew; only immutable verified block bytes may be reused from the prior snapshot.
    pub async fn load(
        port: &dyn ProjectSessionQueryPort,
        scene_asset: AssetId,
        request: SceneSnapshotRequest,
        previous: Option<&Self>,
    ) -> Result<Self, Error> {
        Self::load_with_demand(
            port,
            scene_asset,
            request,
            previous,
            cell_3d::display::ResourceDemand::FULL,
        )
        .await
    }

    pub async fn load_with_demand(
        port: &dyn ProjectSessionQueryPort,
        scene_asset: AssetId,
        request: SceneSnapshotRequest,
        previous: Option<&Self>,
        demand: cell_3d::display::ResourceDemand,
    ) -> Result<Self, Error> {
        Self::load_with_cache(port, scene_asset, request, previous, demand, None).await
    }

    pub async fn load_with_cache(
        port: &dyn ProjectSessionQueryPort,
        scene_asset: AssetId,
        request: SceneSnapshotRequest,
        previous: Option<&Self>,
        demand: cell_3d::display::ResourceDemand,
        cache: Option<Arc<crate::resource_cache::ResourceCache>>,
    ) -> Result<Self, Error> {
        let limits = request.limits;
        let mut plan = SceneLoadPlan::describe(port, scene_asset, request, demand, cache).await?;
        while !plan.is_complete() {
            plan.step(
                port,
                SceneLoadStepBudget {
                    max_payload_bytes: limits.max_resource_bytes,
                    max_objects: limits
                        .max_blocks
                        .saturating_add(limits.max_resources)
                        .max(1),
                },
                previous,
            )
            .await?;
        }
        plan.into_complete_snapshot()
    }
    async fn describe_plan(
        port: &dyn SceneSnapshotReadPort,
        scene_asset: AssetId,
        request: SceneSnapshotRequest,
        demand: cell_3d::display::ResourceDemand,
        cache: Option<Arc<crate::resource_cache::ResourceCache>>,
    ) -> Result<SceneLoadPlan, Error> {
        let SceneSnapshotRequest {
            project,
            revision,
            limits,
            context,
        } = request;
        context
            .check(0)
            .map_err(|e| error(Code::Cancelled, e.to_string()))?;
        check_generation(port, project, revision, context.clone()).await?;
        let mut loader = Loader {
            port,
            project,
            revision,
            limits,
            context: context.clone(),
            stats: SceneSnapshotStats::default(),
            cache: cache.clone(),
        };
        let author_source = loader.author(scene_asset).await?;
        let author = &author_source.document;
        let scene: SceneDocument = if author.document.domain == "cell.scene" {
            serde_json::from_slice(&author.document.bytes).map_err(invalid)?
        } else if author.document.domain == "cell.prefab" {
            let prefab: PrefabDocument =
                serde_json::from_slice(&author.document.bytes).map_err(invalid)?;
            prefab.validate_metadata().map_err(invalid)?;
            prefab.scene
        } else {
            return Err(invalid("author document is not a Scene or Prefab"));
        };
        check_scene_size(&scene, &limits.projection)?;
        scene.validate_metadata().map_err(invalid)?;
        validate_static_instances(&scene).map_err(invalid)?;
        let catalog = port
            .catalog_async(project, revision, context.clone())
            .await?;
        catalog.validate_at(project, revision)?;
        check_generation(port, project, revision, context.clone()).await?;
        if catalog.project_id != project {
            return Err(error(Code::InvalidTarget, "Catalog project mismatch"));
        }
        let expected_kind = if author.document.domain == "cell.prefab" {
            AssetKind::Prefab
        } else {
            AssetKind::Scene
        };
        if catalog
            .assets
            .get(&scene_asset)
            .is_none_or(|asset| asset.id != scene_asset || asset.kind != expected_kind)
        {
            return Err(invalid("author root kind does not match Catalog"));
        }
        let mut snapshot = Self {
            project,
            project_revision: revision,
            scene_asset,
            author_revision: author.document.revision,
            author_dirty: author.document.dirty,
            provenance: Some(crate::SceneSnapshotProvenance {
                root_domain: author.document.domain.clone(),
                author: author_source.provenance.clone(),
                resources: BTreeMap::new(),
            }),
            scene,
            resources: SceneProjectionResources::default(),
            effects: BTreeMap::new(),
            effect_models: BTreeMap::new(),
            materials: BTreeMap::new(),
            textures: BTreeMap::new(),
            animations: BTreeMap::new(),
            gaussians: BTreeMap::new(),
            audios: BTreeMap::new(),
            blocks: BTreeMap::new(),
            current_versions: BTreeMap::new(),
            projection: SceneProjection::default(),
            stats: SceneSnapshotStats::default(),
            demand,
            prepared: Default::default(),
            residency_generation: 0,
            readiness: BTreeMap::new(),
        };
        let mut pending = Pending::new(&catalog, limits.max_resources);
        pending.scene(&snapshot.scene)?;
        let mut payload_documents = Vec::new();
        let mut audio_resources = Vec::new();
        while let Some((version, kind)) = pending.queue.pop_front() {
            loader.check()?;
            let source = catalog
                .provenance
                .get(&version)
                .ok_or_else(|| invalid("resource projection source provenance missing"))?
                .clone();
            snapshot
                .provenance
                .as_mut()
                .unwrap()
                .resources
                .insert(version, source);
            if kind == AssetKind::Audio {
                // Raw audio is a payload, not a descriptor. Freeze its exact identity here;
                // bounded SceneLoadPlan steps authorize and read the content later.
                audio_resources.push(version);
                continue;
            }
            if matches!(&kind, AssetKind::Custom(value) if value == "gaussian-splat") {
                let (bytes, digest) = loader
                    .raw_content_payload_from_catalog(version, limits.max_resource_bytes, &catalog)
                    .await?;
                let path = &catalog.assets[&version.asset].path;
                let extension = path
                    .as_str()
                    .rsplit_once('.')
                    .map(|(_, extension)| extension)
                    .ok_or_else(|| invalid("Gaussian source has no extension"))?;
                let format = cell_3d_tools::gaussian::GaussianFormat::from_extension(extension)
                    .ok_or_else(|| invalid("Gaussian source format"))?;
                let cloud = if let Some(cache) = cache.as_ref() {
                    let bytes: Arc<[u8]> = bytes.into();
                    let proof = VerifiedBlob::verify(&bytes, digest).map_err(invalid)?;
                    let cache_format = match format {
                        cell_3d_tools::gaussian::GaussianFormat::Splat => {
                            crate::resource_cache::GaussianSourceFormat::Splat
                        }
                        cell_3d_tools::gaussian::GaussianFormat::Ply => {
                            crate::resource_cache::GaussianSourceFormat::Ply
                        }
                        cell_3d_tools::gaussian::GaussianFormat::Ksplat => {
                            crate::resource_cache::GaussianSourceFormat::Ksplat
                        }
                    };
                    let splat_capacity = cell_3d_tools::gaussian::gaussian_splat_capacity(
                        &bytes,
                        format,
                        Default::default(),
                    )
                    .map_err(invalid)?;
                    cache
                        .get_or_prepare_gaussian(
                            bytes,
                            proof,
                            cache_format,
                            splat_capacity,
                            loader.context.clone(),
                            move |bytes, context| async move {
                                context.check(0).map_err(|cause| {
                                    editor_resources::from_project_error(error(
                                        Code::Cancelled,
                                        cause.to_string(),
                                    ))
                                })?;
                                cell_3d_tools::gaussian::decode_gaussian(
                                    &bytes,
                                    format,
                                    cell_3d_tools::gaussian::GaussianDecodeLimits::default(),
                                )
                                .map_err(|cause| {
                                    editor_resources::from_project_error(invalid(cause))
                                })
                            },
                        )
                        .await
                        .map_err(editor_resources::into_project_error)?
                } else {
                    if BlobId::for_bytes(&bytes) != digest {
                        return Err(invalid(
                            "raw resource content disagrees with frozen Catalog",
                        ));
                    }
                    Arc::new(
                        cell_3d_tools::gaussian::decode_gaussian(
                            &bytes,
                            format,
                            cell_3d_tools::gaussian::GaussianDecodeLimits::default(),
                        )
                        .map_err(invalid)?,
                    )
                };
                snapshot.resources.gaussians.insert(version.asset, version);
                snapshot.gaussians.insert(version, cloud);
                continue;
            }
            let max_bytes = match kind {
                AssetKind::Prefab => limits.max_author_bytes,
                AssetKind::Animation => MAX_ANIMATION_DESCRIPTOR_BYTES as u64,
                _ => MAX_DESCRIPTOR_BYTES as u64,
            };
            let bytes = loader
                .header_from_catalog(version, max_bytes, &catalog)
                .await?;
            if kind == AssetKind::Prefab {
                let prefab: PrefabDocument = serde_json::from_slice(&bytes).map_err(invalid)?;
                check_scene_size(&prefab.scene, &limits.projection)?;
                prefab.validate_metadata().map_err(invalid)?;
                pending.scene(&prefab.scene)?;
                snapshot.resources.prefabs.insert(
                    version.asset,
                    Arc::new(Versioned {
                        version,
                        document: prefab,
                    }),
                );
                continue;
            }
            let document = loader.asset_descriptor(version, &kind, &catalog, &bytes)?;
            payload_documents.push((version, document.clone()));
            for (reference, kind) in document.references() {
                pending.push(reference, kind)?;
            }
            match document.data {
                AssetData::Effect(effect) => {
                    effect.validate_committed().map_err(invalid)?;
                    snapshot.effects.insert(version, Arc::new(effect));
                }
                AssetData::Model(document) => {
                    snapshot
                        .effect_models
                        .insert(version, Arc::new(document.clone()));
                    if catalog
                        .assets
                        .get(&version.asset)
                        .and_then(|a| a.current_revision)
                        == Some(version.revision)
                    {
                        snapshot
                            .resources
                            .models
                            .insert(version.asset, Arc::new(Versioned { version, document }));
                    }
                }
                AssetData::Material(material) => {
                    snapshot.materials.insert(version, Arc::new(material));
                }
                AssetData::Texture(texture) => {
                    snapshot.textures.insert(version, Arc::new(texture));
                }
                AssetData::Animation(animation) => {
                    snapshot.animations.insert(version, Arc::new(animation));
                }
            }
        }
        snapshot.current_versions = pending.current;
        for effect in snapshot.effects.values() {
            let version = |r: AssetRef| {
                r.revision
                    .map(|revision| ResourceVersion {
                        asset: r.asset,
                        revision,
                    })
                    .or_else(|| snapshot.current_versions.get(&r.asset).copied())
            };
            crate::effect_resources::validate(
                effect,
                |r| version(r).and_then(|v| snapshot.textures.get(&v).map(AsRef::as_ref)),
                |r| version(r).and_then(|v| snapshot.effect_models.get(&v).map(AsRef::as_ref)),
                version,
            )
            .map_err(invalid)?;
        }
        if let Some(cache) = cache.as_ref() {
            for document in std::iter::once(&snapshot.scene).chain(
                snapshot
                    .resources
                    .prefabs
                    .values()
                    .map(|prefab| &prefab.document.scene),
            ) {
                for component in document.components.values() {
                    loader.check()?;
                    if let Some(fingerprint) =
                        cell_3d::parametric::component_fingerprint(&component.kind)
                            .map_err(invalid)?
                        && let Some((generator_version, mesh)) = cache.generated_mesh(fingerprint)
                        && generator_version == cell_3d::parametric::PARAMETRIC_GENERATOR_VERSION
                    {
                        snapshot.resources.generated.insert(
                            GeneratedGeometryKey {
                                generator_version,
                                fingerprint,
                            },
                            Arc::new(cell_3d::parametric::GeneratedCurve::Tube(mesh)),
                        );
                    }
                }
            }
        }
        snapshot.projection = projection_task::prepare(
            &snapshot.scene,
            &snapshot.resources,
            limits.projection,
            &loader.context,
        )
        .await?;
        snapshot.resources.generated = snapshot.projection.generated.clone();
        snapshot.prepared.cache = cache.clone();
        snapshot
            .prepared
            .prepare_generated_cached(&snapshot.projection, &context)
            .await
            .map_err(editor_resources::into_project_error)?;
        extend_gaussian_bounds(&mut snapshot.projection, &snapshot.gaussians)?;
        let active_materials: std::collections::BTreeSet<_> = snapshot
            .projection
            .draws
            .iter()
            .filter_map(|draw| draw.material.and_then(|r| snapshot.material_version(r)))
            .collect();
        let textures = demanded_textures(
            demand,
            snapshot
                .materials
                .iter()
                .filter(|(v, _)| active_materials.contains(v))
                .map(|(_, m)| m.as_ref()),
            snapshot.effects.values().map(AsRef::as_ref),
            |r| snapshot.resolve_version(r),
        );
        let requested_textures = if demand == cell_3d::display::ResourceDemand::FULL {
            snapshot.textures.keys().copied().collect()
        } else {
            textures
        };
        // Recheck persistent Head as well as in-memory revision after all reads and cache reuse.
        // This also covers an empty scene and a provider which changes its draft without advancing.
        let final_author = loader.author(scene_asset).await?;
        if final_author != author_source {
            return Err(error(
                Code::RevisionConflict,
                "author input changed during scene load",
            ));
        }
        check_generation(port, project, revision, context.clone()).await?;
        snapshot.stats = loader.stats;
        SceneLoadPlan::new(
            snapshot,
            load_plan::SceneLoadDescriptors {
                documents: payload_documents,
                audio_resources,
                requested_textures,
            },
            catalog,
            author_source,
            limits,
            loader.context,
            cache,
        )
    }
    pub fn material_version(&self, reference: AssetRef) -> Option<ResourceVersion> {
        let version = self.resolve_version(reference)?;
        self.materials.contains_key(&version).then_some(version)
    }
    pub fn texture_version(&self, reference: AssetRef) -> Option<ResourceVersion> {
        let version = self.resolve_version(reference)?;
        self.textures.contains_key(&version).then_some(version)
    }
    fn resolve_version(&self, reference: AssetRef) -> Option<ResourceVersion> {
        match reference.revision {
            Some(revision) => Some(ResourceVersion {
                asset: reference.asset,
                revision,
            }),
            None => self.current_versions.get(&reference.asset).copied(),
        }
    }
}
fn check_scene_size(scene: &SceneDocument, limits: &ProjectionLimits) -> Result<(), Error> {
    if scene.entities.len() > limits.max_document_entities
        || scene.components.len() > limits.max_document_components
    {
        Err(error(Code::BudgetExceeded, "author document items"))
    } else {
        Ok(())
    }
}
fn projection_error(e: ProjectionError) -> Error {
    let code = match e {
        ProjectionError::Cancelled
        | ProjectionError::Parametric(cell_3d::parametric::ParametricError::Cancelled) => {
            Code::Cancelled
        }
        ProjectionError::Budget(_)
        | ProjectionError::Parametric(cell_3d::parametric::ParametricError::Budget) => {
            Code::BudgetExceeded
        }
        _ => Code::InvalidRequest,
    };
    error(code, e.to_string())
}
fn extend_gaussian_bounds(
    projection: &mut SceneProjection,
    clouds: &BTreeMap<ResourceVersion, Arc<cell_3d::gaussian::GaussianCloud>>,
) -> Result<(), Error> {
    for instance in &projection.gaussians {
        let bounds = clouds
            .get(&instance.source)
            .ok_or_else(|| invalid("projected Gaussian source is absent"))?
            .bounds;
        for mask in 0..8 {
            let point = instance.world.transform_point(std::array::from_fn(|axis| {
                if mask & (1 << axis) == 0 {
                    bounds.min[axis]
                } else {
                    bounds.max[axis]
                }
            }));
            if !point.iter().all(|value| value.is_finite()) {
                return Err(invalid("Gaussian world bounds overflow"));
            }
            match &mut projection.bounds {
                Some(output) => {
                    for (axis, coordinate) in point.iter().enumerate() {
                        output.min[axis] = output.min[axis].min(*coordinate);
                        output.max[axis] = output.max[axis].max(*coordinate);
                    }
                }
                None => {
                    projection.bounds = Some(WorldBounds {
                        min: point,
                        max: point,
                    });
                }
            }
        }
    }
    Ok(())
}
pub(crate) struct Pending<'a> {
    catalog: &'a SceneProjectionCatalog,
    max: usize,
    queue: VecDeque<(ResourceVersion, AssetKind)>,
    scheduled: BTreeMap<ResourceVersion, AssetKind>,
    current: BTreeMap<AssetId, ResourceVersion>,
}
impl<'a> Pending<'a> {
    pub(crate) fn new(catalog: &'a SceneProjectionCatalog, max: usize) -> Self {
        Self {
            catalog,
            max,
            queue: VecDeque::new(),
            scheduled: BTreeMap::new(),
            current: BTreeMap::new(),
        }
    }
    pub(crate) fn next(&mut self) -> Option<(ResourceVersion, AssetKind)> {
        self.queue.pop_front()
    }
    pub(crate) fn into_current_versions(self) -> BTreeMap<AssetId, ResourceVersion> {
        self.current
    }
    pub(crate) fn push(&mut self, reference: AssetRef, kind: AssetKind) -> Result<(), Error> {
        let version = resolve(self.catalog, reference, &kind)?;
        if reference.revision.is_none() {
            self.current.insert(reference.asset, version);
        }
        if let Some(prior) = self.scheduled.get(&version) {
            return if *prior == kind {
                Ok(())
            } else {
                Err(invalid("resource has inconsistent expected kinds"))
            };
        }
        if self.scheduled.len() >= self.max {
            return Err(error(Code::BudgetExceeded, "resource count"));
        }
        self.scheduled.insert(version, kind.clone());
        self.queue.push_back((version, kind));
        Ok(())
    }
    fn scene(&mut self, scene: &SceneDocument) -> Result<(), Error> {
        for reference in crate::effect_bindings::references(scene) {
            self.push(
                AssetRef {
                    asset: reference.asset,
                    revision: reference.pinned_revision,
                },
                reference.expected_kind.expect("typed effect reference"),
            )?;
        }

        for component in scene.components.values() {
            if let SceneComponentKind::AudioSource(source) = &component.kind {
                if let Some(clip) = source.clip {
                    self.push(clip, AssetKind::Audio)?;
                }
                continue;
            }
            if let Some(surface) =
                cell_3d::parametric::ParametricMesh::from_component(&component.kind)
                    .map(|m| m.surface().clone())
                    .or_else(|| {
                        cell_3d::parametric::ParametricCurve::from_component(&component.kind)
                            .map(|c| c.surface().clone())
                    })
                && let Some(material) = surface.material
            {
                self.push(material, AssetKind::Material)?;
            }
            let (asset, kind) = match &component.kind {
                SceneComponentKind::MeshRenderer { model, .. } => (*model, AssetKind::Model),
                SceneComponentKind::SkinnedMeshRenderer { model, .. } => (*model, AssetKind::Model),
                SceneComponentKind::PrefabInstance { prefab, .. } => (*prefab, AssetKind::Prefab),
                SceneComponentKind::Animator { clips, .. } => {
                    for clip in clips {
                        self.push(
                            AssetRef {
                                asset: *clip,
                                revision: None,
                            },
                            AssetKind::Animation,
                        )?;
                    }
                    continue;
                }
                SceneComponentKind::GaussianRenderer { source } => {
                    (*source, AssetKind::Custom("gaussian-splat".into()))
                }
                _ => continue,
            };
            self.push(
                AssetRef {
                    asset,
                    revision: None,
                },
                kind,
            )?;
            let materials: Vec<_> = match &component.kind {
                SceneComponentKind::MeshRenderer {
                    material_bindings, ..
                } => material_bindings
                    .iter()
                    .filter_map(|binding| binding.material)
                    .collect(),
                SceneComponentKind::PrefabInstance {
                    material_bindings, ..
                } => material_bindings
                    .iter()
                    .filter_map(|binding| binding.material)
                    .collect(),
                _ => Vec::new(),
            };
            for material in materials {
                self.push(material, AssetKind::Material)?;
            }
        }
        Ok(())
    }
}

fn resolve(
    catalog: &SceneProjectionCatalog,
    reference: AssetRef,
    kind: &AssetKind,
) -> Result<ResourceVersion, Error> {
    let record = catalog
        .assets
        .get(&reference.asset)
        .ok_or_else(|| error(Code::NotFound, "referenced resource is not active"))?;
    if record.id != reference.asset {
        return Err(invalid("referenced asset identity mismatch"));
    }
    if record.kind != *kind {
        return Err(invalid("referenced resource kind mismatch"));
    }
    let revision = reference
        .revision
        .or(record.current_revision)
        .ok_or_else(|| error(Code::NotFound, "resource has no saved revision"))?;
    if catalog
        .revisions
        .get(&revision)
        .is_none_or(|version| version.id != revision || version.asset_id != reference.asset)
    {
        return Err(invalid("referenced revision owner mismatch"));
    }
    Ok(ResourceVersion {
        asset: reference.asset,
        revision,
    })
}
pub(crate) async fn check_generation(
    port: &dyn SceneSnapshotReadPort,
    project: ProjectId,
    revision: ProjectRevision,
    context: OperationContext,
) -> Result<(), Error> {
    port.check_generation_async(project, revision, context)
        .await
}

fn checked_bytes(current: u64, extra: u64, max: u64) -> Result<u64, Error> {
    current
        .checked_add(extra)
        .filter(|total| *total <= max)
        .ok_or_else(|| error(Code::BudgetExceeded, "resource snapshot bytes"))
}
pub(crate) struct Loader<'a> {
    pub(crate) cache: Option<Arc<crate::resource_cache::ResourceCache>>,
    port: &'a dyn SceneSnapshotReadPort,
    project: ProjectId,
    revision: ProjectRevision,
    limits: SceneSnapshotLimits,
    context: OperationContext,
    stats: SceneSnapshotStats,
}
impl<'a> Loader<'a> {
    pub(crate) fn new(
        port: &'a dyn SceneSnapshotReadPort,
        project: ProjectId,
        revision: ProjectRevision,
        limits: SceneSnapshotLimits,
        context: OperationContext,
    ) -> Self {
        Self {
            cache: None,
            port,
            project,
            revision,
            limits,
            context,
            stats: SceneSnapshotStats::default(),
        }
    }
    pub(crate) fn stats(&self) -> SceneSnapshotStats {
        self.stats
    }
    fn total_read_bytes(&self) -> Result<u64, Error> {
        self.stats
            .descriptor_bytes_read
            .checked_add(self.stats.resource_bytes_read)
            .and_then(|bytes| bytes.checked_add(self.stats.authorization_bytes_read))
            .ok_or_else(|| error(Code::BudgetExceeded, "resource snapshot bytes"))
    }
    pub(crate) fn check(&self) -> Result<(), Error> {
        self.context.check(self.total_read_bytes()?).map_err(|e| {
            error(
                if self.context.check(0).is_err() {
                    Code::Cancelled
                } else {
                    Code::BudgetExceeded
                },
                e.to_string(),
            )
        })
    }
    fn bounded(&self, max_bytes: u64) -> Result<OperationContext, Error> {
        self.check()?;
        let remaining = self
            .context
            .byte_budget
            .unwrap_or(u64::MAX)
            .saturating_sub(self.total_read_bytes()?);
        Ok(self.context.clone().with_budget(remaining.min(max_bytes)))
    }
    async fn author(&mut self, asset: AssetId) -> Result<SceneAuthorInput, Error> {
        let max_bytes = self.limits.max_author_bytes.min(
            self.limits
                .max_descriptor_bytes
                .saturating_sub(self.stats.descriptor_bytes_read),
        );
        let context = self.bounded(max_bytes)?;
        let result = self
            .port
            .author(self.project, asset, self.revision, max_bytes, context)
            .await?;
        match &result.provenance {
            SceneSourceProvenance::Author {
                project_revision,
                document_revision,
                dirty,
                saved_revision,
                ..
            } if *project_revision != result.document.project_revision
                || *document_revision != result.document.document.revision
                || *dirty != result.document.document.dirty
                || *saved_revision != result.document.saved_revision =>
            {
                return Err(invalid("author source provenance metadata mismatch"));
            }
            SceneSourceProvenance::Published { revision, .. }
                if result.document.saved_revision != Some(*revision)
                    || result.document.document.dirty =>
            {
                return Err(invalid(
                    "published root source cannot contain an author draft",
                ));
            }
            _ => {}
        }
        if result.document.project != self.project
            || result.document.project_revision != self.revision
            || result.document.asset != asset
            || result.document.document.bytes.len() as u64 > max_bytes
            || result.provenance.content_hash()
                != BlobId::for_bytes(&result.document.document.bytes)
        {
            return Err(invalid(
                "author source response identity or provenance mismatch",
            ));
        }
        self.stats.descriptor_bytes_read = checked_bytes(
            self.stats.descriptor_bytes_read,
            result.document.document.bytes.len() as u64,
            self.limits.max_descriptor_bytes,
        )?;
        self.check()?;
        Ok(result)
    }
    /// Every header is authorized anew and bound to the frozen catalog, including cache hits.
    pub(crate) async fn header_from_catalog(
        &mut self,
        version: ResourceVersion,
        max_bytes: u64,
        catalog: &SceneProjectionCatalog,
    ) -> Result<Vec<u8>, Error> {
        let provenance = catalog
            .provenance
            .get(&version)
            .ok_or_else(|| invalid("resource has no projection source provenance"))?;
        let bytes = self.header(version, max_bytes).await?;
        if provenance.content_hash() != BlobId::for_bytes(&bytes) {
            return Err(invalid("resource descriptor provenance digest mismatch"));
        }
        let record = catalog
            .revisions
            .get(&version.revision)
            .filter(|record| record.asset_id == version.asset)
            .ok_or_else(|| invalid("resource revision owner mismatch"))?;
        let mut contents = record.blobs.iter().filter(|blob| blob.role == "content");
        let content = contents
            .next()
            .ok_or_else(|| invalid("resource has no content role"))?;
        if contents.next().is_some() {
            return Err(invalid("resource has duplicate content roles"));
        }
        if content.len != bytes.len() as u64 || content.blob != BlobId::for_bytes(&bytes) {
            return Err(invalid("resource header disagrees with frozen Catalog"));
        }
        Ok(bytes)
    }

    /// Returns bounded bytes plus the frozen Catalog digest; the sole caller
    /// must prove that digest before decoding or entering the shared cache.
    async fn raw_content_payload_from_catalog(
        &mut self,
        version: ResourceVersion,
        max_bytes: u64,
        catalog: &SceneProjectionCatalog,
    ) -> Result<(Vec<u8>, BlobId), Error> {
        let record = catalog
            .revisions
            .get(&version.revision)
            .filter(|record| record.asset_id == version.asset)
            .ok_or_else(|| invalid("raw resource revision owner mismatch"))?;
        let mut contents = record.blobs.iter().filter(|blob| blob.role == "content");
        let content = contents
            .next()
            .ok_or_else(|| invalid("raw resource has no content role"))?;
        if contents.next().is_some() || content.len > max_bytes {
            return Err(error(Code::BudgetExceeded, "raw resource content"));
        }
        let context = self.bounded(max_bytes)?;
        let response = self
            .read_response_in_context(version, "content", max_bytes, context)
            .await?;
        let audio = catalog
            .assets
            .get(&version.asset)
            .is_some_and(|record| record.kind == AssetKind::Audio);
        if content.len != response.bytes.len() as u64
            || response.blob != content.blob
            || BlobId::for_bytes(&response.bytes) != content.blob
        {
            return Err(if audio {
                payload_invalid("audio content disagrees with frozen Catalog")
            } else {
                invalid("raw resource content disagrees with frozen Catalog")
            });
        }
        let bytes = response.bytes;
        self.stats.resource_bytes_read = checked_bytes(
            self.stats.resource_bytes_read,
            bytes.len() as u64,
            self.limits.max_resource_bytes,
        )?;
        self.stats.unique_resource_bytes = checked_bytes(
            self.stats.unique_resource_bytes,
            bytes.len() as u64,
            self.limits.max_resource_bytes,
        )?;
        self.check()?;
        Ok((bytes, content.blob))
    }

    /// Shared Scene and single-resource graph decoder. Callers first authorize this resource's
    /// header, then may reuse verified immutable blocks from the same project.
    pub(crate) fn asset_descriptor(
        &mut self,
        version: ResourceVersion,
        kind: &AssetKind,
        catalog: &SceneProjectionCatalog,
        bytes: &[u8],
    ) -> Result<AssetDocument, Error> {
        self.check()?;
        let document = AssetDocument::decode(bytes).map_err(invalid)?;
        if document.kind() != *kind {
            return Err(invalid("resource envelope kind mismatch"));
        }
        let manifest = &catalog
            .revisions
            .get(&version.revision)
            .filter(|record| record.asset_id == version.asset)
            .ok_or_else(|| invalid("resource revision owner mismatch"))?
            .blobs;
        let payload: Vec<_> = manifest
            .iter()
            .filter(|block| block.role != "content")
            .cloned()
            .collect();
        // An immutable proof covers this whole read batch; payload identity and every typed use
        // are still verified individually below.
        let validated = document.validated().map_err(invalid)?;
        validated
            .validate_blob_manifest(&payload)
            .map_err(invalid)?;
        Ok(document)
    }

    pub(crate) async fn asset_payloads(
        &mut self,
        version: ResourceVersion,
        document: &AssetDocument,
        blocks: &mut BTreeMap<BlobId, Arc<[u8]>>,
        previous: Option<&BTreeMap<BlobId, Arc<[u8]>>>,
    ) -> Result<(), Error> {
        let validated = document.validated().map_err(invalid)?;
        for block in document.blobs() {
            self.asset_payload_block(version, &validated, block, blocks, previous)
                .await?;
        }
        self.check()?;
        Ok(())
    }
    fn prove_payload(
        &mut self,
        block: &DataBlock,
        bytes: &Arc<[u8]>,
    ) -> Result<VerifiedBlob, Error> {
        if bytes.len() as u64 != block.len {
            return Err(payload_invalid("blob length"));
        }
        let proof = self
            .cache
            .as_ref()
            .and_then(|cache| cache.raw_proof(block.blob, bytes));
        let proof = if let Some(proof) = proof {
            proof
        } else {
            self.stats.payload_content_hashes += 1;
            self.stats.payload_content_hash_bytes += bytes.len() as u64;
            VerifiedBlob::verify(bytes, block.blob).map_err(payload_invalid)?
        };
        Ok(proof)
    }
    fn validate_payload_use(
        &mut self,
        validated: &ValidatedAssetDocument<'_>,
        block: &DataBlock,
        proof: &VerifiedBlob,
    ) -> Result<(), Error> {
        self.stats.payload_role_validations += 1;
        validated
            .validate_proven_blob(&block.role, proof)
            .map_err(payload_invalid)
    }
    fn record_payload_hash_work(&mut self, work: &std::cell::Cell<(u64, u64)>) {
        let (count, bytes) = work.replace((0, 0));
        self.stats.payload_content_hashes += count;
        self.stats.payload_content_hash_bytes += bytes;
    }
    async fn asset_payload_block(
        &mut self,
        version: ResourceVersion,
        validated: &ValidatedAssetDocument<'_>,
        block: &DataBlock,
        blocks: &mut BTreeMap<BlobId, Arc<[u8]>>,
        previous: Option<&BTreeMap<BlobId, Arc<[u8]>>>,
    ) -> Result<(), Error> {
        self.check()?;
        if !blocks.contains_key(&block.blob) {
            if blocks.len() >= self.limits.max_blocks {
                return Err(error(Code::BudgetExceeded, "resource blocks"));
            }
            self.stats.unique_resource_bytes = checked_bytes(
                self.stats.unique_resource_bytes,
                block.len,
                self.limits.max_resource_bytes,
            )?;
            // An explicitly supplied previous allocation is an input even when a different
            // allocation is resident in the cache. Only an exact live proof can skip hashing it.
            let prior = previous.and_then(|p| p.get(&block.blob));
            let prior_proof = if let Some(bytes) = prior {
                let proof = self.prove_payload(block, bytes)?;
                self.validate_payload_use(validated, block, &proof)?;
                Some(proof)
            } else {
                None
            };
            let hash_work = std::cell::Cell::new((0, 0));
            let (bytes, proof) = if let Some(cache) = self.cache.clone() {
                let did_read = std::cell::Cell::new(false);
                let bounded = self.bounded(block.len)?;
                let result = cache
                    .get_or_prepare_raw(
                        block.blob,
                        crate::resource_cache::ResourcePrepareBudget {
                            value_bytes: block.len,
                            scratch_bytes: block.len,
                        },
                        self.context.clone(),
                        |shared| async {
                            if let Some(bytes) = prior {
                                Ok((bytes.clone(), prior_proof.as_ref().unwrap().clone()))
                            } else {
                                did_read.set(true);
                                let context = OperationContext {
                                    cancellation: shared.cancellation,
                                    ..bounded
                                };
                                self.read_proven_payload(version, block, context, &hash_work)
                                    .await
                                    .map_err(editor_resources::from_project_error)
                            }
                        },
                    )
                    .await;
                self.record_payload_hash_work(&hash_work);
                let result = result.map_err(editor_resources::into_project_error)?;
                if did_read.get() {
                    self.stats.resource_bytes_read = checked_bytes(
                        self.stats.resource_bytes_read,
                        block.len,
                        self.limits.max_resource_bytes,
                    )?;
                } else {
                    self.stats.reused_resource_bytes = checked_bytes(
                        self.stats.reused_resource_bytes,
                        block.len,
                        self.limits.max_resource_bytes,
                    )?;
                }
                result
            } else if let Some(bytes) = prior {
                self.stats.reused_resource_bytes = checked_bytes(
                    self.stats.reused_resource_bytes,
                    block.len,
                    self.limits.max_resource_bytes,
                )?;
                (bytes.clone(), prior_proof.as_ref().unwrap().clone())
            } else {
                let result = self
                    .read_proven_payload(version, block, self.bounded(block.len)?, &hash_work)
                    .await;
                self.record_payload_hash_work(&hash_work);
                let result = result?;
                self.stats.resource_bytes_read = checked_bytes(
                    self.stats.resource_bytes_read,
                    block.len,
                    self.limits.max_resource_bytes,
                )?;
                result
            };
            // Same allocation + same borrowed descriptor + same role was checked above.
            // A cache value backed by another allocation still receives its own typed validation.
            if !prior.is_some_and(|p| Arc::ptr_eq(p, &bytes)) {
                self.validate_payload_use(validated, block, &proof)?;
            }
            blocks.insert(block.blob, bytes);
        } else {
            // Shared content identity does not imply shared typed interpretation.
            let proof = self.prove_payload(block, &blocks[&block.blob])?;
            self.validate_payload_use(validated, block, &proof)?;
        }
        self.check()?;
        Ok(())
    }

    async fn header(&mut self, version: ResourceVersion, max_bytes: u64) -> Result<Vec<u8>, Error> {
        let max_bytes = max_bytes.min(
            self.limits
                .max_descriptor_bytes
                .saturating_sub(self.stats.descriptor_bytes_read),
        );
        let bytes = self.read(version, "content", max_bytes).await?;
        self.stats.descriptor_bytes_read = checked_bytes(
            self.stats.descriptor_bytes_read,
            bytes.len() as u64,
            self.limits.max_descriptor_bytes,
        )?;
        self.check()?;
        Ok(bytes)
    }
    async fn read(
        &self,
        version: ResourceVersion,
        role: &str,
        max_bytes: u64,
    ) -> Result<Vec<u8>, Error> {
        let context = self.bounded(max_bytes)?;
        self.read_in_context(version, role, max_bytes, context)
            .await
    }
    async fn read_in_context(
        &self,
        version: ResourceVersion,
        role: &str,
        max_bytes: u64,
        context: OperationContext,
    ) -> Result<Vec<u8>, Error> {
        let result = self
            .read_response_in_context(version, role, max_bytes, context)
            .await?;
        if BlobId::for_bytes(&result.bytes) != result.blob {
            return Err(if role == "content" {
                invalid("resource header integrity mismatch")
            } else {
                payload_invalid("resource payload integrity mismatch")
            });
        }
        Ok(result.bytes)
    }
    async fn read_proven_payload(
        &self,
        version: ResourceVersion,
        block: &DataBlock,
        context: OperationContext,
        hash_work: &std::cell::Cell<(u64, u64)>,
    ) -> Result<(Arc<[u8]>, VerifiedBlob), Error> {
        let result = self
            .read_response_in_context(version, &block.role, block.len, context)
            .await?;
        if result.blob != block.blob || result.bytes.len() as u64 != block.len {
            return Err(payload_invalid(
                "payload response disagrees with descriptor",
            ));
        }
        let bytes: Arc<[u8]> = Arc::from(result.bytes);
        let (count, bytes_hashed) = hash_work.get();
        hash_work.set((count + 1, bytes_hashed + bytes.len() as u64));
        let proof = VerifiedBlob::verify(&bytes, block.blob).map_err(payload_invalid)?;
        Ok((bytes, proof))
    }
    async fn read_response_in_context(
        &self,
        version: ResourceVersion,
        role: &str,
        max_bytes: u64,
        context: OperationContext,
    ) -> Result<SceneReadBlob, Error> {
        let result = self
            .port
            .read(
                self.project,
                version,
                role,
                max_bytes,
                self.revision,
                context,
            )
            .await?;
        if result.view != version || result.role != role || result.bytes.len() as u64 > max_bytes {
            return Err(invalid("resource source response identity mismatch"));
        }
        Ok(result)
    }
}

/// Merge usages only after the complete descriptor graph is authorized; queue order cannot hide
/// a Texture needed by another material. Effect images retain their independent rendering role.
pub(crate) fn demanded_textures<'a>(
    demand: cell_3d::display::ResourceDemand,
    materials: impl Iterator<Item = &'a MaterialAsset>,
    effects: impl Iterator<Item = &'a cell_3d::effects::EffectAsset>,
    resolve: impl Fn(AssetRef) -> Option<ResourceVersion>,
) -> std::collections::BTreeSet<ResourceVersion> {
    let mut result = std::collections::BTreeSet::new();
    for material in materials {
        for binding in &material.textures {
            if demand.needs_texture(material, binding.usage) {
                result.extend(resolve(binding.texture));
            }
        }
    }
    for effect in effects {
        for resource in &effect.resources {
            if resource.kind == cell_3d::effects::ResourceKind::Texture
                && let cell_3d::effects::EffectResourceSource::Asset(reference) = resource.source
            {
                result.extend(resolve(reference));
            }
        }
    }
    result
}
