//! Qualified, disposable Material projections. Saved snapshots remain immutable.
use crate::material_inspector::MaterialAuthorVersion;
use cell_3d::{asset::*, projection::ResourceVersion};
use cell_project::ProjectAuthorDocument;
use db::AssetRevisionId;
use scene_editor::AssetResourceSnapshot;
use std::sync::{Arc, Weak};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MaterialPreviewLease {
    pub session_generation: u64,
    pub view_generation: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaterialPreviewSourceKind {
    Saved,
    Author,
    Draft,
    Submitted,
    Unavailable,
}
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialPreviewCandidate {
    pub version: MaterialAuthorVersion,
    pub saved_revision: Option<AssetRevisionId>,
    pub kind: MaterialPreviewSourceKind,
    pub generation: u64,
    pub parameters: MaterialModel,
}
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialPreviewSourceStatus {
    pub kind: MaterialPreviewSourceKind,
    pub eligible: bool,
    pub version: Option<MaterialAuthorVersion>,
    pub generation: Option<u64>,
    pub reason: Option<String>,
}
#[derive(Debug)]
struct Qualification {
    version: MaterialAuthorVersion,
    saved_root: ResourceVersion,
    lease: MaterialPreviewLease,
    // One decoded, bounded metadata object. No JSON body, texels or snapshot clone.
    material: Arc<MaterialAsset>,
    saved_material: Arc<MaterialAsset>,
    // Owner identity qualifies the entire immutable dependency closure, not
    // just its root descriptor. A detached clone requires fresh qualification.
    base_owner: Weak<AssetResourceSnapshot>,
}
#[derive(Clone, Debug)]
pub struct QualifiedMaterialAuthor {
    data: Arc<Qualification>,
}
#[derive(Clone, Debug)]
pub struct MaterialPreviewOverlay {
    data: Arc<Qualification>,
    candidate: MaterialPreviewCandidate,
}
impl QualifiedMaterialAuthor {
    pub fn new(
        base: &Arc<AssetResourceSnapshot>,
        author: &ProjectAuthorDocument,
        lease: MaterialPreviewLease,
    ) -> Result<Self, String> {
        if base.kind != db::AssetKind::Material
            || base.project != author.project
            || base.root.asset != author.asset
            || base.project_revision != author.project_revision
            || author.document.domain != "cell.resource3d"
            || author.saved_revision != Some(base.root.revision)
        {
            return Err("作者材质与保存资源的项目、目标或读取版本不匹配；等待同版本资源".into());
        }
        if base.demand != cell_3d::display::ResourceDemand::FULL {
            return Err("作者预览需要完整授权纹理闭包".into());
        }
        let saved = base.materials.get(&base.root).ok_or("保存材质缺少根描述")?;
        if !matches!(saved.model, MaterialModel::Pbr { .. }) {
            return Err("保存材质不是 PBR，不能作为基础参数覆盖基线".into());
        }
        let document = AssetDocument::decode(&author.document.bytes).map_err(|e| e.to_string())?;
        let AssetData::Material(material) = document.data else {
            return Err("作者来源不是 Material".into());
        };
        if !matches!(material.model, MaterialModel::Pbr { .. }) {
            return Err("当前作者预览仅支持基础 PBR 参数".into());
        }
        if material.alpha != saved.alpha
            || material.double_sided != saved.double_sided
            || material.textures != saved.textures
        {
            return Err("作者材质的纹理绑定、Alpha 或双面设置已变化；需正式作者依赖加载，不能使用旧保存闭包".into());
        }
        for binding in &material.textures {
            let version =
                texture_version(base, &binding.texture).ok_or("作者预览纹理版本不在授权闭包中")?;
            let texture = base.textures.get(&version).ok_or("授权纹理描述缺失")?;
            if base.prepared.mips(version, texture).is_none() {
                return Err("授权纹理像素尚未完整就绪".into());
            }
            let transform = binding.transform;
            if transform
                .offset
                .into_iter()
                .chain(transform.scale)
                .any(|v| !(v as f32).is_finite())
            {
                return Err("纹理变换超出当前 GPU 浮点范围，作者值保留".into());
            }
        }
        Ok(Self {
            data: Arc::new(Qualification {
                version: MaterialAuthorVersion {
                    project: author.project,
                    asset: author.asset,
                    project_revision: author.project_revision,
                    author_revision: author.document.revision,
                },
                saved_root: base.root,
                lease,
                material: Arc::new(material),
                saved_material: saved.clone(),
                base_owner: Arc::downgrade(base),
            }),
        })
    }
    pub fn overlay(
        &self,
        candidate: &MaterialPreviewCandidate,
    ) -> Result<MaterialPreviewOverlay, String> {
        if candidate.version != self.data.version
            || candidate.saved_revision != Some(self.data.saved_root.revision)
        {
            return Err("材质候选的完整读取基线已失效".into());
        }
        if !matches!(
            candidate.kind,
            MaterialPreviewSourceKind::Author
                | MaterialPreviewSourceKind::Draft
                | MaterialPreviewSourceKind::Submitted
        ) {
            return Err("无有效作者候选来源".into());
        }
        if candidate.kind == MaterialPreviewSourceKind::Author
            && candidate.parameters != self.data.material.model
        {
            return Err("作者参数与授权作者快照不一致".into());
        }
        validate_parameters(&candidate.parameters)?;
        Ok(MaterialPreviewOverlay {
            data: self.data.clone(),
            candidate: candidate.clone(),
        })
    }
}
impl MaterialPreviewOverlay {
    pub fn kind(&self) -> MaterialPreviewSourceKind {
        self.candidate.kind
    }
    pub fn version(&self) -> MaterialAuthorVersion {
        self.candidate.version
    }
    pub fn generation(&self) -> u64 {
        self.candidate.generation
    }
    pub fn lease(&self) -> MaterialPreviewLease {
        self.data.lease
    }
    pub fn parameters(&self) -> &MaterialModel {
        &self.candidate.parameters
    }
    pub(crate) fn metadata(&self) -> &Arc<MaterialAsset> {
        &self.data.material
    }
    pub(crate) fn same_update(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.data, &other.data) && self.candidate == other.candidate
    }
    pub(crate) fn validate_source(
        &self,
        base: &Arc<AssetResourceSnapshot>,
        lease: MaterialPreviewLease,
    ) -> Result<(), String> {
        if !self.data.base_owner.ptr_eq(&Arc::downgrade(base)) {
            return Err("材质预览完整闭包 owner 已变，必须重新授权并取得新资格".into());
        }
        if lease != self.data.lease
            || base.project != self.data.version.project
            || base.project_revision != self.data.version.project_revision
            || base.root != self.data.saved_root
            || base.kind != db::AssetKind::Material
        {
            return Err("材质预览来源或会话/视图租约已失效".into());
        }
        let saved = base
            .materials
            .get(&base.root)
            .ok_or("材质保存快照缺少根版本")?;
        if !Arc::ptr_eq(saved, &self.data.saved_material) {
            return Err("材质预览闭包发生变化，旧覆盖已退休".into());
        }
        validate_parameters(&self.candidate.parameters)
    }
    pub(crate) fn status(&self) -> MaterialPreviewSourceStatus {
        MaterialPreviewSourceStatus {
            kind: self.kind(),
            eligible: true,
            version: Some(self.version()),
            generation: Some(self.generation()),
            reason: None,
        }
    }
}
fn texture_version(base: &AssetResourceSnapshot, reference: &AssetRef) -> Option<ResourceVersion> {
    match reference.revision {
        Some(revision) => Some(ResourceVersion {
            asset: reference.asset,
            revision,
        }),
        None => base.current_versions.get(&reference.asset).copied(),
    }
}
fn validate_parameters(model: &MaterialModel) -> Result<(), String> {
    let MaterialModel::Pbr {
        base_color,
        metallic,
        roughness,
        emissive,
        normal_scale,
        occlusion_strength,
    } = model
    else {
        return Err("预览覆盖需要 PBR 参数".into());
    };
    MaterialAsset {
        model: model.clone(),
        alpha: AlphaMode::Opaque,
        double_sided: false,
        textures: Vec::new(),
    }
    .validate()
    .map_err(|e| e.to_string())?;
    if base_color
        .iter()
        .chain(emissive)
        .chain([metallic, roughness, normal_scale, occlusion_strength])
        .any(|&v| !(v as f32).is_finite() || (v != 0. && v as f32 == 0.))
    {
        return Err("材质参数超出当前 GPU f32 可表示范围，作者值保留且未夹取".into());
    }
    Ok(())
}

#[cfg(test)]
#[path = "material_overlay_tests.rs"]
pub(crate) mod tests;
