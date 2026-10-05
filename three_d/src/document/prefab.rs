use super::{
    SceneComponent, SceneComponentKind, SceneDocument, SceneDocumentError, SceneEntity,
    SceneEntityId, SceneTransform,
};
use db::AssetId;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrefabDocument {
    pub format_generation: String,
    pub schema_id: String,
    pub schema_version: u32,
    pub root: SceneEntityId,
    pub scene: SceneDocument,
}
impl PrefabDocument {
    pub fn new(asset: AssetId, name: impl Into<String>) -> Self {
        let mut scene = SceneDocument::new(name);
        let ids = cell_id::NamespacedIdGenerator::new(*asset.as_raw());
        let root = ids.derive("prefab/root");
        let transform = ids.derive("prefab/root/transform");
        scene.roots.push(root);
        scene.entities.insert(
            root,
            SceneEntity {
                id: root,
                name: scene.name.clone(),
                active: true,
                parent: None,
                children: vec![],
                components: vec![transform],
                prefab_source: None,
            },
        );
        scene.components.insert(
            transform,
            SceneComponent {
                id: transform,
                entity: root,
                kind: SceneComponentKind::Transform(SceneTransform::default()),
            },
        );
        Self {
            format_generation: crate::FORMAT_GENERATION.into(),
            schema_id: "cell.prefab".into(),
            schema_version: 1,
            root,
            scene,
        }
    }

    pub fn validate(&self) -> Result<(), PrefabDocumentError> {
        self.validate_inner(true)
    }
    /// Author metadata only; consumers must still validate exact derived geometry.
    pub fn validate_metadata(&self) -> Result<(), PrefabDocumentError> {
        self.validate_inner(false)
    }
    fn validate_inner(&self, verify_geometry: bool) -> Result<(), PrefabDocumentError> {
        if self.format_generation != crate::FORMAT_GENERATION
            || self.schema_id != "cell.prefab"
            || self.schema_version != super::SCENE_DOCUMENT_SCHEMA_VERSION
            || self.schema_version != self.scene.schema_version
        {
            return Err(PrefabDocumentError::UnsupportedFormat);
        }
        if verify_geometry {
            self.scene.validate()?;
        } else {
            self.scene.validate_metadata()?;
        }
        if self.scene.main_camera.is_some() {
            return Err(PrefabDocumentError::InvalidMainCamera);
        }
        if self.scene.main_audio_listener.is_some() {
            return Err(PrefabDocumentError::InvalidMainAudioListener);
        }
        if self.scene.roots != [self.root] {
            return Err(PrefabDocumentError::InvalidRoot);
        }
        if self
            .scene
            .entities
            .values()
            .any(|entity| entity.prefab_source.is_some())
            || self.scene.components.values().any(|component| {
                matches!(component.kind, SceneComponentKind::PrefabInstance { .. })
            })
        {
            return Err(PrefabDocumentError::NestedPrefabUnsupported);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum PrefabDocumentError {
    #[error("unsupported Prefab definition format")]
    UnsupportedFormat,
    #[error("Prefab definition requires its original single root")]
    InvalidRoot,
    #[error("Prefab cannot own the Scene main camera")]
    InvalidMainCamera,
    #[error("Prefab cannot own the Scene main AudioListener")]
    InvalidMainAudioListener,
    #[error("nested Prefab definitions and variants are unsupported")]
    NestedPrefabUnsupported,
    #[error(transparent)]
    Scene(#[from] SceneDocumentError),
}
