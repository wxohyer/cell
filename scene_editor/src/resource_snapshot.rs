//! Authorized, immutable static scene input. A failed load never replaces the caller's snapshot.
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use cell_3d::{asset::*, document::*, projection::*};
use cell_project::{
    ProjectAuthorDocumentRequest, ProjectResourceBlobRequest, ProjectRevision,
    ProjectSessionErrorCode as Code, ProjectSessionPortError as Error, ProjectSessionQueryPort,
};
use cell_storage::OperationContext;
use db::{AssetId, AssetKind, BlobId, ProjectId, ResourceCatalog};

const OP: &str = "load scene resource snapshot";
fn error(code: Code, message: impl Into<String>) -> Error {
    Error::new(code, OP, message)
}
fn invalid(message: impl std::fmt::Display) -> Error {
    error(Code::InvalidRequest, message.to_string())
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
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SceneSnapshotStats {
    pub descriptor_bytes_read: u64,
    pub resource_bytes_read: u64,
    pub reused_resource_bytes: u64,
    pub unique_resource_bytes: u64,
}
#[derive(Clone, Debug)]
pub struct SceneResourceSnapshot {
    pub project: ProjectId,
    pub project_revision: ProjectRevision,
    pub scene_asset: AssetId,
    pub author_revision: u64,
    pub author_dirty: bool,
    pub scene: SceneDocument,
    pub resources: SceneProjectionResources,
    pub materials: BTreeMap<ResourceVersion, Arc<MaterialAsset>>,
    pub textures: BTreeMap<ResourceVersion, Arc<TextureAsset>>,
    pub animations: BTreeMap<ResourceVersion, Arc<cell_3d::animation::AnimationAsset>>,
    pub blocks: BTreeMap<BlobId, Arc<[u8]>>,
    pub current_versions: BTreeMap<AssetId, ResourceVersion>,
    pub projection: SceneProjection,
    pub stats: SceneSnapshotStats,
}
impl SceneResourceSnapshot {
    /// Scene/Prefab v1 references float to the Catalog version frozen for this load. Explicit
    /// Material/Texture pins stay exact; multiple pinned versions can coexist. Headers are always
    /// authorized anew; only immutable verified block bytes may be reused from the prior snapshot.
    pub async fn load(
        port: &dyn ProjectSessionQueryPort,
        project: ProjectId,
        scene_asset: AssetId,
        revision: ProjectRevision,
        limits: SceneSnapshotLimits,
        context: OperationContext,
        previous: Option<&Self>,
    ) -> Result<Self, Error> {
        context
            .check(0)
            .map_err(|e| error(Code::Cancelled, e.to_string()))?;
        check_generation(port, project, revision)?;
        let mut loader = Loader {
            port,
            project,
            revision,
            limits,
            context,
            stats: SceneSnapshotStats::default(),
        };
        let author = loader.author(scene_asset).await?;
        if author.document.domain != "cell.scene" {
            return Err(invalid("author document is not a Scene"));
        }
        let scene: SceneDocument =
            serde_json::from_slice(&author.document.bytes).map_err(invalid)?;
        check_scene_size(&scene, &limits.projection)?;
        scene.validate().map_err(invalid)?;
        validate_static_instances(&scene).map_err(invalid)?;
        let catalog = port.current_catalog()?;
        check_generation(port, project, revision)?;
        if catalog.project_id != project {
            return Err(error(Code::InvalidTarget, "Catalog project mismatch"));
        }
        let mut snapshot = Self {
            project,
            project_revision: revision,
            scene_asset,
            author_revision: author.document.revision,
            author_dirty: author.document.dirty,
            scene,
            resources: SceneProjectionResources::default(),
            materials: BTreeMap::new(),
            textures: BTreeMap::new(),
            animations: BTreeMap::new(),
            blocks: BTreeMap::new(),
            current_versions: BTreeMap::new(),
            projection: SceneProjection::default(),
            stats: SceneSnapshotStats::default(),
        };
        let mut pending = Pending {
            catalog: &catalog,
            max: limits.max_resources,
            queue: VecDeque::new(),
            scheduled: BTreeMap::new(),
            current: BTreeMap::new(),
        };
        pending.scene(&snapshot.scene)?;
        while let Some((version, kind)) = pending.queue.pop_front() {
            loader.check()?;
            let max_bytes = if kind == AssetKind::Prefab {
                limits.max_author_bytes
            } else {
                MAX_DESCRIPTOR_BYTES as u64
            };
            let bytes = loader.header(version, max_bytes).await?;
            let content = catalog.revisions[&version.revision]
                .blobs
                .iter()
                .find(|blob| blob.role == "content")
                .ok_or_else(|| invalid("resource has no content role"))?;
            if content.len != bytes.len() as u64 || content.blob != BlobId::for_bytes(&bytes) {
                return Err(invalid("resource header disagrees with frozen Catalog"));
            }
            if kind == AssetKind::Prefab {
                let prefab: PrefabDocument = serde_json::from_slice(&bytes).map_err(invalid)?;
                check_scene_size(&prefab.scene, &limits.projection)?;
                prefab.validate().map_err(invalid)?;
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
            let document = AssetDocument::decode(&bytes).map_err(invalid)?;
            if document.kind() != kind {
                return Err(invalid("resource envelope kind mismatch"));
            }
            let manifest = &catalog.revisions[&version.revision].blobs;
            let payload: Vec<_> = manifest
                .iter()
                .filter(|block| block.role != "content")
                .cloned()
                .collect();
            document.validate_blob_manifest(&payload).map_err(invalid)?;
            for block in document.blobs() {
                loader.check()?;
                if !snapshot.blocks.contains_key(&block.blob) {
                    if snapshot.blocks.len() >= limits.max_blocks {
                        return Err(error(Code::BudgetExceeded, "resource blocks"));
                    }
                    loader.stats.unique_resource_bytes = checked_bytes(
                        loader.stats.unique_resource_bytes,
                        block.len,
                        limits.max_resource_bytes,
                    )?;
                    let reused = previous
                        .filter(|prior| prior.project == project)
                        .and_then(|prior| prior.blocks.get(&block.blob));
                    let bytes = if let Some(bytes) = reused {
                        loader.stats.reused_resource_bytes += block.len;
                        Arc::clone(bytes)
                    } else {
                        let read = loader.read(version, &block.role, block.len).await?;
                        loader.stats.resource_bytes_read += read.len() as u64;
                        Arc::<[u8]>::from(read)
                    };
                    document
                        .validate_blob(&block.role, &bytes)
                        .map_err(invalid)?;
                    snapshot.blocks.insert(block.blob, bytes);
                } else {
                    // Sharing a digest does not exempt this descriptor's typed stream validation.
                    document
                        .validate_blob(&block.role, &snapshot.blocks[&block.blob])
                        .map_err(invalid)?;
                }
            }
            for (reference, kind) in document.references() {
                pending.push(reference, kind)?;
            }
            match document.data {
                AssetData::Model(document) => {
                    snapshot
                        .resources
                        .models
                        .insert(version.asset, Arc::new(Versioned { version, document }));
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
        snapshot.projection = project_static_scene(
            &snapshot.scene,
            &snapshot.resources,
            limits.projection,
            &|| loader.context.check(0).is_err(),
        )
        .map_err(projection_error)?;
        // Recheck persistent Head as well as in-memory revision after all reads and cache reuse.
        // This also covers an empty scene and a provider which changes its draft without advancing.
        let final_author = loader.author(scene_asset).await?;
        if final_author != author {
            return Err(error(
                Code::RevisionConflict,
                "author input changed during scene load",
            ));
        }
        check_generation(port, project, revision)?;
        snapshot.stats = loader.stats;
        Ok(snapshot)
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
        ProjectionError::Cancelled => Code::Cancelled,
        ProjectionError::Budget(_) => Code::BudgetExceeded,
        _ => Code::InvalidRequest,
    };
    error(code, e.to_string())
}
struct Pending<'a> {
    catalog: &'a ResourceCatalog,
    max: usize,
    queue: VecDeque<(ResourceVersion, AssetKind)>,
    scheduled: BTreeMap<ResourceVersion, AssetKind>,
    current: BTreeMap<AssetId, ResourceVersion>,
}
impl Pending<'_> {
    fn push(&mut self, reference: AssetRef, kind: AssetKind) -> Result<(), Error> {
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
        for component in scene.components.values() {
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
    catalog: &ResourceCatalog,
    reference: AssetRef,
    kind: &AssetKind,
) -> Result<ResourceVersion, Error> {
    let record = catalog
        .assets
        .get(&reference.asset)
        .ok_or_else(|| error(Code::NotFound, "referenced resource is not active"))?;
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
        .is_none_or(|version| version.asset_id != reference.asset)
    {
        return Err(invalid("referenced revision owner mismatch"));
    }
    Ok(ResourceVersion {
        asset: reference.asset,
        revision,
    })
}
fn check_generation(
    port: &dyn ProjectSessionQueryPort,
    project: ProjectId,
    revision: ProjectRevision,
) -> Result<(), Error> {
    let current = port.current_explorer_snapshot()?;
    if current.project_id != project {
        return Err(error(
            Code::InvalidTarget,
            "scene belongs to another project",
        ));
    }
    if current.generation != revision.value() {
        return Err(error(
            Code::RevisionConflict,
            "scene resource snapshot is stale",
        ));
    }
    Ok(())
}
fn checked_bytes(current: u64, extra: u64, max: u64) -> Result<u64, Error> {
    current
        .checked_add(extra)
        .filter(|total| *total <= max)
        .ok_or_else(|| error(Code::BudgetExceeded, "scene snapshot bytes"))
}
struct Loader<'a> {
    port: &'a dyn ProjectSessionQueryPort,
    project: ProjectId,
    revision: ProjectRevision,
    limits: SceneSnapshotLimits,
    context: OperationContext,
    stats: SceneSnapshotStats,
}
impl Loader<'_> {
    fn check(&self) -> Result<(), Error> {
        self.context
            .check(self.stats.descriptor_bytes_read + self.stats.resource_bytes_read)
            .map_err(|e| {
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
            .saturating_sub(self.stats.descriptor_bytes_read + self.stats.resource_bytes_read);
        Ok(self.context.clone().with_budget(remaining.min(max_bytes)))
    }
    async fn author(
        &mut self,
        asset: AssetId,
    ) -> Result<cell_project::ProjectAuthorDocument, Error> {
        let max_bytes = self.limits.max_author_bytes.min(
            self.limits
                .max_descriptor_bytes
                .saturating_sub(self.stats.descriptor_bytes_read),
        );
        let context = self.bounded(max_bytes)?;
        let result = self
            .port
            .read_author_document(
                ProjectAuthorDocumentRequest {
                    project: self.project,
                    asset,
                    expected_project_revision: self.revision,
                    max_bytes,
                },
                context,
            )
            .await?;
        if result.project != self.project
            || result.project_revision != self.revision
            || result.asset != asset
            || result.document.bytes.len() as u64 > max_bytes
        {
            return Err(invalid("author port response identity mismatch"));
        }
        self.stats.descriptor_bytes_read = checked_bytes(
            self.stats.descriptor_bytes_read,
            result.document.bytes.len() as u64,
            self.limits.max_descriptor_bytes,
        )?;
        self.check()?;
        Ok(result)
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
        let result = self
            .port
            .read_resource_blob(
                ProjectResourceBlobRequest {
                    project: self.project,
                    asset: version.asset,
                    revision: version.revision,
                    role: role.into(),
                    max_bytes,
                    expected_project_revision: Some(self.revision),
                },
                context,
            )
            .await?;
        if result.project != self.project
            || result.project_revision != self.revision
            || result.asset != version.asset
            || result.revision != version.revision
            || result.role != role
            || result.bytes.len() as u64 > max_bytes
            || BlobId::for_bytes(&result.bytes) != result.blob
        {
            return Err(invalid(
                "resource port response identity or integrity mismatch",
            ));
        }
        Ok(result.bytes)
    }
}
