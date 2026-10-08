//! Authorized, immutable Material and optional model versions for a studio preview.
use scene_editor::{AssetResourceSnapshot, AuthorMaterialResourceSnapshot};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct MaterialPreviewData {
    pub material: Arc<AssetResourceSnapshot>,
    pub model: Option<Arc<AssetResourceSnapshot>>,
}

/// Explicit render-input origin. A private author view must stay Author, never be
/// relabelled as a saved AssetRevision. Host authorization/lease checks remain required.
#[derive(Clone, Debug)]
pub enum MaterialPreviewSource {
    Saved(Arc<AssetResourceSnapshot>),
    Author(Arc<AuthorMaterialResourceSnapshot>),
}
impl MaterialPreviewSource {
    pub fn resources(&self) -> &Arc<AssetResourceSnapshot> {
        match self {
            Self::Saved(v) => v,
            Self::Author(v) => v.resources(),
        }
    }
    pub(crate) fn same_owner(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Saved(a), Self::Saved(b)) => Arc::ptr_eq(a, b),
            (Self::Author(a), Self::Author(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}
/// Disposable input wrapper, not author state. The existing Saved DTO remains a
/// supported Host entry point; Author inputs can only carry the formal sealed result.
#[derive(Clone, Debug)]
pub struct MaterialPreviewInput {
    pub source: MaterialPreviewSource,
    pub model: Option<Arc<AssetResourceSnapshot>>,
}
impl MaterialPreviewInput {
    pub fn saved(data: &MaterialPreviewData) -> Self {
        Self {
            source: MaterialPreviewSource::Saved(data.material.clone()),
            model: data.model.clone(),
        }
    }
    pub fn validate(&self) -> Result<(), String> {
        let material = self.source.resources();
        if material.kind != db::AssetKind::Material
            || !material.materials.contains_key(&material.root)
        {
            return Err("材质来源根身份不匹配".into());
        }
        if self.model.as_ref().is_some_and(|m| {
            m.project != material.project
                || m.project_revision != material.project_revision
                || m.kind != db::AssetKind::Model
                || !m.models.contains_key(&m.root)
        }) {
            return Err("模型与材质必须来自同一项目、同一读取版本".into());
        }
        Ok(())
    }
    pub(crate) fn same_owner(&self, other: &Self) -> bool {
        self.source.same_owner(&other.source)
            && match (&self.model, &other.model) {
                (None, None) => true,
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                _ => false,
            }
    }
}
