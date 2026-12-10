//! Immutable runtime Scene input. Author sessions, history and authorization stay in adapters.
use crate::{ResourceError, ResourceErrorCode, read_port::ResourceSourceKey};
use cell_3d::{asset::*, document::*, projection::*};
use db::{AssetId, BlobId, ProjectId};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SceneRootKind {
    #[default]
    Scene,
    Prefab,
}

/// Content identity for frozen-input comparisons, never an execution permission.
/// Author preparation may have no published root key; release input always has one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SceneSourceIdentity {
    pub root: Option<ResourceSourceKey>,
    pub content_hash: BlobId,
    pub source_stamp: BlobId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SceneResourceReadiness {
    Pending,
    Ready,
    NotRequested,
    Failed(ResourceError),
}

/// The single data owner shared by prepared editor inputs and release readers.
/// Runtime overlays never write into this immutable source.
#[derive(Clone, Debug)]
pub struct SceneRuntimeSnapshot {
    pub root_kind: SceneRootKind,
    pub source_identity: Option<SceneSourceIdentity>,
    pub effect_version_aliases: BTreeMap<ResourceVersion, ResourceVersion>,
    pub project: ProjectId,
    pub scene_asset: AssetId,
    pub scene: SceneDocument,
    pub resources: SceneProjectionResources,
    pub effects: BTreeMap<ResourceVersion, Arc<cell_3d::effects::EffectAsset>>,
    pub effect_models: BTreeMap<ResourceVersion, Arc<ModelAsset>>,
    pub materials: BTreeMap<ResourceVersion, Arc<MaterialAsset>>,
    pub textures: BTreeMap<ResourceVersion, Arc<TextureAsset>>,
    pub animations: BTreeMap<ResourceVersion, Arc<cell_3d::animation::AnimationAsset>>,
    pub gaussians: BTreeMap<ResourceVersion, Arc<cell_3d::gaussian::GaussianCloud>>,
    pub audios: BTreeMap<ResourceVersion, Arc<[u8]>>,
    pub blocks: BTreeMap<BlobId, Arc<[u8]>>,
    pub current_versions: BTreeMap<AssetId, ResourceVersion>,
    pub projection: SceneProjection,
    pub demand: cell_3d::display::ResourceDemand,
    pub prepared: crate::PreparedResources,
    pub residency_generation: u64,
    pub readiness: BTreeMap<ResourceVersion, SceneResourceReadiness>,
}
impl SceneRuntimeSnapshot {
    /// Start a pure runtime resource assembly. Dependencies and projection must be
    /// supplied before a Player installs it; this constructor grants no readiness.
    pub fn from_scene_document(
        project: ProjectId,
        scene_asset: AssetId,
        root_kind: SceneRootKind,
        scene: SceneDocument,
    ) -> Result<Self, ResourceError> {
        scene.validate_metadata().map_err(|cause| {
            ResourceError::new(
                ResourceErrorCode::InvalidRequest,
                "prepare runtime Scene",
                cause.to_string(),
            )
        })?;
        Ok(Self {
            root_kind,
            source_identity: None,
            effect_version_aliases: BTreeMap::new(),
            project,
            scene_asset,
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
            demand: cell_3d::display::ResourceDemand::FULL,
            prepared: Default::default(),
            residency_generation: 0,
            readiness: BTreeMap::new(),
        })
    }

