//! Authorized immutable Model/Material dependency graphs for disposable previews.

use std::{collections::BTreeMap, sync::Arc};

use crate::scene_read_port::ProjectSceneReadPort;
use cell_3d::{asset::*, projection::ResourceVersion};
use cell_project::{
    ProjectRevision, ProjectSessionErrorCode as Code, ProjectSessionPortError as Error,
    ProjectSessionQueryPort,
};
use cell_storage::OperationContext;
use db::{AssetId, AssetKind, BlobId, ProjectId};

use crate::{
    SceneSnapshotLimits, SceneSnapshotStats,
    resource_snapshot::{Loader, Pending, check_generation},
};

/// A precise saved resource version and its authorized dependencies. This never reads or creates
/// a Scene, author working copy, session, transaction or history entry. Callers atomically replace
/// the displayed projection only after checking their current session and request identity.
#[derive(Clone, Debug)]
pub struct AssetResourceSnapshot {
    pub project: ProjectId,
    pub project_revision: ProjectRevision,
    pub root: ResourceVersion,
    pub kind: AssetKind,
    pub effects: BTreeMap<ResourceVersion, Arc<cell_3d::effects::EffectAsset>>,
    pub models: BTreeMap<ResourceVersion, Arc<ModelAsset>>,
    pub materials: BTreeMap<ResourceVersion, Arc<MaterialAsset>>,
    pub textures: BTreeMap<ResourceVersion, Arc<TextureAsset>>,
    pub blocks: BTreeMap<BlobId, Arc<[u8]>>,
    pub current_versions: BTreeMap<AssetId, ResourceVersion>,
    pub stats: SceneSnapshotStats,
    pub demand: cell_3d::display::ResourceDemand,
    pub prepared: crate::PreparedResources,
}

impl AssetResourceSnapshot {
    /// Load one exact Model or Material plus its complete Material/Texture dependency graph.
    /// Floating references resolve only through this load's frozen Catalog; explicit pins never
    /// fall back to a current revision. Even reused blocks require a freshly authorized header.
    pub async fn load(
        port: &dyn ProjectSessionQueryPort,
        project: ProjectId,
        root: ResourceVersion,
        kind: AssetKind,
        revision: ProjectRevision,
        limits: SceneSnapshotLimits,
        context: OperationContext,
        previous: Option<&Self>,
    ) -> Result<Self, Error> {
        Self::load_with_demand(
            port,
            project,
            root,
            kind,
            revision,
            limits,
            context,
            previous,
            cell_3d::display::ResourceDemand::FULL,
        )
        .await
    }

    pub async fn load_with_demand(
        port: &dyn ProjectSessionQueryPort,
        project: ProjectId,
        root: ResourceVersion,
        kind: AssetKind,
        revision: ProjectRevision,
        limits: SceneSnapshotLimits,
        context: OperationContext,
        previous: Option<&Self>,
        demand: cell_3d::display::ResourceDemand,
    ) -> Result<Self, Error> {
        Self::load_with_cache(
            port, project, root, kind, revision, limits, context, previous, demand, None,
        )
        .await
    }

