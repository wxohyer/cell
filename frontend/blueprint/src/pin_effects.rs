//! 画布 Pin 吸引、融合和排斥的展示参数。

use blueprint_editor::NodeId;
use eui::UiLiquifyBulgeBrush;
use math::Vec2;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PinEffectsPreview {
    pub source_node: NodeId,
    pub source_pin: usize,
    pub target_node: NodeId,
    pub target_pin: usize,
    /// 指针相对目标 Pin 的图坐标偏移。
    pub offset: Vec2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinEffectGroup {
    Fusion,
    Repulsion,
    Dissolve,
}

impl PinEffectGroup {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Fusion => "吸引与融合",
            Self::Repulsion => "排斥与液化",
            Self::Dissolve => "删除消散",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PinFusionConfig {
    pub(crate) range: f32,
    pub(crate) magnetic_pull: f32,
    pub(crate) cursor_radius: f32,
    pub(crate) target_radius: f32,
    pub(crate) target_growth: f32,
    pub(crate) growth_speed: f32,
    pub(crate) softness: f32,
    pub(crate) softness_boost: f32,
    pub(crate) softness_distance_ratio: f32,
    pub(crate) softness_limit: f32,
    pub(crate) target_color_mix: f32,
    pub(crate) open_alpha: f32,
    pub(crate) joined_alpha: f32,
}

impl PinFusionConfig {
    const FLOW: Self = Self {
        range: 48.,
        magnetic_pull: 0.28,
        cursor_radius: 5.5,
        target_radius: 5.5,
        target_growth: 0.2,
        growth_speed: 4.,
        softness: 40.,
        softness_boost: 8.,
        softness_distance_ratio: 1.4,
        softness_limit: 48.,
        target_color_mix: 0.45,
        open_alpha: 150.,
        joined_alpha: 240.,
    };

    pub(crate) fn for_pin(self, ty: blueprint_editor::PinType) -> Self {
        if ty == blueprint_editor::PinType::Flow {
            Self::FLOW
        } else {
            self
        }
    }

    pub(crate) const DEFAULT: Self = Self {
        range: 18.5,
        magnetic_pull: 0.2,
        cursor_radius: 5.5,
        target_radius: 5.5,
        target_growth: 0.14,
        growth_speed: 3.8,
        softness: 16.9,
        softness_boost: 7.5,
        softness_distance_ratio: 1.2,
        softness_limit: 12.8,
        target_color_mix: 0.58,
        open_alpha: 150.0,
        joined_alpha: 240.0,
    };
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PinRepulsionConfig {
    /// 不兼容 Pin 的感应半径（图坐标逻辑像素）。
    pub(crate) range: f32,
    /// 线头与互斥目标外轮廓的最小间距（图坐标逻辑像素）。
    pub(crate) min_gap: f32,
    /// 期望笔刷半径，绘制时按配置上限平滑限制实际范围。
    pub(crate) brush_size: f32,
    /// 实际笔刷半径平滑趋近的上限（图坐标逻辑像素）。
    pub(crate) brush_limit: f32,
    /// 画笔压力（百分比）。
    pub(crate) brush_pressure: f32,
    /// 融合时保留的排斥画笔压力比例（百分比）。
    pub(crate) fusion_pressure: f32,
    pub(crate) coefficient: f32,
    pub(crate) iterations: f32,
}

impl PinRepulsionConfig {
    const DEFAULT: Self = Self {
        range: 20.0,
        min_gap: 0.1,
        brush_size: 38.0,
        brush_limit: 15.083334,
        brush_pressure: 67.0,
        fusion_pressure: 74.0,
        coefficient: 0.77,
        iterations: 2.0,
    };
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct DissolveConfig {
    pub duration: f32,
    pub particles: f32,
    pub size: f32,
    pub drift: f32,
    pub lift: f32,
    pub turbulence: f32,
    pub glow: f32,
}

/// 只影响当前 BlueprintViews 的绘制。默认值与正式画布一致。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PinEffectsTuning {
    pub(crate) fusion: PinFusionConfig,
    pub(crate) repulsion: PinRepulsionConfig,
    pub(crate) dissolve: DissolveConfig,
}

impl Default for PinEffectsTuning {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl PinEffectsTuning {
    pub const DEFAULT: Self = Self {
        fusion: PinFusionConfig::DEFAULT,
        repulsion: PinRepulsionConfig::DEFAULT,
        dissolve: DissolveConfig {
            duration: 0.85,
            particles: 520.,
            size: 2.25,
            drift: 115.,
            lift: 58.,
            turbulence: 28.,
            glow: 0.65,
        },
    };
}

macro_rules! pin_parameters {
    ($($name:ident, $group:ident, $key:literal, $label:literal, $min:literal, $max:expr, $step:expr, $($field:ident).+;)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum PinEffectParameter {
            $($name,)*
        }

        impl PinEffectParameter {
            pub const ALL: &'static [Self] = &[$(Self::$name,)*];

            pub const fn group(self) -> PinEffectGroup {
                match self {
                    $(Self::$name => PinEffectGroup::$group,)*
                }
            }

            pub const fn label(self) -> &'static str {
                match self {
                    $(Self::$name => $label,)*
                }
            }

            /// Stable identifier for hosts that persist a tuning preset.
            pub const fn key(self) -> &'static str {
                match self {
                    $(Self::$name => $key,)*
                }
            }

            pub const fn range(self) -> (f32, f32) {
                match self {
                    $(Self::$name => ($min, $max),)*
                }
            }

            pub const fn step(self) -> f32 {
                match self {
                    $(Self::$name => $step,)*
                }
            }

            fn value_mut(self, tuning: &mut PinEffectsTuning) -> &mut f32 {
                match self {
                    $(Self::$name => &mut tuning.$($field).+,)*
                }
            }
        }

        impl PinEffectsTuning {
            pub fn value(self, parameter: PinEffectParameter) -> f32 {
                match parameter {
                    $(PinEffectParameter::$name => self.$($field).+,)*
                }
            }

            /// 应用有限数值并限制到滑杆范围。返回绘制参数是否变化。
            pub fn set(&mut self, parameter: PinEffectParameter, value: f32) -> bool {
                if !value.is_finite() {
                    return false;
                }
                let (min, max) = parameter.range();
                let value = value.clamp(min, max);
                let value = if matches!(parameter, PinEffectParameter::RepulsionIterations | PinEffectParameter::DissolveParticles) {
                    value.round()
                } else {
                    value
                };
                let previous = parameter.value_mut(self);
                if *previous == value {
                    return false;
                }
                *previous = value;
                true
            }
        }
    };
}

pin_parameters! {
    FusionRange, Fusion, "fusion_range", "视觉感应距离", 12., 120., 0.5, fusion.range;
    MagneticPull, Fusion, "magnetic_pull", "磁吸强度", 0., 0.85, 0.01, fusion.magnetic_pull;
    CursorRadius, Fusion, "cursor_radius", "游标融合半径", 2., 12., 0.1, fusion.cursor_radius;
    TargetRadius, Fusion, "target_radius", "目标融合半径", 2., 12., 0.1, fusion.target_radius;
    TargetGrowth, Fusion, "target_growth", "目标膨胀比例", 0., 0.7, 0.01, fusion.target_growth;
    GrowthSpeed, Fusion, "growth_speed", "膨胀速度", 0., 8., 0.1, fusion.growth_speed;
    Softness, Fusion, "softness", "融合基础柔度", 0., 48., 0.1, fusion.softness;
    SoftnessBoost, Fusion, "softness_boost", "靠近时增加柔度", 0., 48., 0.1, fusion.softness_boost;
    SoftnessDistanceRatio, Fusion, "softness_distance_ratio", "随距离收缩柔度", 0., 4., 0.05, fusion.softness_distance_ratio;
    SoftnessLimit, Fusion, "softness_limit", "柔度上限", 0.1, 48., 0.1, fusion.softness_limit;
    TargetColorMix, Fusion, "target_color_mix", "目标类型色混合", 0., 1., 0.01, fusion.target_color_mix;
    OpenAlpha, Fusion, "open_alpha", "融合前不透明度", 0., 255., 1., fusion.open_alpha;
    JoinedAlpha, Fusion, "joined_alpha", "融合后不透明度", 0., 255., 1., fusion.joined_alpha;
    DissolveDuration, Dissolve, "dissolve_duration", "时长（秒）", 0.25, 3., 0.05, dissolve.duration;
    DissolveParticles, Dissolve, "dissolve_particles", "碎片数量", 80., 1600., 10., dissolve.particles;
    DissolveSize, Dissolve, "dissolve_size", "碎片大小", 1., 10., 0.25, dissolve.size;
    DissolveDrift, Dissolve, "dissolve_drift", "水平飘移", -320., 320., 5., dissolve.drift;
    DissolveLift, Dissolve, "dissolve_lift", "上扬距离", -160., 320., 5., dissolve.lift;
    DissolveTurbulence, Dissolve, "dissolve_turbulence", "扰动幅度", 0., 120., 1., dissolve.turbulence;
    DissolveGlow, Dissolve, "dissolve_glow", "辉光强度", 0., 1., 0.01, dissolve.glow;
    RepulsionRange, Repulsion, "repulsion_range", "感应距离", 20., 80., 0.5, repulsion.range;
    RepulsionMinGap, Repulsion, "repulsion_min_gap", "最小间距", 0., 2., 0.05, repulsion.min_gap;
    RepulsionBrushSize, Repulsion, "repulsion_brush_size", "画笔大小", 0., 300., 1., repulsion.brush_size;
    RepulsionBrushLimit, Repulsion, "repulsion_brush_limit", "平滑上限（0 关闭）", 0., 32., 1. / 12., repulsion.brush_limit;
    RepulsionBrushPressure, Repulsion, "repulsion_brush_pressure", "画笔压力", 0., 100., 1., repulsion.brush_pressure;
    RepulsionFusionPressure, Repulsion, "repulsion_fusion_pressure", "融合时排斥压力比例 (%)", 0., 100., 1., repulsion.fusion_pressure;
    RepulsionCoefficient, Repulsion, "repulsion_coefficient", "膨胀系数", 0., 1., 0.01, repulsion.coefficient;
    RepulsionIterations, Repulsion, "repulsion_iterations", "膨胀次数", 0., UiLiquifyBulgeBrush::MAX_ITERATIONS as f32, 1., repulsion.iterations;
}

#[cfg(test)]
mod tests;
