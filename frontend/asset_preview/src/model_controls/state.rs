//! Session-local model preview controls. None of these values author project data.
use crate::model_lighting::{
    DEFAULT_SKY_TIME_HOURS, EnvResolution, SkyField, SkySettings, is_builtin_panorama,
};
use crate::model_stage::{self, STAGE_COUNT, StageField, StageParameters, StageSurface};
use cell_3d::{
    asset::{ModelThumbnailView, TextureChannels, TextureUsage},
    projection::ResourceVersion,
};
use eui::ExternalImageId;
use math::Color32;

pub(crate) const MATERIAL_MAP_COUNT: usize = 14;
pub(crate) const AUTO_TRACE_BACKGROUND: usize = 5;
pub(super) const DEFAULT_STAGE_COLOR: Color32 = Color32::from_rgb(80, 88, 84);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ControlTab {
    Ray,
    #[default]
    Light,
    Material,
    Stage,
    Camera,
    Animation,
}

impl ControlTab {
    pub(super) const ALL: [Self; 6] = [
        Self::Ray,
        Self::Light,
        Self::Material,
        Self::Stage,
        Self::Camera,
        Self::Animation,
    ];

    pub(super) fn labels(self) -> (&'static str, &'static str) {
        match self {
            Self::Ray => ("光追", "光追参数"),
            Self::Light => ("灯光", "灯光环境"),
            Self::Material => ("材质", "网格材质"),
            Self::Stage => ("展台", "模型展台"),
            Self::Camera => ("相机", "相机参数"),
            Self::Animation => ("动画", "动画片段"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraField {
    Fov,
    Yaw,
    Pitch,
    Distance,
    Height,
}

pub(crate) const CAMERA_PRESETS: [(&str, f64, f64); 3] =
    [("正面", 0., 0.), ("四分之三", 45., 18.), ("右侧", 90., 0.)];
pub(crate) const THUMBNAIL_VIEW_CHOICES: [&str; 6] =
    ["正面", "四分之三", "右侧", "左侧", "背面", "顶视"];

impl CameraField {
    pub(super) fn range_and_step(self, ranges: [(f32, f32); 2]) -> ((f32, f32), f32) {
        let range = match self {
            Self::Fov => return ((15., 90.), 1.),
            Self::Yaw => return ((-180., 180.), 1.),
            Self::Pitch => return ((-90., 90.), 1.),
            Self::Distance => ranges[0],
            Self::Height => ranges[1],
        };
        let range = if range.1 > range.0 { range } else { (0., 1.) };
        (range, ((range.1 - range.0) / 1000.).max(0.001))
    }
}

use crate::model_backdrop::BackdropSettings;
pub use crate::model_backdrop::{BackdropField, BackdropMode};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ModelControlAction {
    BackdropMode(BackdropMode),
    BackdropField(BackdropField, f32),
    BackdropColor(Color32),
    GroundShadow(bool),
    GroundShadowOpacity(f32),
    ResetBackdropAuto(BackdropField),
    ResetBackdrop,
    Tab(ControlTab),
    Light(usize),
    StudioFill(f32),
    Sky(SkyField, f32),
    SkyTime(f32),
    EnvResolution(EnvResolution),
    ResetLighting,
    Stage(usize),
    StageParameter(StageField, f32),
    ResetStage,
    StageColor(Color32),
    Slot(usize),
    CameraPreset(usize),
    ResetCamera,
    Camera(CameraField, f32),
    ThumbnailView(ModelThumbnailView),
    Exposure(f32),
    Rotation(f32),
    Intensity(f32),
    SelectClip(usize),
    PlayClip(usize),
    Speed(f32),
    Loop(bool),
    ImportHdr,
    TraceChoice(TraceField, usize),
    TraceBounces(u8),
    TraceFilterGlossy(f32),
    TracePause,
    TraceCancel,
    Handled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TraceField {
    Samples,
    Scale,
    Batch,
    Display,
    Sampling,
    Normal,
    Mask,
    Diagnostic,
    Denoise,
    Background,
    ClampIndirect,
    FinalDenoise,
}

impl TraceField {
    pub(super) fn choices(self) -> (&'static str, &'static [&'static str]) {
        match self {
            Self::Samples => ("目标样本数", &["16 SPP", "64 SPP", "256 SPP", "1024 SPP"]),
            Self::Scale => ("渲染比例", &["25%", "50%", "65%", "100%"]),
            Self::Batch => (
                "每批像素上限",
                &[
                    "4,096 · 模型预览",
                    "65,536 · 交互优先",
                    "262,144 · 均衡",
                    "1,048,576 · 吞吐优先",
                ],
            ),
            Self::Display => ("输出曲线", &["高光压缩", "线性检查", "电影感 · ACES"]),
            Self::Sampling => ("采样方式", &["独立随机 · PCG", "蓝噪低差异 · Sobol"]),
            Self::Normal => ("法线高光滤波", &["原有滤波", "高光抗锯齿 · 实验"]),
            Self::Mask => ("Mask 滤波", &["原有 mip", "基底超采样 · 实验"]),
            Self::Diagnostic => ("显示模式", &["完整渲染", "世界法线", "深度"]),
            Self::Denoise => ("实时降噪", &["关闭", "轻度", "标准", "强力"]),
            Self::Background => ("背景", &["黑色", "环境", "白色", "18% 灰", "透明", "自动"]),
            Self::ClampIndirect => (
                "间接火萤钳制",
                &["关闭", "5.0 · 强抑制", "10.0 · 标准", "20.0 · 宽松"],
            ),
            Self::FinalDenoise => ("完成帧降噪", &["保持实时效果", "OIDN 高质量"]),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModelControlState {
    pub tab: ControlTab,
    pub light: usize,
    pub studio_fill: f32,
    pub sky: SkySettings,
    pub sky_time: f32,
    pub env_resolution: EnvResolution,
    pub(crate) backdrop: BackdropSettings,
    pub hdr_name: Option<String>,
    pub stage: usize,
    pub(crate) round_footprint: f32,
    pub(super) stage_parameters: [StageParameters; STAGE_COUNT],
    pub stage_color: Color32,
    pub material_slot: usize,
    pub(super) trace_choices: [usize; 12],
    pub trace_bounces: u8,
    pub trace_filter_glossy: f32,
}

impl Default for ModelControlState {
    fn default() -> Self {
        Self {
            tab: ControlTab::Light,
            light: 0,
            studio_fill: 1.,
            sky: SkySettings::default(),
            sky_time: DEFAULT_SKY_TIME_HOURS,
            env_resolution: EnvResolution::default(),
            backdrop: BackdropSettings::default(),
            hdr_name: None,
            stage: 0,
            round_footprint: model_stage::round_footprint(None),
            stage_parameters: Default::default(),
            stage_color: DEFAULT_STAGE_COLOR,
            material_slot: 0,
            // Samples=64, Scale=100%, Batch=262k, Display=Filmic, Sampling=Sobol+BlueNoise,
            // Normal=0, Mask=0, Diagnostic=Beauty, Denoise=Standard, Background=Auto, ClampIndirect=10.0
            // FinalDenoise=OIDN when available.
            trace_choices: [1, 3, 2, 2, 1, 0, 0, 0, 2, AUTO_TRACE_BACKGROUND, 2, 1],
            trace_bounces: 6,
            trace_filter_glossy: 0.5,
        }
    }
}
impl ModelControlState {
    pub fn stage_parameter(&self, field: StageField) -> Option<f32> {
        model_stage::fields(self.stage)
            .contains(&field)
            .then(|| self.stage_parameters[self.stage].get(self.stage, field, self.round_footprint))
    }

    pub(crate) fn stage_surface(&self) -> StageSurface {
        StageSurface {
            index: self.stage,
            color: self.stage_color,
            parameters: self.stage_parameters[self.stage],
        }
    }

    pub(crate) fn apply_stage(&mut self, action: ModelControlAction) -> bool {
        match action {
            ModelControlAction::Stage(i) if i < STAGE_COUNT => self.stage = i,
            ModelControlAction::StageParameter(field, value) => {
                let (_, (lo, hi), _) = field.spec();
                if !(lo..=hi).contains(&value) || self.stage_parameter(field).is_none() {
                    return false;
                }
                let current = &mut self.stage_parameters[self.stage];
                *current = current.with(field, value);
            }
            ModelControlAction::StageColor(color) => self.stage_color = color,
            ModelControlAction::ResetStage => {
                self.stage_parameters[self.stage] = Default::default()
            }
            _ => return false,
        }
        true
    }

    pub fn trace_choice(&self, field: TraceField) -> usize {
        self.trace_choices[field as usize]
    }

    pub fn trace_samples(&self) -> u32 {
        [16, 64, 256, 1024][self.trace_choice(TraceField::Samples)]
    }

    pub fn trace_scale(&self) -> f32 {
        [0.25, 0.5, 0.65, 1.][self.trace_choice(TraceField::Scale)]
    }

    pub fn trace_batch_pixels(&self) -> u32 {
        [4_096, 65_536, 262_144, 1_048_576][self.trace_choice(TraceField::Batch)]
    }

    #[cfg(feature = "pathtrace")]
    pub(crate) fn trace_display_profile(&self) -> render::pathtrace::tracer::TraceDisplayProfile {
        use cell_3d::render_recipe::RecipeDisplayProfile;
        use render::pathtrace::tracer::TraceDisplayProfile;
        [
            RecipeDisplayProfile::NarkowiczFit.into(),
            RecipeDisplayProfile::LinearClamp.into(),
            TraceDisplayProfile::Filmic,
        ][self.trace_choice(TraceField::Display)]
    }

    #[cfg(feature = "pathtrace")]
    pub fn trace_denoise_mode(&self) -> render::pathtrace::GpuDenoiseMode {
        use render::pathtrace::GpuDenoiseMode;
        [
            GpuDenoiseMode::Off,
            GpuDenoiseMode::Light,
            GpuDenoiseMode::Standard,
            GpuDenoiseMode::Strong,
        ][self.trace_choice(TraceField::Denoise)]
    }

    pub fn trace_clamp_indirect(&self) -> f32 {
        [0.0, 5.0, 10.0, 20.0][self.trace_choice(TraceField::ClampIndirect)]
    }

    pub fn apply(&mut self, action: &ModelControlAction) {
        match *action {
            ModelControlAction::Tab(tab) => self.tab = tab,
            ModelControlAction::Light(i)
                if crate::model_lighting::studio_profile(i).is_some()
                    || is_builtin_panorama(i)
                    || (i == 6 && self.hdr_name.is_some()) =>
            {
                self.light = i
            }
            ModelControlAction::Stage(_)
            | ModelControlAction::StageColor(_)
            | ModelControlAction::StageParameter(..)
            | ModelControlAction::ResetStage => {
                self.apply_stage(*action);
            }
            ModelControlAction::Slot(i) => self.material_slot = i,
            ModelControlAction::TraceChoice(field, index) if index < field.choices().1.len() => {
                self.trace_choices[field as usize] = index
            }
            ModelControlAction::TraceBounces(n) => self.trace_bounces = n.clamp(1, 32),
            ModelControlAction::TraceFilterGlossy(v) if v.is_finite() => {
                self.trace_filter_glossy = v.clamp(0.0, 1.0)
            }
            _ => {}
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelControlDetails {
    pub selection: String,
    pub materials: Vec<ControlMaterial>,
    pub material_sphere: Option<ExternalImageId>,
    pub material_maps: [Option<ExternalImageId>; MATERIAL_MAP_COUNT],
    pub clips: Vec<(String, f64)>,
    pub active_clip: Option<usize>,
    pub clip_time: f64,
    pub playing: bool,
    pub speed: f32,
    pub looping: bool,
    pub camera: [f32; 5],
    pub camera_range: [(f32, f32); 2],
    pub thumbnail_view: ModelThumbnailView,
    pub exposure: f32,
    pub rotation: f32,
    pub intensity: f32,
    pub backdrop_scale: f32,
    pub trace_preview: bool,
    pub trace_paused: bool,
    pub trace_cancelled: bool,
    pub trace_progress: (u32, u32),
    pub trace_size: Option<[u32; 2]>,
    pub trace_status: String,
    pub lighting_status: String,
}
#[derive(Clone, Debug, PartialEq)]
pub struct ControlMaterial {
    pub asset: Option<db::AssetId>,
    pub slot: Option<String>,
    pub version: Option<ResourceVersion>,
    pub name: String,
    pub maps: [ControlMaterialMap; MATERIAL_MAP_COUNT],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ControlMaterialMap {
    pub usage: TextureUsage,
    pub factor: Option<String>,
    pub binding: Option<ControlTextureBinding>,
}

impl ControlMaterialMap {
    pub(super) fn label(&self) -> &'static str {
        match self.usage {
            TextureUsage::BaseColor => "基础色",
            TextureUsage::MetallicRoughness => "金属度 / 粗糙度",
            TextureUsage::Normal => "法线",
            TextureUsage::Occlusion => "环境遮蔽",
            TextureUsage::Emissive => "自发光",
            TextureUsage::MatCap => "MatCap",
            TextureUsage::SpecularWeight => "镜面反射权重",
            TextureUsage::SpecularColor => "镜面反射颜色",
            TextureUsage::Transmission => "透射率",
            TextureUsage::Clearcoat => "清漆强度",
            TextureUsage::ClearcoatRoughness => "清漆粗糙度",
            TextureUsage::ClearcoatNormal => "清漆法线",
            TextureUsage::SheenColor => "光泽颜色",
            TextureUsage::SheenRoughness => "光泽粗糙度",
            TextureUsage::Anisotropy => "各向异性",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ControlTextureBinding {
    pub asset: db::AssetId,
    pub version: Option<ResourceVersion>,
    pub name: String,
    pub uv_set: u8,
    pub channels: TextureChannels,
    pub preview_available: bool,
}

impl ControlTextureBinding {
    pub(super) fn channel_label(&self) -> &'static str {
        match self.channels {
            TextureChannels::Rgba => "RGBA",
            TextureChannels::Rgb => "RGB",
            TextureChannels::Red => "R",
            TextureChannels::Green => "G",
            TextureChannels::Alpha => "A",
            TextureChannels::RoughnessGreenMetallicBlue => "G 粗糙度 · B 金属度",
            TextureChannels::NormalRgbPositiveY => "RGB · +Y",
        }
    }
}
