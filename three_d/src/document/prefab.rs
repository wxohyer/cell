use super::{
    SceneComponent, SceneComponentKind, SceneDocument, SceneDocumentError, SceneEntity,
    SceneEntityId, SceneTransform,
};
use db::AssetId;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrefabDocument {
    pub format: String,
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
            format: "cell.prefab".into(),
            schema_version: 1,
            root,
            scene,
        }
    }
    pub fn new_light_camera(asset: AssetId, name: impl Into<String>) -> Self {
        let mut prefab = Self::new(asset, name);
        prefab.schema_version = super::SCENE_LIGHT_CAMERA_SCHEMA_VERSION;
        prefab.scene.schema_version = super::SCENE_LIGHT_CAMERA_SCHEMA_VERSION;
        prefab
    }
    pub fn new_parametric(asset: AssetId, name: impl Into<String>) -> Self {
        let mut prefab = Self::new_light_camera(asset, name);
        prefab.schema_version = super::SCENE_PARAMETRIC_SCHEMA_VERSION;
        prefab.scene.schema_version = super::SCENE_PARAMETRIC_SCHEMA_VERSION;
        prefab
    }
    pub fn migrate_parametric(&self) -> Result<Option<Self>, PrefabDocumentError> {
        self.validate()?;
        let Some(scene) = self.scene.migrate_parametric()? else {
            return Ok(None);
        };
        let mut result = self.clone();
        result.schema_version = scene.schema_version;
        result.scene = scene;
        result.validate()?;
        Ok(Some(result))
    }
    pub fn migrate_effects(&self) -> Result<Option<Self>, PrefabDocumentError> {
        self.validate()?;
        let Some(scene) = self.scene.migrate_effects()? else {
            return Ok(None);
        };
        let mut result = self.clone();
        result.schema_version = scene.schema_version;
        result.scene = scene;
        result.validate()?;
        Ok(Some(result))
    }

    pub fn migrate_runtime(&self) -> Result<Option<Self>, PrefabDocumentError> {
        self.validate()?;
        let Some(scene) = self.scene.migrate_runtime()? else {
            return Ok(None);
        };
        let mut upgraded = self.clone();
        upgraded.schema_version = scene.schema_version;
        upgraded.scene = scene;
        upgraded.validate()?;
        Ok(Some(upgraded))
    }

    pub fn migrate_gaussian(&self) -> Result<Option<Self>, PrefabDocumentError> {
        self.validate()?;
        let Some(scene) = self.scene.migrate_gaussian()? else {
            return Ok(None);
        };
        let mut upgraded = self.clone();
        upgraded.schema_version = scene.schema_version;
        upgraded.scene = scene;
        upgraded.validate()?;
        Ok(Some(upgraded))
    }

    /// The nested scene stores one definition; Prefab remains its sole behavior owner.
    pub fn migrate_behavior(&self) -> Result<Option<Self>, PrefabDocumentError> {
        self.validate()?;
        let Some(scene) = self.scene.migrate_behavior()? else {
            return Ok(None);
        };
        let mut upgraded = self.clone();
        upgraded.schema_version = scene.schema_version;
        upgraded.scene = scene;
        upgraded.validate()?;
        Ok(Some(upgraded))
    }

    pub fn migrate_reuse(
        &self,
        slot: blueprint_definition::BehaviorSlotId,
    ) -> Result<Option<Self>, PrefabDocumentError> {
        self.validate()?;
        let Some(scene) = self.scene.migrate_reuse(slot)? else {
            return Ok(None);
        };
        let mut result = self.clone();
        result.schema_version = scene.schema_version;
        result.scene = scene;
        result.validate()?;
        Ok(Some(result))
    }

    pub fn validate(&self) -> Result<(), PrefabDocumentError> {
        self.validate_inner(true)
    }
    /// Author metadata only; consumers must still validate exact derived geometry.
    pub fn validate_metadata(&self) -> Result<(), PrefabDocumentError> {
        self.validate_inner(false)
    }
    fn validate_inner(&self, verify_geometry: bool) -> Result<(), PrefabDocumentError> {
        if self.format != "cell.prefab"
            || !matches!(
                self.schema_version,
                1..=super::SCENE_PARAMETRIC_SCHEMA_VERSION
            )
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
    #[error("nested Prefab definitions and variants are unsupported")]
    NestedPrefabUnsupported,
    #[error(transparent)]
    Scene(#[from] SceneDocumentError),
}