    /// Bind a validated release descriptor to its complete published root identity.
    /// The package reader must verify its bytes/dependencies and host policy first;
    /// this metadata operation does not authorize resources or function execution.
    pub fn with_published_source(
        mut self,
        key: ResourceSourceKey,
        content_hash: BlobId,
        content_id: BlobId,
    ) -> Result<Self, ResourceError> {
        if key.project != self.project || key.asset != self.scene_asset {
            return Err(ResourceError::new(
                ResourceErrorCode::InvalidTarget,
                "prepare runtime Scene",
                "published Scene root identity mismatch",
            ));
        }
        self.scene.validate_metadata().map_err(|cause| {
            ResourceError::new(
                ResourceErrorCode::InvalidRequest,
                "prepare runtime Scene",
                cause.to_string(),
            )
        })?;
        self.source_identity = Some(SceneSourceIdentity {
            root: Some(key),
            content_hash,
            source_stamp: content_id,
        });
        Ok(self)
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
impl SceneRuntimeSnapshot {
    /// Empty readiness is the compatibility representation for manually constructed complete
    /// snapshots. Plans always populate entries for every payload-bearing descriptor.
    pub fn resource_is_ready(&self, version: ResourceVersion) -> bool {
        self.readiness
            .get(&version)
            .map_or(self.readiness.is_empty(), |state| {
                matches!(state, SceneResourceReadiness::Ready)
            })
    }
    pub fn effect_resources_are_ready(&self, version: ResourceVersion) -> bool {
        let Some(effect) = self.effects.get(&version) else {
            return false;
        };
        self.resource_is_ready(version)
            && effect
                .resources
                .iter()
                .all(|resource| match &resource.source {
                    cell_3d::effects::EffectResourceSource::Asset(reference) => self
                        .resolve_version(*reference)
                        .is_some_and(|v| self.resource_is_ready(v)),
                    cell_3d::effects::EffectResourceSource::Alias { .. }
                    | cell_3d::effects::EffectResourceSource::Builtin { .. } => true,
                })
    }
    pub fn draw_resources_are_ready(&self, draw: &StaticDraw) -> bool {
        if draw
            .geometry
            .model()
            .is_some_and(|key| !self.resource_is_ready(key.model))
        {
            return false;
        }
        let Some(reference) = draw.material else {
            return true;
        };
        let Some(version) = self.material_version(reference) else {
            return false;
        };
        if !self.resource_is_ready(version) {
            return false;
        }
        let material = &self.materials[&version];
        material
            .textures
            .iter()
            .filter(|binding| self.demand.needs_texture(material, binding.usage))
            .all(|binding| {
                self.texture_version(binding.texture)
                    .is_some_and(|version| self.resource_is_ready(version))
            })
    }
    /// Filter an already evaluated projection without changing its animation transforms/time.
    pub fn retain_ready_draws(&self, projection: &mut SceneProjection) {
        projection
            .draws
            .retain(|draw| self.draw_resources_are_ready(draw));
        projection.unique_primitives = projection
            .draws
            .iter()
            .map(|draw| &draw.geometry)
            .collect::<BTreeSet<_>>()
            .len();
    }
    /// View projection only: the complete author projection and Scene document remain intact.
    pub fn ready_projection(&self) -> SceneProjection {
        let mut projection = self.projection.clone();
        self.retain_ready_draws(&mut projection);
        projection
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn direct_release_source_binds_complete_root_identity() {
        let project = ProjectId::from_bytes([1; 16]).unwrap();
        let asset = AssetId::from_bytes([2; 16]).unwrap();
        let key = ResourceSourceKey {
            project,
            asset,
            revision: db::AssetRevisionId::from_bytes([3; 16]).unwrap(),
        };
        let data = SceneRuntimeSnapshot::from_scene_document(
            project,
            asset,
            SceneRootKind::Scene,
            SceneDocument::new("Runtime"),
        )
        .unwrap();
        let content = BlobId::for_bytes(b"verified descriptor");
        let content_id = BlobId::for_bytes(b"verified package");
        let mut foreign = key;
        foreign.project = ProjectId::from_bytes([4; 16]).unwrap();
        assert_eq!(
            data.clone()
                .with_published_source(foreign, content, content_id)
                .unwrap_err()
                .code(),
            ResourceErrorCode::InvalidTarget
        );
        let data = data
            .with_published_source(key, content, content_id)
            .unwrap();
        assert_eq!(data.source_identity.unwrap().root, Some(key));
        assert_eq!(data.source_identity.unwrap().source_stamp, content_id);
    }
}

fn scene_invalid(message: impl Into<String>) -> ResourceError {
    ResourceError::new(ResourceErrorCode::InvalidRequest, "runtime Scene", message)
}
pub fn extend_gaussian_bounds(
    projection: &mut SceneProjection,
    clouds: &BTreeMap<ResourceVersion, Arc<cell_3d::gaussian::GaussianCloud>>,
) -> Result<(), ResourceError> {
    for instance in &projection.gaussians {
        let bounds = clouds
            .get(&instance.source)
            .ok_or_else(|| scene_invalid("projected Gaussian source is absent"))?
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
                return Err(scene_invalid("Gaussian world bounds overflow"));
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

/// Source conversion only. It carries no permission; formal inputs still pass
/// Player admission. Editor adapters may supply author-proof-qualified aliases.
pub trait IntoSceneRuntimeSource {
    fn into_runtime_source(self: Arc<Self>) -> Result<Arc<SceneRuntimeSnapshot>, ResourceError>;
}
impl IntoSceneRuntimeSource for SceneRuntimeSnapshot {
    fn into_runtime_source(self: Arc<Self>) -> Result<Arc<SceneRuntimeSnapshot>, ResourceError> {
        Ok(self)
    }
}
