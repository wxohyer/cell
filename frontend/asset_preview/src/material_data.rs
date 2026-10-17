//! Authorized, immutable Material and optional model versions for a studio preview.
use cell_3d::{asset::*, projection::ResourceVersion};
use scene_editor::{
    AssetResourceSnapshot, AuthorMaterialAnchor, AuthorMaterialResourceSnapshot,
    MaterialDraftDependencies,
};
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
    /// An already authorized author root. It qualifies only basic PBR uniforms,
    /// never project texture reads or a complete dependency closure.
    AuthorParameters(Arc<AuthorMaterialAnchor>),
    Author(Arc<AuthorMaterialResourceSnapshot>),
    Draft {
        anchor: Arc<AuthorMaterialAnchor>,
        dependencies: Arc<MaterialDraftDependencies>,
    },
}
impl MaterialPreviewSource {
    pub fn snapshot_resources(&self) -> Option<&Arc<AssetResourceSnapshot>> {
        match self {
            Self::Saved(v) => Some(v),
            Self::Author(v) => Some(v.resources()),
            Self::AuthorParameters(_) | Self::Draft { .. } => None,
        }
    }
    pub fn project(&self) -> db::ProjectId {
        match self {
            Self::Draft { anchor, .. } => anchor.key().project,
            Self::AuthorParameters(anchor) => anchor.key().project,
            Self::Saved(v) => v.project,
            Self::Author(v) => v.key().project,
        }
    }
    pub fn project_revision(&self) -> cell_project::ProjectRevision {
        match self {
            Self::Draft { anchor, .. } => anchor.key().project_revision,
            Self::AuthorParameters(anchor) => anchor.key().project_revision,
            Self::Saved(v) => v.project_revision,
            Self::Author(v) => v.key().project_revision,
        }
    }
    pub fn material_asset(&self) -> db::AssetId {
        match self {
            Self::Draft { anchor, .. } => anchor.key().asset,
            Self::AuthorParameters(anchor) => anchor.key().asset,
            Self::Saved(v) => v.root.asset,
            Self::Author(v) => v.key().asset,
        }
    }
    pub fn baseline_metadata(&self) -> Result<&Arc<MaterialAsset>, String> {
        match self {
            Self::Draft { anchor, .. } => Ok(anchor.material()),
            Self::AuthorParameters(anchor) => Ok(anchor.material()),
            Self::Author(v) => Ok(v.material()),
            Self::Saved(v) => v
                .materials
                .get(&v.root)
                .ok_or_else(|| "材质来源缺少根描述".into()),
        }
    }
    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::AuthorParameters(anchor) => {
                let parameters = anchor
                    .material()
                    .model
                    .base_parameters()
                    .ok_or("作者基础预览仅支持 PBR 材质")?;
                crate::material_overlay::validate_parameters(&parameters)
            }
            Self::Draft {
                anchor,
                dependencies,
            } => dependencies
                .validate_owner(anchor)
                .map_err(|e| e.to_string()),
            _ => {
                let snapshot = self.snapshot_resources().ok_or("缺少材质快照")?;
                if snapshot.kind != db::AssetKind::Material {
                    return Err("材质来源根类型不匹配".into());
                }
                self.baseline_metadata().map(|_| ())
            }
        }
    }
    pub(crate) fn texture_view(&self) -> MaterialTextureView {
        match self {
            Self::Saved(v) => MaterialTextureView::Snapshot(v.clone()),
            Self::Author(v) => MaterialTextureView::Snapshot(v.resources().clone()),
            Self::AuthorParameters(_) => MaterialTextureView::None,
            Self::Draft { dependencies, .. } => MaterialTextureView::Draft(dependencies.clone()),
        }
    }
    pub(crate) fn same_owner(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Saved(a), Self::Saved(b)) => Arc::ptr_eq(a, b),
            (Self::Author(a), Self::Author(b)) => Arc::ptr_eq(a, b),
            (Self::AuthorParameters(a), Self::AuthorParameters(b)) => Arc::ptr_eq(a, b),
            (
                Self::Draft {
                    anchor: a,
                    dependencies: x,
                },
                Self::Draft {
                    anchor: b,
                    dependencies: y,
                },
            ) => Arc::ptr_eq(a, b) && Arc::ptr_eq(x, y),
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
        self.source.validate()?;
        if self.model.as_ref().is_some_and(|m| {
            m.project != self.source.project()
                || m.project_revision != self.source.project_revision()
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

#[derive(Clone)]
pub(crate) enum MaterialTextureView {
    None,
    Snapshot(Arc<AssetResourceSnapshot>),
    Draft(Arc<MaterialDraftDependencies>),
}
impl MaterialTextureView {
    pub fn resolve(&self, reference: AssetRef) -> Option<ResourceVersion> {
        match self {
            Self::None => None,
            Self::Snapshot(v) => v.texture_version(reference),
            Self::Draft(v) => v.resolve_texture(reference),
        }
    }
    pub fn texture(&self, view: ResourceVersion) -> Option<&TextureAsset> {
        match self {
            Self::None => None,
            Self::Snapshot(v) => v.textures.get(&view).map(AsRef::as_ref),
            Self::Draft(v) => v.texture(view),
        }
    }
    pub fn mips(&self, view: ResourceVersion) -> Option<Arc<VerifiedTextureMips>> {
        match self {
            Self::None => None,
            Self::Snapshot(v) => v.prepared.mips(view, self.texture(view)?),
            Self::Draft(v) => v.decoded_mips(view),
        }
    }
    pub fn block(&self, block: &DataBlock) -> Option<&[u8]> {
        match self {
            Self::None => None,
            Self::Snapshot(v) => v
                .blocks
                .get(&block.blob)
                .filter(|bytes| bytes.len() as u64 == block.len)
                .map(AsRef::as_ref),
            Self::Draft(v) => v.block(block),
        }
    }
}
