//! Session-local model preview controls. None of these values author project data.
use math::Color32;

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

    pub(super) fn labels(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Ray => ("光追", "PATH TRACING", "光追参数"),
            Self::Light => ("灯光", "LIGHTING", "灯光环境"),
            Self::Material => ("材质", "MATERIAL", "网格材质"),
            Self::Stage => ("展台", "STAGE", "模型展台"),
            Self::Camera => ("相机", "CAMERA", "相机参数"),
            Self::Animation => ("动画", "ANIMATION", "动画片段"),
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ModelControlAction {
    Tab(ControlTab),
    Light(usize),
    Stage(usize),
    StageColor(Color32),
    Slot(usize),
    CameraPreset(usize),
    Camera(CameraField, f32),
    Exposure(f32),
    Rotation(f32),
    Intensity(f32),
    PlayClip(usize),
    Speed(f32),
    Loop(bool),
    ImportHdr,
    TraceChoice(TraceField, usize),
    TraceBounces(u8),
    TraceAdvanced,
    Handled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TraceField {
    Samples,
    Resolution,
    Batch,
    Display,
    Sampling,
    Normal,
    Mask,
    Diagnostic,
    Denoise,
    Background,
}

impl TraceField {
    pub(super) fn choices(self) -> (&'static str, &'static [&'static str]) {
        match self {
            Self::Samples => ("目标采样", &["16 SPP", "64 SPP", "256 SPP", "1024 SPP"]),
            Self::Resolution => ("采样长边上限", &["256 px", "512 px", "768 px", "1024 px"]),
            Self::Batch => (
                "每批像素上限",
                &[
                    "4,096 · 模型预览",
                    "65,536 · 交互优先",
                    "262,144 · 均衡",
                    "1,048,576 · 吞吐优先",
                ],
            ),
            Self::Display => ("输出曲线", &["高光压缩", "线性检查"]),
            Self::Sampling => ("采样方式", &["独立随机", "低差异 · Sobol"]),
            Self::Normal => ("法线高光滤波", &["原有滤波", "高光抗锯齿 · 实验"]),
            Self::Mask => ("Mask 滤波", &["原有 mip", "基底超采样 · 实验"]),
            Self::Diagnostic => ("显示模式", &["完整渲染", "世界法线", "深度"]),
            Self::Denoise => ("OIDN 降噪", &["关闭", "启用", "启用并预滤辅助图"]),
            Self::Background => ("背景", &["黑色", "环境", "白色", "18% 灰", "透明"]),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModelControlState {
    pub tab: ControlTab,
    pub light: usize,
    pub hdr_name: Option<String>,
    pub stage: usize,
    pub stage_color: Color32,
    pub material_slot: usize,
    pub trace_choices: [usize; 10],
    pub trace_bounces: u8,
    pub trace_advanced: bool,
}

impl Default for ModelControlState {
    fn default() -> Self {
        Self {
            tab: ControlTab::Light,
            light: 0,
            hdr_name: None,
            stage: 0,
            stage_color: Color32::from_rgb(80, 88, 84),
            material_slot: 0,
            trace_choices: [1, 1, 0, 0, 0, 0, 0, 0, 0, 1],
            trace_bounces: 6,
            trace_advanced: false,
        }
    }
}
impl ModelControlState {
    pub fn apply(&mut self, action: &ModelControlAction) {
        match *action {
            ModelControlAction::Tab(tab) => self.tab = tab,
            ModelControlAction::Light(i) if i < 6 || (i == 6 && self.hdr_name.is_some()) => {
                self.light = i
            }
            ModelControlAction::Stage(i) if i < 3 => self.stage = i,
            ModelControlAction::StageColor(color) => self.stage_color = color,
            ModelControlAction::Slot(i) => self.material_slot = i,
            ModelControlAction::TraceChoice(field, index) if index < field.choices().1.len() => {
                self.trace_choices[field as usize] = index
            }
            ModelControlAction::TraceBounces(n) => self.trace_bounces = n.clamp(1, 32),
            ModelControlAction::TraceAdvanced => self.trace_advanced = !self.trace_advanced,
            _ => {}
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelControlDetails {
    pub selection: String,
    pub materials: Vec<ControlMaterial>,
    pub clips: Vec<(String, f32)>,
    pub active_clip: Option<usize>,
    pub playing: bool,
    pub speed: f32,
    pub looping: bool,
    pub camera: [f32; 5],
    pub camera_range: [(f32, f32); 2],
    pub exposure: f32,
    pub rotation: f32,
    pub intensity: f32,
    pub trace_preview: bool,
    pub trace_progress: (u32, u32),
    pub trace_status: String,
    pub lighting_status: String,
}
#[derive(Clone, Debug, PartialEq)]
pub struct ControlMaterial {
    pub asset: Option<db::AssetId>,
    pub name: String,
    pub color: Color32,
    pub metallic: f32,
    pub roughness: f32,
    pub channels: [String; 4],
}
