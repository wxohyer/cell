//! 画布 Pin 吸引、融合和排斥的展示参数。

use crate::blueprint_paint::PinRepulsionConfig;
use blueprint_editor::NodeId;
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
    CursorBrush,
    TargetBrush,
}

impl PinEffectGroup {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Fusion => "吸引与融合",
            Self::Repulsion => "排斥与液化",
            Self::CursorBrush => "游标画笔",
            Self::TargetBrush => "目标画笔",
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
    pub(crate) const DEFAULT: Self = Self {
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
}

/// 只影响当前 BlueprintViews 的绘制。默认值与正式画布一致。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PinEffectsTuning {
    pub(crate) fusion: PinFusionConfig,
    pub(crate) repulsion: PinRepulsionConfig,
    pub(crate) repulsion_range_ratio: f32,
    pub(crate) repulsion_fill_alpha: f32,
    pub(crate) repulsion_ring_width: f32,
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
        repulsion_range_ratio: 0.72,
        repulsion_fill_alpha: 28.,
        repulsion_ring_width: 2.2,
    };
}

macro_rules! pin_parameters {
    ($($name:ident, $group:ident, $key:literal, $label:literal, $min:literal, $max:literal, $step:literal, $($field:ident).+;)*) => {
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
    TipMaxPush, Repulsion, "tip_max_push", "游标最大偏移", 0., 24., 0.1, repulsion.tip_max_push;
    MaxWarpRatio, Repulsion, "max_warp_ratio", "最大形变比例", 0., 2., 0.01, repulsion.max_warp_ratio;
    RepulsionRangeRatio, Repulsion, "repulsion_range_ratio", "液化作用距离比例", 0.25, 1.5, 0.01, repulsion_range_ratio;
    RepulsionFillAlpha, Repulsion, "repulsion_fill_alpha", "游标填充不透明度", 0., 200., 1., repulsion_fill_alpha;
    RepulsionRingWidth, Repulsion, "repulsion_ring_width", "游标描边宽度", 0., 5., 0.05, repulsion_ring_width;
    CursorBrushOffset, CursorBrush, "cursor_brush_offset", "游标画笔偏移", 0., 2.5, 0.01, repulsion.cursor.brush_offset_ratio;
    CursorBrushSize, CursorBrush, "cursor_brush_size", "游标画笔大小", 0., 300., 1., repulsion.cursor.brush_size;
    CursorBrushPressure, CursorBrush, "cursor_brush_pressure", "游标画笔压力", 0., 100., 1., repulsion.cursor.brush_pressure;
    CursorMaxPush, CursorBrush, "cursor_max_push", "游标画笔推挤上限", 0., 2., 0.01, repulsion.cursor.max_push_ratio;
    TargetBrushOffset, TargetBrush, "target_brush_offset", "目标画笔偏移", 0., 2.5, 0.01, repulsion.target.brush_offset_ratio;
    TargetBrushSize, TargetBrush, "target_brush_size", "目标画笔大小", 0., 300., 1., repulsion.target.brush_size;
    TargetBrushPressure, TargetBrush, "target_brush_pressure", "目标画笔压力", 0., 100., 1., repulsion.target.brush_pressure;
    TargetMaxPush, TargetBrush, "target_max_push", "目标画笔推挤上限", 0., 2., 0.01, repulsion.target.max_push_ratio;
}

#[cfg(test)]
mod tests;
