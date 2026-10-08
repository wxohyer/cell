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
            schema_version: super::SCENE_DOCUMENT_SCHEMA_VERSION,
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

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    #[test]
    fn schema_two_is_required_for_both_prefab_and_nested_scene_headers() {
        let prefab =
            PrefabDocument::new(SequenceIdGenerator::default().generate(), "Schema boundary");
        prefab.validate().unwrap();
        prefab.validate_metadata().unwrap();
        let bytes = serde_json::to_vec(&prefab).unwrap();
        let original: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(original["schema_version"], 2);
        assert_eq!(original["scene"]["schema_version"], 2);
        assert_eq!(original["format_generation"], "cell-baseline-1");
        assert_eq!(original["scene"]["format_generation"], "cell-baseline-1");
        let accepted = |value: serde_json::Value| {
            serde_json::from_value::<PrefabDocument>(value).is_ok_and(|document| {
                document.validate().is_ok() && document.validate_metadata().is_ok()
            })
        };
        assert!(accepted(original.clone()));
        assert_eq!(
            serde_json::from_slice::<PrefabDocument>(&bytes).unwrap(),
            prefab
        );
        for nested in [false, true] {
            for version in [0, 1, 3, u32::MAX] {
                let mut invalid = original.clone();
                let header = if nested {
                    &mut invalid["scene"]
                } else {
                    &mut invalid
                };
                header["schema_version"] = version.into();
                assert!(!accepted(invalid), "nested={nested} version={version}");
                let mut typed = prefab.clone();
                if nested {
                    typed.scene.schema_version = version;
                } else {
                    typed.schema_version = version;
                }
                assert_eq!(
                    typed.validate(),
                    Err(PrefabDocumentError::UnsupportedFormat)
                );
                assert_eq!(
                    typed.validate_metadata(),
                    Err(PrefabDocumentError::UnsupportedFormat)
                );
            }
            for field in ["format_generation", "schema_id", "schema_version"] {
                let mut invalid = original.clone();
                let header = if nested {
                    &mut invalid["scene"]
                } else {
                    &mut invalid
                };
                header.as_object_mut().unwrap().remove(field);
                assert!(!accepted(invalid), "nested={nested} missing {field}");
            }
            for (field, wrong) in [
                ("format_generation", serde_json::json!("cell-baseline-2")),
                ("schema_id", serde_json::json!("cell.ui")),
                ("schema_version", serde_json::Value::Null),
                ("schema_epoch", serde_json::json!(2)),
            ] {
                let mut invalid = original.clone();
                let header = if nested {
                    &mut invalid["scene"]
                } else {
                    &mut invalid
                };
                header[field] = wrong;
                assert!(!accepted(invalid), "nested={nested} invalid {field}");
            }
        }
        let mut both_old = original;
        both_old["schema_version"] = 1.into();
        both_old["scene"]["schema_version"] = 1.into();
        assert!(!accepted(both_old));
        assert_eq!(serde_json::to_vec(&prefab).unwrap(), bytes);
    }
}
