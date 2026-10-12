//! Structurally checked, immutable handoff from the Host's authorized frozen recipe resolver.
//! This owns no read authorization; the Host must guard its original session before installation.
use crate::render_recipe_inspector::{RecipeAuthorVersion, RecipeCandidateKind, RecipeViewLease};
use cell_3d::{asset::*, projection::ResourceVersion, render_recipe::*};
use db::BlobId;
use render::three_d::*;
use scene_editor::AssetResourceSnapshot;
use std::sync::Arc;
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecipePreviewEnvironmentKey {
    Black,
    BuiltinNeutral,
    Texture {
        version: ResourceVersion,
        content_hash: BlobId,
        mip_fingerprint: BlobId,
    },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecipePreviewBaseline {
    pub author_cursor: Option<cell_project::ProjectEditCursor>,
    pub saved_revision: Option<db::AssetRevisionId>,
    pub dirty: bool,
    pub content_hash: BlobId,
}
/// A transient read lock is not source revocation and never grants display authority.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecipePreviewBaselineState {
    Ready(RecipePreviewBaseline),
    PendingBusy,
    Unavailable,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecipePreviewKey {
    pub baseline: RecipePreviewBaseline,
    pub version: RecipeAuthorVersion,
    pub lease: RecipeViewLease,
    pub options_generation: u64,
    pub candidate_generation: u64,
    pub kind: RecipeCandidateKind,
    pub model: ResourceVersion,
    pub environment: RecipePreviewEnvironmentKey,
}
#[derive(Debug)]
pub struct RecipePreviewData {
    key: RecipePreviewKey,
    definition: Arc<AuthorRecipeDefinition>,
    model: Arc<AssetResourceSnapshot>,
    environment: Option<Arc<AssetResourceSnapshot>>,
    prepared: Arc<PreparedEnvironment>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecipeRasterCapability {
    pub unavailable: Vec<&'static str>,
    pub deferred: Vec<&'static str>,
}
impl RecipeRasterCapability {
    pub fn ready(&self) -> bool {
        self.unavailable.is_empty()
    }
    pub fn text(&self) -> String {
        if !self.ready() {
            format!("光栅预览不可用：{}", self.unavailable.join("；"))
        } else {
            "光栅预览：模型、相机、环境、背景与曝光\n采样、降噪与追踪质量仅保存，光栅不执行".into()
        }
    }
}
/// Presentation only: describe active author blocks already carried by a frozen
/// source. This neither validates materials nor changes renderer/Apply authority.
pub(crate) fn raster_approximation_text<'a>(
    materials: impl IntoIterator<Item = &'a MaterialAsset>,
) -> Option<String> {
    let mut notes = Vec::new();
    for material in materials {
        let MaterialModel::Pbr { extensions, .. } = &material.model else {
            continue;
        };
        let glass = if extensions.transmission.factor != 0. {
            Some(
                if extensions.transmission.profile == PbrTransmissionProfile::Solid {
                    "玻璃：折射、估厚与吸收近似，无透明阴影/焦散"
                } else {
                    "薄片：屏幕折射与粗糙过滤近似，无透明阴影/焦散"
                },
            )
        } else {
            None
        };
        for note in [
            glass,
            extensions
                .anisotropy
                .is_enabled()
                .then_some("各向异性：环境高光采用实时过滤近似"),
            extensions
                .sheen
                .is_enabled()
                .then_some("布料光泽：纤维反射近似，环境采用有限采样"),
            extensions
                .subsurface
                .is_enabled()
                .then_some("次表面：包裹照明近似，无真实厚度/体内散射"),
        ]
        .into_iter()
        .flatten()
        {
            if !notes.contains(&note) {
                notes.push(note);
            }
        }
    }
    (!notes.is_empty()).then(|| format!("光栅实时近似 · {}", notes.join("\n")))
}
impl RecipePreviewData {
    pub fn new(
        key: RecipePreviewKey,
        definition: Arc<AuthorRecipeDefinition>,
        model: Arc<AssetResourceSnapshot>,
        environment: Option<Arc<AssetResourceSnapshot>>,
        prepared: Arc<PreparedEnvironment>,
    ) -> Result<Self, String> {
        definition.validate().map_err(|e| e.to_string())?;
        let RecipeSource::Model { model: r } = definition.source else {
            return Err("配方来源尚未绑定".into());
        };
        check_snapshot(&model, &key, db::AssetKind::Model, key.model, r)?;
        if !model.models.contains_key(&model.root)
            || model.demand != cell_3d::display::ResourceDemand::FULL
        {
            return Err("模型来源没有完整依赖与几何资格".into());
        }
        match (&definition.environment, &key.environment, &environment) {
            (RecipeEnvironment::None, RecipePreviewEnvironmentKey::Black, None) => {
                if prepared.digest() != constant_digest(0.) {
                    return Err("黑环境准备值与来源不符".into());
                }
            }
            (
                RecipeEnvironment::Builtin {
                    profile: RecipeBuiltinEnvironment::NeutralStudio,
                },
                RecipePreviewEnvironmentKey::BuiltinNeutral,
                None,
            ) => {
                if prepared.digest() != constant_digest(0.04) {
                    return Err("中性环境准备值与固定来源不符".into());
                }
            }
            (
                RecipeEnvironment::Texture { texture, .. },
                RecipePreviewEnvironmentKey::Texture {
                    version,
                    mip_fingerprint,
                    ..
                },
                Some(env),
            ) => {
                check_snapshot(env, &key, db::AssetKind::Texture, *version, *texture)?;
                let t = env.textures.get(version).ok_or("环境快照缺精确纹理")?;
                if t.format != PixelFormat::Rgba16Float
                    || t.origin != PixelOrigin::TopLeft
                    || t.mip_fingerprint().map_err(|e| e.to_string())? != *mip_fingerprint
                    || env.prepared.mips(*version, t).is_none()
                {
                    return Err("环境格式、身份或sealed mip证明不匹配".into());
                }
                // Prepared radiance belongs to the Host sealed bridge; no pixel copy/convolution here.
            }
            _ => return Err("环境定义与精确来源资格不匹配".into()),
        }
        Ok(Self {
            key,
            definition,
            model,
            environment,
            prepared,
        })
    }
    pub fn key(&self) -> &RecipePreviewKey {
        &self.key
    }
    pub fn definition(&self) -> &AuthorRecipeDefinition {
        &self.definition
    }
    pub fn model(&self) -> &Arc<AssetResourceSnapshot> {
        &self.model
    }
    pub fn environment_snapshot(&self) -> Option<&Arc<AssetResourceSnapshot>> {
        self.environment.as_ref()
    }
    pub fn prepared_environment(&self) -> &Arc<PreparedEnvironment> {
        &self.prepared
    }
    /// Visible feedback from existing source facts; unavailable capability keeps
    /// its original priority and its original admission predicates.
    pub fn raster_capability_text(&self) -> String {
        let capability = self.capability();
        let text = capability.text();
        if !capability.ready() {
            return text;
        }
        match raster_approximation_text(self.model.materials.values().map(Arc::as_ref)) {
            Some(note) => format!("{text}\n{note}"),
            None => text,
        }
    }
    pub fn capability(&self) -> RecipeRasterCapability {
        let d = &self.definition;
        let mut unavailable = vec![];
        if !matches!(d.settings.stage, RecipeStage::None) {
            unavailable.push("展示台组合尚未接入光栅预览");
        }
        if !matches!(
            d.settings.lighting,
            RecipeLighting::Source | RecipeLighting::None
        ) {
            unavailable.push("工作室灯组尚未接入光栅预览");
        }
        if d.settings.trace.diagnostic != RecipeDiagnostic::Beauty {
            unavailable.push("诊断输出尚未接入光栅预览");
        }
        if d.settings.trace.shadow_catcher.is_some() {
            unavailable.push("阴影接收器尚未接入光栅预览");
        }
        if d.settings.trace.grounded_background.is_some() {
            unavailable.push("接地环境投影尚未接入此预览");
        }
        if d.settings.trace.environment_intensity > 16. {
            unavailable.push("环境强度超过光栅预览支持范围");
        }
        let size = d.settings.output.size;
        if fixed_camera_from_recipe(
            &d.settings.camera,
            math::Vec2::new(size[0] as f32, size[1] as f32),
        )
        .is_err()
        {
            unavailable.push("当前相机无法生成光栅深度投影");
        }
        RecipeRasterCapability {
            unavailable,
            deferred: vec!["SPP/采样批次/降噪/追踪反弹与过滤参数由光追执行"],
        }
    }
    pub(crate) fn raster_settings(
        &self,
    ) -> Result<crate::model_preview::ModelRecipeRaster, String> {
        let cap = self.capability();
        if !cap.ready() {
            return Err(cap.text());
        }
        let d = &self.definition;
        Ok(crate::model_preview::ModelRecipeRaster {
            camera: d.settings.camera.clone(),
            environment: self.prepared.clone(),
            environment_settings: StudioEnvironment {
                intensity: d.settings.trace.environment_intensity,
                rotation_radians: d.settings.trace.environment_rotation_radians,
                background: d.settings.trace.background == RecipeBackground::Environment,
            },
            display: PreviewDisplay {
                display_profile: d.settings.output.display_profile,
                content_size: Some((d.settings.output.size[0], d.settings.output.size[1])),
                background: match d.settings.trace.background {
                    RecipeBackground::Environment => None,
                    RecipeBackground::White => Some(PreviewBackground::Opaque([1.; 3])),
                    RecipeBackground::Gray => Some(PreviewBackground::Opaque([0.18; 3])),
                    RecipeBackground::Black => Some(PreviewBackground::Opaque([0.; 3])),
                    RecipeBackground::Transparent => Some(PreviewBackground::Transparent),
                },
                grounded_environment: None,
            },
            exposure: 2f32.powf(d.settings.output.exposure_ev),
            source_lights: matches!(d.settings.lighting, RecipeLighting::Source),
        })
    }
}
// Floating roots have already been resolved against the Host's sealed Catalog and
// rechecked at installation. Root Pending uses an exact version, so current_versions
// only describes floating dependencies; it is not another root-authority map.
fn check_snapshot(
    s: &AssetResourceSnapshot,
    key: &RecipePreviewKey,
    kind: db::AssetKind,
    version: ResourceVersion,
    r: AssetRef,
) -> Result<(), String> {
    if s.project != key.version.project
        || s.project_revision != key.version.project_revision
        || s.root != version
        || s.kind != kind
        || r.asset != version.asset
        || r.revision.is_some_and(|v| v != version.revision)
    {
        return Err("配方来源Project/PR/类型或完整精确版本不匹配".into());
    }
    Ok(())
}
fn constant_digest(value: f32) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(b"cell.static.equirect.rgb32.v1");
    h.update(1u32.to_le_bytes());
    h.update(1u32.to_le_bytes());
    for _ in 0..3 {
        h.update(value.to_bits().to_le_bytes());
    }
    h.finalize().into()
}