    pub async fn load_with_cache(
        port: &dyn ProjectSessionQueryPort,
        project: ProjectId,
        root: ResourceVersion,
        kind: AssetKind,
        revision: ProjectRevision,
        limits: SceneSnapshotLimits,
        context: OperationContext,
        previous: Option<&Self>,
        demand: cell_3d::display::ResourceDemand,
        cache: Option<Arc<crate::resource_cache::ResourceCache>>,
    ) -> Result<Self, Error> {
        let reader = ProjectSceneReadPort::new(port);
        Self::load_with_reader(
            &reader, project, root, kind, revision, limits, context, previous, demand, cache,
        )
        .await
    }
    pub async fn load_with_reader(
        port: &dyn crate::SceneSnapshotReadPort,
        project: ProjectId,
        root: ResourceVersion,
        kind: AssetKind,
        revision: ProjectRevision,
        limits: SceneSnapshotLimits,
        context: OperationContext,
        previous: Option<&Self>,
        demand: cell_3d::display::ResourceDemand,
        cache: Option<Arc<crate::resource_cache::ResourceCache>>,
    ) -> Result<Self, Error> {
        let error = |code, message| Error::new(code, "load asset resource snapshot", message);
        if !matches!(kind, AssetKind::Model | AssetKind::Material)
            && kind != crate::effect_asset_kind()
        {
            return Err(error(
                Code::InvalidRequest,
                "preview root must be Model, Material or Effect",
            ));
        }
        let mut loader = Loader::new(port, project, revision, limits, context.clone());
        loader.cache = cache.clone();
        loader.check()?;
        check_generation(port, project, revision, context.clone()).await?;
        let catalog = port
            .catalog_async(project, revision, context.clone())
            .await?;
        if catalog.project_id != project {
            return Err(error(
                Code::InvalidTarget,
                "resource catalog belongs to another project",
            ));
        }
        catalog.validate_at(project, revision)?;
        check_generation(port, project, revision, context.clone()).await?;
        let mut pending = Pending::new(&catalog, limits.max_resources);
        pending.push(
            AssetRef {
                asset: root.asset,
                revision: Some(root.revision),
            },
            kind.clone(),
        )?;
        let mut result = Self {
            project,
            project_revision: revision,
            root,
            kind,
            effects: BTreeMap::new(),
            models: BTreeMap::new(),
            materials: BTreeMap::new(),
            textures: BTreeMap::new(),
            blocks: BTreeMap::new(),
            current_versions: BTreeMap::new(),
            stats: SceneSnapshotStats::default(),
            demand,
            prepared: Default::default(),
        };
        let previous_blocks = previous
            .filter(|prior| prior.project == project)
            .map(|prior| &prior.blocks);
        let mut payload_documents = Vec::new();
        while let Some((version, expected_kind)) = pending.next() {
            let bytes = loader
                .header_from_catalog(version, MAX_DESCRIPTOR_BYTES as u64, &catalog)
                .await?;
            let document = loader.asset_descriptor(version, &expected_kind, &catalog, &bytes)?;
            payload_documents.push((version, document.clone()));
            for (reference, kind) in document.references() {
                pending.push(reference, kind)?;
            }
            match document.data {
                AssetData::Effect(effect) => {
                    effect.validate_committed().map_err(|e| {
                        Error::new(
                            Code::InvalidRequest,
                            "validate Effect resource",
                            e.to_string(),
                        )
                    })?;
                    result.effects.insert(version, Arc::new(effect));
                }
                AssetData::Model(model) => {
                    result.models.insert(version, Arc::new(model));
                }
                AssetData::Material(material) => {
                    result.materials.insert(version, Arc::new(material));
                }
                AssetData::Texture(texture) => {
                    result.textures.insert(version, Arc::new(texture));
                }
                AssetData::Animation(_) => {
                    return Err(error(
                        Code::InvalidRequest,
                        "unexpected Animation in resource preview graph",
                    ));
                }
            }
        }
        result.current_versions = pending.into_current_versions();
        let textures = crate::resource_snapshot::demanded_textures(
            demand,
            result
                .materials
                .values()
                .filter(|_| result.kind != crate::effect_asset_kind())
                .map(AsRef::as_ref),
            result.effects.values().map(AsRef::as_ref),
            |r| result.resolve_version(r),
        );
        for (version, document) in &payload_documents {
            if demand == cell_3d::display::ResourceDemand::FULL
                || !matches!(document.data, AssetData::Texture(_))
                || textures.contains(version)
            {
                loader
                    .asset_payloads(*version, document, &mut result.blocks, previous_blocks)
                    .await?;
            }
        }
        for effect in result.effects.values() {
            crate::effect_resources::validate(
                effect,
                |r| {
                    result
                        .resolve_version(r)
                        .and_then(|v| result.textures.get(&v).map(AsRef::as_ref))
                },
                |r| {
                    result
                        .resolve_version(r)
                        .and_then(|v| result.models.get(&v).map(AsRef::as_ref))
                },
                |r| result.resolve_version(r),
            )
            .map_err(|e| {
                Error::new(
                    Code::InvalidTarget,
                    "validate Effect resources",
                    e.to_string(),
                )
            })?;
        }
        let requested_textures = if demand == cell_3d::display::ResourceDemand::FULL {
            result.textures.keys().copied().collect()
        } else {
            textures
        };
        drop(payload_documents);
        result.prepared = crate::PreparedResources::prepare(
            cache,
            &result.models,
            &result.textures,
            &requested_textures,
            &result.blocks,
            &context,
        )
        .await?;
        // Reauthorize the root after all dependency reads and cache reuse. A fresh bounded read
        // verifies physical Head, epoch, exact version and frozen descriptor digest, including a
        // resource with no blocks/dependencies. A generation-only check cannot verify physical Head.
        loader
            .header_from_catalog(root, MAX_DESCRIPTOR_BYTES as u64, &catalog)
            .await?;
        check_generation(port, project, revision, context.clone()).await?;
        loader.check()?;
        result.stats = loader.stats();
        Ok(result)
    }

    pub fn material_version(&self, reference: AssetRef) -> Option<ResourceVersion> {
        let version = self.resolve_version(reference)?;
        self.materials.contains_key(&version).then_some(version)
    }

    pub fn texture_version(&self, reference: AssetRef) -> Option<ResourceVersion> {
        let version = self.resolve_version(reference)?;
        self.textures.contains_key(&version).then_some(version)
    }

    pub fn resolve_version(&self, reference: AssetRef) -> Option<ResourceVersion> {
        match reference.revision {
            Some(revision) => Some(ResourceVersion {
                asset: reference.asset,
                revision,
            }),
            None => self.current_versions.get(&reference.asset).copied(),
        }
    }
}
