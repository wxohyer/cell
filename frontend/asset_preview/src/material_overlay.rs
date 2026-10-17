//! Qualified, disposable Material projections. Saved snapshots remain immutable.
use crate::material_data::MaterialPreviewSource;
use crate::material_inspector::MaterialAuthorVersion;
use cell_3d::{asset::*, projection::ResourceVersion};
use cell_project::ProjectAuthorDocument;
use db::AssetRevisionId;
use scene_editor::{
    AssetResourceSnapshot, AuthorMaterialResourceSnapshot, AuthorMaterialSourceKey,
};
use std::sync::{Arc, Weak};
#[path = "material_draft_overlay.rs"]
mod draft;
pub use draft::{MaterialDefinitionPreviewCandidate, QualifiedMaterialDraft};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MaterialPreviewLease {
    pub session_generation: u64,
    pub view_generation: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaterialPreviewSourceKind {
    Saved,
    AuthorParameters,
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
    pub parameters: PbrBaseParameters,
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
    base_root: ResourceVersion,
    lease: MaterialPreviewLease,
    expected_saved_revision: Option<AssetRevisionId>,
    author_owner: Option<(
        AuthorMaterialSourceKey,
        Weak<AuthorMaterialResourceSnapshot>,
    )>,
    // One decoded, bounded metadata object. No JSON body, texels or snapshot clone.
    material: Arc<MaterialAsset>,
    base_material: Arc<MaterialAsset>,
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
    data: OverlayData,
}
#[derive(Clone, Debug)]
enum OverlayData {
    Scalar(Arc<Qualification>, MaterialPreviewCandidate),
    Definition(Arc<QualifiedMaterialDraft>),
}
impl QualifiedMaterialAuthor {
    /// No JSON parsing or dependency loading: the formal factory already verified the
    /// complete author closure. The Host reauthorizes it and binds its current view lease.
    pub fn from_author_snapshot(
        proof: &Arc<AuthorMaterialResourceSnapshot>,
        lease: MaterialPreviewLease,
    ) -> Result<Self, String> {
        let base = proof.resources();
        let key = proof.key();
        let material = proof.material();
        let parameters = material
            .model
            .base_parameters()
            .ok_or("作者预览需要 PBR 材质")?;
        validate_parameters(&parameters)?;
        validate_texture_resources(base, material)?;
        Ok(Self {
            data: Arc::new(Qualification {
                version: MaterialAuthorVersion {
                    project: key.project,
                    asset: key.asset,
                    project_revision: key.project_revision,
                    author_revision: key.author_revision,
                },
                base_root: base.root,
                lease,
                expected_saved_revision: key.saved_revision,
                author_owner: Some((key.clone(), Arc::downgrade(proof))),
                material: material.clone(),
                base_material: material.clone(),
                base_owner: Arc::downgrade(base),
            }),
        })
    }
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
                base_root: base.root,
                lease,
                expected_saved_revision: Some(base.root.revision),
                author_owner: None,
                material: Arc::new(material),
                base_material: saved.clone(),
                base_owner: Arc::downgrade(base),
            }),
        })
    }
    /// Source key must be frozen at Draft Begin, not replaced each frame with the latest key.
    /// A dependency/cursor change at unchanged root revision invalidates that scalar Draft.
    pub fn overlay_author(
        &self,
        candidate: &MaterialPreviewCandidate,
        frozen_source_key: &AuthorMaterialSourceKey,
    ) -> Result<MaterialPreviewOverlay, String> {
        if self
            .data
            .author_owner
            .as_ref()
            .is_none_or(|(key, _)| key != frozen_source_key)
        {
            return Err("作者候选的完整来源基线已失效".into());
        }
        self.overlay_checked(candidate)
    }
    pub fn overlay(
        &self,
        candidate: &MaterialPreviewCandidate,
    ) -> Result<MaterialPreviewOverlay, String> {
        if self.data.author_owner.is_some() {
            return Err("作者草稿缺少完整读取基线，请重新读取".into());
        }
        self.overlay_checked(candidate)
    }
    fn overlay_checked(
        &self,
        candidate: &MaterialPreviewCandidate,
    ) -> Result<MaterialPreviewOverlay, String> {
        if candidate.version != self.data.version
            || candidate.saved_revision != self.data.expected_saved_revision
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
            && Some(candidate.parameters) != self.data.material.model.base_parameters()
        {
            return Err("作者参数与授权作者快照不一致".into());
        }
        validate_parameters(&candidate.parameters)?;
        Ok(MaterialPreviewOverlay {
            data: OverlayData::Scalar(self.data.clone(), candidate.clone()),
        })
    }
}
impl MaterialPreviewOverlay {
    pub fn kind(&self) -> MaterialPreviewSourceKind {
        match &self.data {
            OverlayData::Scalar(_, c) => c.kind,
            OverlayData::Definition(d) => d.candidate().kind,
        }
    }
    pub fn version(&self) -> MaterialAuthorVersion {
        match &self.data {
            OverlayData::Scalar(_, c) => c.version,
            OverlayData::Definition(d) => d.candidate().baseline.version,
        }
    }
    pub fn generation(&self) -> u64 {
        match &self.data {
            OverlayData::Scalar(_, c) => c.generation,
            OverlayData::Definition(d) => d.candidate().generation,
        }
    }
    pub fn lease(&self) -> MaterialPreviewLease {
        match &self.data {
            OverlayData::Scalar(d, _) => d.lease,
            OverlayData::Definition(d) => d.candidate().baseline.lease,
        }
    }
    pub fn parameters(&self) -> &PbrBaseParameters {
        match &self.data {
            OverlayData::Scalar(_, c) => &c.parameters,
            OverlayData::Definition(d) => &d.candidate().definition.base,
        }
    }
    pub(crate) fn metadata(&self) -> &Arc<MaterialAsset> {
        match &self.data {
            OverlayData::Scalar(d, _) => &d.material,
            OverlayData::Definition(d) => d.metadata(),
        }
    }
    pub(crate) fn same_update(&self, other: &Self) -> bool {
        match (&self.data, &other.data) {
            (OverlayData::Scalar(a, x), OverlayData::Scalar(b, y)) => Arc::ptr_eq(a, b) && x == y,
            (OverlayData::Definition(a), OverlayData::Definition(b)) => a.same_update(b),
            _ => false,
        }
    }
    #[cfg(test)]
    pub(crate) fn validate_source(
        &self,
        base: &Arc<AssetResourceSnapshot>,
        lease: MaterialPreviewLease,
    ) -> Result<(), String> {
        let OverlayData::Scalar(data, candidate) = &self.data else {
            return Err("完整 Draft 不能借用保存版本".into());
        };
        if data.author_owner.is_some() {
            return Err("作者来源不能作为保存版本使用".into());
        }
        Self::validate_resources(data, candidate, base, lease)
    }
    pub(crate) fn validate_render_source(
        &self,
        source: &MaterialPreviewSource,
        lease: MaterialPreviewLease,
    ) -> Result<(), String> {
        let OverlayData::Scalar(data, candidate) = &self.data else {
            let OverlayData::Definition(d) = &self.data else {
                unreachable!()
            };
            return d.validate(source, lease);
        };
        match (&data.author_owner, source) {
            (None, MaterialPreviewSource::Saved(base)) => {
                Self::validate_resources(data, candidate, base, lease)
            }
            (Some((key, owner)), MaterialPreviewSource::Author(proof)) => {
                if key != proof.key() || !owner.ptr_eq(&Arc::downgrade(proof)) {
                    return Err("作者来源已更新，请重新读取预览".into());
                }
                Self::validate_resources(data, candidate, proof.resources(), lease)
            }
            _ => Err("预览来源类型已变化，请等待当前数据".into()),
        }
    }
    fn validate_resources(
        data: &Qualification,
        candidate: &MaterialPreviewCandidate,
        base: &Arc<AssetResourceSnapshot>,
        lease: MaterialPreviewLease,
    ) -> Result<(), String> {
        if !data.base_owner.ptr_eq(&Arc::downgrade(base)) {
            return Err("材质预览完整闭包 owner 已变，必须重新授权并取得新资格".into());
        }
        if lease != data.lease
            || base.project != data.version.project
            || base.project_revision != data.version.project_revision
            || base.root != data.base_root
            || base.kind != db::AssetKind::Material
        {
            return Err("材质预览来源或会话/视图租约已失效".into());
        }
        let saved = base
            .materials
            .get(&base.root)
            .ok_or("材质保存快照缺少根版本")?;
        if !Arc::ptr_eq(saved, &data.base_material) {
            return Err("材质预览闭包发生变化，旧覆盖已退休".into());
        }
        validate_parameters(&candidate.parameters)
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
fn validate_texture_resources(
    base: &AssetResourceSnapshot,
    material: &MaterialAsset,
) -> Result<(), String> {
    if base.demand != cell_3d::display::ResourceDemand::FULL {
        return Err("作者预览需要完整纹理闭包".into());
    }
    for binding in &material.textures {
        // Descriptors retain authored floating/pinned refs. Resolve floating refs only
        // through this exact closure's current_versions; never normalize against a newer Catalog.
        let version = base
            .texture_version(binding.texture)
            .ok_or("作者纹理引用未在闭包解析")?;
        let texture = base.textures.get(&version).ok_or("作者纹理描述缺失")?;
        if base.prepared.mips(version, texture).is_none() {
            return Err("作者纹理像素尚未完整就绪".into());
        }
        if binding
            .transform
            .offset
            .into_iter()
            .chain(binding.transform.scale)
            .chain([binding.transform.rotation])
            .any(|v| !(v as f32).is_finite() || (v != 0. && v as f32 == 0.))
        {
            return Err("纹理变换超出 GPU f32 范围；作者值未改变".into());
        }
    }
    Ok(())
}
pub(crate) fn validate_parameters(model: &PbrBaseParameters) -> Result<(), String> {
    let PbrBaseParameters {
        base_color,
        metallic,
        roughness,
        emissive,
        normal_scale,
        occlusion_strength,
    } = model;
    model.validate().map_err(|e| e.to_string())?;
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

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "material_overlay_author_tests.rs"]
pub(crate) mod author_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "material_draft_overlay_tests.rs"]
pub(crate) mod draft_tests;
