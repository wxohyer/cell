//! 可复用的单值／区间滑块。指针租约、键盘编辑和浮层共用 EUI 路由边界；
//! 视觉过渡不对实际数值插值。
use super::{
    UiAction, UiActionKind, UiActionValue,
    visual::{lerp_color, multiply_alpha},
    widget::{
        EventState, SemanticsRole, Widget, WidgetId, WidgetInvalidation, WidgetSemantics,
        WidgetUpdate, estimate_text_size,
    },
};
use crate::geometry::rect_contains_non_empty as rect_contains;
use crate::{
    frame::Shadow,
    motion::{InteractionMotion, MotionTheme},
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use std::cell::Cell;
use uuid::Uuid;

mod methods;
mod widget_impl;
use methods::key_from_input;
#[cfg(test)]
mod tests;

/// 滑块轨道方向，确定布局和输入映射的主轴。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SliderOrientation {
    #[default]
    Horizontal,
    Vertical,
}
/// 滑块数值提示的显示策略，不改变数值或编辑生命周期。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SliderTooltipVisibility {
    #[default]
    Auto,
    Always,
    Hidden,
}
/// 具名刻度值；可作为独立于步长网格的精确选择候选。
#[derive(Clone, Debug, PartialEq)]
pub struct SliderMark {
    pub value: f32,
    pub label: String,
}
impl SliderMark {
    /// 保存刻度值与标签；范围筛选、去重和预算在 Slider::set_marks 中执行。
    pub fn new(value: f32, label: impl Into<String>) -> Self {
        Self {
            value,
            label: label.into(),
        }
    }
}

/// 拥有单值／区间值、范围约束及指针／键盘编辑基线的滑块；确认与取消通过统一动作流交付宿主。
#[derive(Clone, Debug)]
pub struct Slider {
    id: WidgetId,
    value: f32,
    upper: f32,
    min: f32,
    max: f32,
    step: Option<f32>,
    range: bool,
    orientation: SliderOrientation,
    reverse: bool,
    included: bool,
    draggable_track: bool,
    dots: bool,
    marks_only: bool,
    marks: Vec<SliderMark>,
    mark_label_width: Cell<f32>,
    tooltip_visibility: SliderTooltipVisibility,
    tooltip_format: String,
    viewport: Rect,
    enabled: bool,
    style: SliderStyle,
    bounds: Rect,
    dragging: bool,
    dragging_track: bool,
    active_handle: usize,
    hover_handle: Option<usize>,
    drag_offset: f32,
    last_axis: f32,
    drag_origin: f32,
    default_value: Option<f32>,
    last_click_at: Option<web_time::Instant>,
    last_click_pos: Vec2,
    drag_alt_fine: bool,
    fine_anchor: Option<(f32, f32)>,
    baseline: [f32; 2],
    keyboard_key: Option<crate::UiKey>,
    repeated_key: Option<crate::UiKey>,
    hovered: bool,
    focus_visible: bool,
    motion: InteractionMotion,
    theme_style: Option<fn(&crate::Theme, &mut SliderStyle)>,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}
