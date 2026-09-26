//! Disposable material preview selection and exact result identity.
//! Authorization and resource reads remain with the Host's ProjectSession.
use std::sync::Arc;

use cell_3d::projection::ResourceVersion;
use cell_project::ProjectRevision;
use db::{AssetId, ProjectId};

use crate::{material_data::MaterialPreviewData, preview_read::PreviewReadError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MaterialPreviewKey {
    pub project: ProjectId,
    pub project_revision: ProjectRevision,
    pub generation: u64,
    pub material: ResourceVersion,
    pub model: Option<ResourceVersion>,
}

#[derive(Default)]
pub struct MaterialPreviewInterest {
    wanted: Option<(AssetId, Option<AssetId>)>,
    key: Option<MaterialPreviewKey>,
    data: Option<Arc<MaterialPreviewData>>,
    error: Option<String>,
    generation: u64,
}

impl MaterialPreviewInterest {
    pub fn wanted(&self) -> Option<(AssetId, Option<AssetId>)> {
        self.wanted
    }
    pub fn key(&self) -> Option<MaterialPreviewKey> {
        self.key
    }
    pub fn data(&self) -> Option<&Arc<MaterialPreviewData>> {
        self.data.as_ref()
    }
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn reset(&mut self) {
        self.generation = self
            .generation
            .checked_add(1)
            .expect("material preview generation exhausted");
        self.wanted = None;
        self.key = None;
        self.data = None;
        self.error = None;
    }

    pub fn request(
        &mut self,
        material: AssetId,
        model: Option<AssetId>,
        project: Option<ProjectId>,
        revision: Option<ProjectRevision>,
    ) -> bool {
        let wanted = Some((material, model));
        let unchanged = self.wanted == wanted
            && (self.key.is_some_and(|key| {
                Some(key.project) == project && Some(key.project_revision) == revision
            }) || (self.key.is_none() && self.error.is_some()));
        if unchanged {
            return false;
        }
        if self.wanted != wanted {
            self.reset();
            self.wanted = wanted;
        }
        true
    }

    pub fn retry(&mut self, material: AssetId, model: Option<AssetId>) -> bool {
        if self.wanted != Some((material, model)) {
            return false;
        }
        self.error = None;
        self.data = None;
        true
    }

    pub fn set_key(&mut self, key: MaterialPreviewKey) {
        if self.key != Some(key) {
            self.key = Some(key);
            self.data = None;
            self.error = None;
        }
    }

    pub fn fail_key(&mut self, message: impl AsRef<str>) {
        self.key = None;
        self.data = None;
        self.error = Some(message.as_ref().chars().take(512).collect());
    }

    pub fn accepts(&self, key: MaterialPreviewKey) -> bool {
        self.key == Some(key)
            && self.wanted == Some((key.material.asset, key.model.map(|model| model.asset)))
            && self.generation == key.generation
    }

    pub fn install(&mut self, key: MaterialPreviewKey, data: Arc<MaterialPreviewData>) -> bool {
        if !self.accepts(key) {
            return false;
        }
        self.data = Some(data);
        true
    }

    pub fn fail(&mut self, error: PreviewReadError) {
        match error {
            PreviewReadError::Cancelled => {}
            PreviewReadError::Busy(message) | PreviewReadError::Failed(message) => {
                self.error = Some(message.chars().take(512).collect());
            }
        }
    }

    pub fn dispatch_failed(&mut self, message: String) {
        self.error = Some(message.chars().take(512).collect());
    }

    pub fn is_pending(&self, task_pending: bool, read_pending: bool) -> bool {
        task_pending
            || read_pending
            || (self.wanted.is_some() && self.data.is_none() && self.error.is_none())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(value: u128) -> AssetId {
        AssetId::from_bytes(value.to_be_bytes()).unwrap()
    }
    fn key(generation: u64, model: Option<ResourceVersion>) -> MaterialPreviewKey {
        MaterialPreviewKey {
            project: ProjectId::from_bytes(1_u128.to_be_bytes()).unwrap(),
            project_revision: ProjectRevision::new(7),
            generation,
            material: ResourceVersion {
                asset: asset(2),
                revision: db::AssetRevisionId::from_bytes(3_u128.to_be_bytes()).unwrap(),
            },
            model,
        }
    }

    #[test]
    fn primitive_to_custom_model_switch_retires_old_receipt() {
        let mut interest = MaterialPreviewInterest::default();
        let primitive = key(1, None);
        assert!(interest.request(
            asset(2),
            None,
            Some(primitive.project),
            Some(primitive.project_revision)
        ));
        let primitive = key(interest.generation(), None);
        interest.set_key(primitive);
        let model = ResourceVersion {
            asset: asset(4),
            revision: db::AssetRevisionId::from_bytes(5_u128.to_be_bytes()).unwrap(),
        };
        assert!(interest.request(
            asset(2),
            Some(model.asset),
            Some(primitive.project),
            Some(primitive.project_revision)
        ));
        let custom = key(interest.generation(), Some(model));
        interest.set_key(custom);
        assert!(!interest.accepts(primitive));
        assert!(interest.accepts(custom));
        assert!(interest.is_pending(false, false));
        interest.fail(PreviewReadError::Failed("invalid material".into()));
        assert_eq!(interest.error(), Some("invalid material"));
        assert!(!interest.is_pending(false, false));
    }
}