/// 滑块轨道、填充、手柄、刻度和提示的外观配置，不持有交互值。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SliderStyle {
    pub preferred_size: Vec2,
    pub padding: Vec2,
    pub track_height: f32,
    pub track_color: Color32,
    pub rail_hover_color: Color32,
    pub track_corner_radii: CornerRadii,
    pub track_shadow: Option<Shadow>,
    pub track_border_color: Option<Color32>,
    pub track_border_width: f32,
    pub fill_color: Color32,
    pub fill_hover_color: Color32,
    pub fill_corner_radii: CornerRadii,
    pub handle_shape: SliderHandleShape,
    pub handle_color: Color32,
    pub handle_hover_color: Color32,
    pub handle_drag_color: Color32,
    pub handle_border_color: Option<Color32>,
    pub handle_border_width: f32,
    pub handle_shadow: Option<Shadow>,
    pub handle_active_border_color: Color32,
    pub handle_hover_scale: f32,
    pub handle_hover_border_width: f32,
    pub handle_hit_size: f32,
    pub disabled_track_color: Color32,
    pub disabled_fill_color: Color32,
    pub disabled_handle_border_color: Color32,
    pub focus_ring_color: Color32,
    pub focus_ring_width: f32,
    pub focus_ring_gap: f32,
    pub tooltip_background: Color32,
    pub tooltip_text_color: Color32,
    pub tooltip_font_size: f32,
    pub mark_font_size: f32,
    pub mark_color: Color32,
    pub mark_active_color: Color32,
    pub dot_size: f32,
}
impl SliderStyle {
    /// 从当前主题及给定角色生成样式快照；本方法不注册持续主题订阅。
    pub fn from_theme(theme: &Theme) -> Self {
        let p = theme.palette;
        let light = theme.mode == crate::style::ThemeMode::Light;
        let ink = if light {
            Color32::from_rgb(0, 0, 0)
        } else {
            Color32::from_rgb(255, 255, 255)
        };
        Self {
            preferred_size: Vec2::new(200., theme.metrics.control_height_compact),
            padding: Vec2::new(7., 6.),
            track_height: 4.,
            track_color: multiply_alpha(ink, if light { 0.12 } else { 0.18 }),
            rail_hover_color: multiply_alpha(ink, if light { 0.18 } else { 0.25 }),
            track_corner_radii: CornerRadii::same(2.),
            track_shadow: None,
            track_border_color: None,
            track_border_width: 0.,
            fill_color: p.accent,
            fill_hover_color: lerp_color(p.accent, Color32::white(), 0.15),
            fill_corner_radii: CornerRadii::same(2.),
            handle_shape: SliderHandleShape::Circle { radius: 5. },
            handle_color: Color32::white(),
            handle_hover_color: Color32::white(),
            handle_drag_color: Color32::white(),
            handle_border_color: Some(if light {
                Color32::from_rgba_unmultiplied(0, 0, 0, 42)
            } else {
                Color32::from_rgba_unmultiplied(255, 255, 255, 64)
            }),
            handle_border_width: 1.,
            handle_shadow: Some(Shadow {
                offset: Vec2::new(0., 1.),
                spread: 0.,
                blur: 3.,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, if light { 56 } else { 110 }),
            }),
            handle_active_border_color: p.accent,
            handle_hover_scale: 1.2,
            handle_hover_border_width: 1.5,
            handle_hit_size: 24.,
            disabled_track_color: multiply_alpha(ink, 0.04),
            disabled_fill_color: multiply_alpha(ink, 0.04),
            disabled_handle_border_color: lerp_color(p.field, p.muted, 0.45),
            focus_ring_color: p.accent,
            focus_ring_width: 6.,
            focus_ring_gap: 0.,
            tooltip_background: Color32::from_rgba_unmultiplied(0, 0, 0, 220),
            tooltip_text_color: Color32::from_rgb(255, 255, 255),
            tooltip_font_size: 14.,
            mark_font_size: 14.,
            mark_color: p.muted,
            mark_active_color: p.text,
            dot_size: 8.,
        }
    }
    /// 比较会影响测量或排列的样式字段，供调用方区分 Layout 与 Paint 失效。
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.preferred_size == other.preferred_size
            && self.padding == other.padding
            && self.mark_font_size == other.mark_font_size
    }
}
impl Default for SliderStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}
/// 一次内部滑块更新的标量结果与拖动边沿，由路由适配层转换为 Action。
#[derive(Clone, Copy, Debug, Default)]
pub struct SliderResponse {
    pub changed: bool,
    pub value: f32,
    pub drag_started: bool,
    pub drag_ended: bool,
}

/// 滑块的形状定义，支持矩形与圆形两种样式。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SliderHandleShape {
    Rect {
        size: Vec2,
        corner_radii: CornerRadii,
    },
    Circle {
        radius: f32,
    },
}

impl SliderHandleShape {
    fn half_extents(&self) -> Vec2 {
        match *self {
            SliderHandleShape::Rect { size, .. } => Vec2::new(size.x * 0.5, size.y * 0.5),
            SliderHandleShape::Circle { radius } => Vec2::splat(radius),
        }
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        center: Vec2,
        rect: Rect,
        color: Color32,
        border: Option<StrokeStyle>,
        shadow: Option<Shadow>,
    ) {
        match *self {
            SliderHandleShape::Rect { corner_radii, .. } => {
                if shadow.is_some() {
                    renderer.draw_rounded_rect_with_shadow(
                        rect,
                        corner_radii,
                        Some(color),
                        border,
                        shadow,
                    );
                } else {
                    renderer.draw_rounded_rect_aa(rect, corner_radii, Some(color), border);
                }
            }
            SliderHandleShape::Circle { .. } => {
                let radius = rect.width().min(rect.height()) * 0.5;
                let rounded_rect = Rect::from_center_size(center, Vec2::splat(radius * 2.0));
                if shadow.is_some() {
                    renderer.draw_rounded_rect_with_shadow(
                        rounded_rect,
                        radius,
                        Some(color),
                        border,
                        shadow,
                    );
                } else {
                    renderer.draw_rounded_rect_aa(rounded_rect, radius, Some(color), border);
                }
            }
        }
    }
}
