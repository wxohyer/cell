//! 滑杆控件，把指针位置映射为指定范围内的数值。

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    UiAction, UiActionKind, UiActionValue,
    visual::{lerp_color, multiply_alpha},
    widget::{
        EventState, SemanticsRole, Widget, WidgetId, WidgetInvalidation, WidgetSemantics,
        WidgetUpdate,
    },
};
use crate::{
    frame::Shadow,
    motion::{InteractionMotion, MotionTheme},
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// 水平滑杆控件，可通过拖拽调整数值
#[derive(Clone, Debug)]
/// 在数值范围内拖动选择的滑杆控件。
pub struct Slider {
    id: WidgetId,
    value: f32,
    min: f32,
    max: f32,
    step: Option<f32>,
    enabled: bool,
    style: SliderStyle,
    bounds: Rect,
    dragging: bool,
    hovered: bool,
    focus_visible: bool,
    motion: InteractionMotion,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Slider {
    pub fn new(min: f32, max: f32) -> Self {
        Self::themed(min, max, SliderStyle::from_theme(&Theme::default()), true)
    }

    pub fn with_style(min: f32, max: f32, style: SliderStyle) -> Self {
        Self::themed(min, max, style, false)
    }

    fn themed(min: f32, max: f32, style: SliderStyle, theme_managed: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            value: min,
            min,
            max: max.max(min + f32::EPSILON),
            step: None,
            enabled: true,
            style,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dragging: false,
            hovered: false,
            focus_visible: false,
            motion: InteractionMotion::default(),
            theme_managed,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn value(&self) -> f32 {
        self.value
    }

    /// Normalize a host value using the same constraints as set_value, without mutation.
    pub fn normalize_value(&self, value: f32) -> f32 {
        self.quantize(value)
    }

    pub fn set_value(&mut self, value: f32) {
        let quantized = self.normalize_value(value);
        if (self.value - quantized).abs() > f32::EPSILON {
            self.value = quantized;
            self.dirty = true;
        }
    }

    pub fn set_step(&mut self, step: Option<f32>) {
        let filtered = step.filter(|s| *s > 0.0);
        if self.step != filtered {
            self.step = filtered;
            self.dirty = true;
        }
        let quantized = self.quantize(self.value);
        if (self.value - quantized).abs() > f32::EPSILON {
            self.value = quantized;
            self.dirty = true;
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled == enabled {
            return;
        }
        self.enabled = enabled;
        if !enabled {
            self.dragging = false;
            self.hovered = false;
            self.focus_visible = false;
            self.motion.snap_to(false, false, false);
        }
        self.dirty = true;
    }

    pub fn style(&self) -> &SliderStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut SliderStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    fn normalized(&self) -> f32 {
        if self.max <= self.min {
            0.0
        } else {
            ((self.value - self.min) / (self.max - self.min)).clamp(0.0, 1.0)
        }
    }

    fn value_from_normalized(&self, t: f32) -> f32 {
        let value = self.min + (self.max - self.min) * t.clamp(0.0, 1.0);
        self.quantize(value)
    }

    fn quantize(&self, value: f32) -> f32 {
        let clamped = value.clamp(self.min, self.max);
        if let Some(step) = self.step {
            let steps = ((clamped - self.min) / step).round();
            (self.min + steps * step).clamp(self.min, self.max)
        } else {
            clamped
        }
    }

    fn track_rect(&self) -> Rect {
        let padding = self.style.padding;
        let min = Vec2::new(
            self.bounds.min.x + padding.x,
            self.bounds.min.y + (self.bounds.height() - self.style.track_height) * 0.5,
        );
        Rect::from_min_max(
            min,
            Vec2::new(
                self.bounds.max.x - padding.x,
                min.y + self.style.track_height,
            ),
        )
    }

    fn set_layout_rect(&mut self, rect: Rect) {
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
        }
        self.layout_dirty = false;
    }

    fn handle_center(&self, track: Rect) -> Vec2 {
        let t = self.normalized();
        let track_width = track.max.x - track.min.x;
        Vec2::new(
            track.min.x + track_width * t,
            (track.min.y + track.max.y) * 0.5,
        )
    }

    fn handle_rect(&self) -> Rect {
        let track = self.track_rect();
        let center = self.handle_center(track);
        let half = self.style.handle_shape.half_extents();
        Rect::from_min_max(
            Vec2::new(center.x - half.x, center.y - half.y),
            Vec2::new(center.x + half.x, center.y + half.y),
        )
    }

    fn update_from_pointer(&mut self, pointer_pos: Vec2) -> bool {
        let track = self.track_rect();
        let track_width = track.max.x - track.min.x;
        let t = if track_width <= f32::EPSILON {
            0.0
        } else {
            ((pointer_pos.x - track.min.x) / track_width).clamp(0.0, 1.0)
        };
        let new_value = self.value_from_normalized(t);
        self.accept_user_value(new_value)
    }
    fn accept_user_value(&mut self, value: f32) -> bool {
        let value = self.normalize_value(value);
        if (value - self.value).abs() > f32::EPSILON {
            self.value = value;
            self.dirty = true;
            true
        } else {
            false
        }
    }

    pub fn update_interaction(&mut self, interaction: EventState) -> SliderResponse {
        let mut response = SliderResponse::default();

        if !self.enabled {
            return response;
        }

        if self.focus_visible != interaction.focus_visible {
            self.focus_visible = interaction.focus_visible;
            self.dirty = true;
        }

        if let Some(pointer_state) = interaction.pointer {
            let handle = self.handle_rect();
            let track = self.track_rect();
            let inside_handle = self
                .style
                .handle_shape
                .contains(handle, pointer_state.position);
            let inside_track = rect_contains(track, pointer_state.position);

            let new_hovered = inside_handle || inside_track;
            if self.hovered != new_hovered {
                self.hovered = new_hovered;
                self.dirty = true;
            }

            if pointer_state.pressed && (inside_handle || inside_track) {
                self.dragging = true;
                self.dirty = true;
                response.drag_started = true;
            }

            if self.dragging {
                if self.update_from_pointer(pointer_state.position) {
                    response.changed = true;
                    response.value = self.value;
                }

                if pointer_state.released {
                    if self.dragging {
                        self.dragging = false;
                        self.dirty = true;
                    }
                    response.drag_ended = true;
                }
            }
        } else {
            if self.hovered {
                self.hovered = false;
                self.dirty = true;
            }
            if self.dragging {
                self.dragging = false;
                self.dirty = true;
                response.drag_ended = true;
            }
        }

        response
    }

    pub(crate) fn advance_motion(&mut self, delta_seconds: f32, theme: MotionTheme) {
        if self.motion.update(
            self.hovered,
            self.dragging,
            self.focus_visible,
            delta_seconds,
            theme,
        ) {
            self.dirty = true;
        }
    }
}

impl Widget for Slider {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn is_focusable(&self) -> bool {
        self.enabled
    }

    fn is_enabled(&self) -> bool {
        self.enabled
    }

    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        if target != self.id || !self.enabled {
            return None;
        }
        let crate::SemanticsAction::SetValue(text) = action else {
            return None;
        };
        let value = text.parse::<f64>().ok().filter(|v| v.is_finite())?;
        let value = value.clamp(f64::from(self.min), f64::from(self.max)) as f32;
        let changed = self.accept_user_value(value);
        Some(if changed {
            WidgetUpdate::default().with_action(
                UiAction::new(self.id, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Number(f64::from(self.value))),
            )
        } else {
            WidgetUpdate::default()
        })
    }

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::Slider,
            actions: vec![crate::SemanticsActionKind::SetValue],
            value: Some(self.value.to_string()),
            ..WidgetSemantics::default()
        }
    }

    fn update_frame(&mut self, delta_seconds: f32, motion_theme: MotionTheme) -> WidgetUpdate {
        self.advance_motion(delta_seconds, motion_theme);
        WidgetUpdate::default()
    }

    fn apply_event_state(
        &mut self,
        interaction: EventState,
        delta_seconds: f32,
        motion_theme: MotionTheme,
    ) -> WidgetUpdate {
        let response = Slider::update_interaction(self, interaction);
        self.advance_motion(delta_seconds, motion_theme);
        let value = || UiActionValue::Number(f64::from(self.value));
        let mut output = WidgetUpdate::default();
        if response.drag_started {
            output
                .actions
                .push(UiAction::new(self.id, UiActionKind::Pressed).with_value(value()));
        }
        if response.changed {
            output
                .actions
                .push(UiAction::new(self.id, UiActionKind::ValueChanged).with_value(value()));
        }
        if response.drag_ended {
            output
                .actions
                .push(UiAction::new(self.id, UiActionKind::Released).with_value(value()));
        }
        output
    }

    fn preferred_size(&self) -> Vec2 {
        self.style.preferred_size
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = Vec2::new(
            self.style.preferred_size.x.min(max_size.x),
            self.style.preferred_size.y.min(max_size.y),
        );
        self.set_layout_rect(Rect::from_min_max(origin, origin + size));
    }

    fn layout_support(&self) -> crate::layout::LayoutSupport {
        crate::layout::LayoutSupport::Slot
    }

    fn arrange_in_slot(&mut self, rect: Rect) {
        self.set_layout_rect(rect);
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let track = self.track_rect();
        let track_width = track.max.x - track.min.x;
        let fill_max_x = track.min.x + track_width * self.normalized();
        let fill_rect = Rect::from_min_max(track.min, Vec2::new(fill_max_x, track.max.y));

        let track_rounding = self
            .style
            .track_corner_radii
            .map(|radius| radius.min(self.style.track_height * 0.5));
        let track_stroke = self
            .style
            .track_border_color
            .map(|color| StrokeStyle::new(color, self.style.track_border_width));
        if self.style.track_shadow.is_some() {
            renderer.draw_rounded_rect_with_shadow(
                track,
                track_rounding,
                Some(self.style.track_color),
                track_stroke,
                self.style.track_shadow,
            );
        } else {
            renderer.draw_rounded_rect_aa(
                track,
                track_rounding,
                Some(self.style.track_color),
                track_stroke,
            );
        }

        if fill_rect.max.x > fill_rect.min.x {
            let fill_rounding = self.style.fill_corner_radii.min(track_rounding);
            renderer.draw_rounded_rect_aa(
                fill_rect,
                fill_rounding,
                Some(self.style.fill_color),
                None,
            );
        }

        let handle_rect = self.handle_rect();
        let track_center = self.handle_center(track);
        let handle_color = lerp_color(
            lerp_color(
                self.style.handle_color,
                self.style.handle_hover_color,
                self.motion.hover(),
            ),
            self.style.handle_drag_color,
            self.motion.press(),
        );
        if self.motion.focus() > 0.0 {
            let outset = self.style.focus_ring_gap + self.style.focus_ring_width * 0.5;
            let focus_rect = Rect::from_min_max(
                handle_rect.min - Vec2::splat(outset),
                handle_rect.max + Vec2::splat(outset),
            );
            self.style.handle_shape.draw(
                renderer,
                track_center,
                focus_rect,
                Color32::from_rgba_unmultiplied(0, 0, 0, 0),
                Some(StrokeStyle::new(
                    multiply_alpha(self.style.focus_ring_color, self.motion.focus()),
                    self.style.focus_ring_width,
                )),
                None,
            );
        }
        let handle_border = self
            .style
            .handle_border_color
            .map(|color| StrokeStyle::new(color, self.style.handle_border_width));
        self.style.handle_shape.draw(
            renderer,
            track_center,
            handle_rect,
            handle_color,
            handle_border,
            self.style.handle_shadow,
        );
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn is_dirty(&self) -> bool {
        self.dirty
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.layout_dirty {
            WidgetInvalidation::Layout
        } else if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
    }

    fn needs_frame(&self) -> bool {
        self.motion.is_active()
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.apply_resolved_style(SliderStyle::from_theme(theme));
        }
    }
}

/// 滑杆的外观配置，包括轨道、填充与滑块效果。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SliderStyle {
    pub preferred_size: Vec2,
    pub padding: Vec2,
    pub track_height: f32,
    pub track_color: Color32,
    pub track_corner_radii: CornerRadii,
    pub track_shadow: Option<Shadow>,
    pub track_border_color: Option<Color32>,
    pub track_border_width: f32,
    pub fill_color: Color32,
    pub fill_corner_radii: CornerRadii,
    pub handle_shape: SliderHandleShape,
    pub handle_color: Color32,
    pub handle_hover_color: Color32,
    pub handle_drag_color: Color32,
    pub handle_border_color: Option<Color32>,
    pub handle_border_width: f32,
    pub handle_shadow: Option<Shadow>,
    pub focus_ring_color: Color32,
    pub focus_ring_width: f32,
    pub focus_ring_gap: f32,
}

impl SliderStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;
        let metrics = theme.metrics;
        Self {
            preferred_size: Vec2::new(200.0, metrics.control_height_compact),
            padding: Vec2::new(7.0, 6.0),
            track_height: 4.0,
            track_color: palette.field,
            track_corner_radii: CornerRadii::same(2.0),
            track_shadow: None,
            track_border_color: Some(palette.border),
            track_border_width: 1.0,
            fill_color: palette.accent,
            fill_corner_radii: CornerRadii::same(2.0),
            handle_shape: SliderHandleShape::Circle { radius: 7.0 },
            handle_color: palette.text,
            handle_hover_color: lerp_color(palette.text, palette.accent, 0.25),
            handle_drag_color: palette.accent,
            handle_border_color: Some(palette.border),
            handle_border_width: 1.0,
            handle_shadow: None,
            focus_ring_color: palette.accent,
            focus_ring_width: metrics.focus_ring_width,
            focus_ring_gap: metrics.focus_ring_gap,
        }
    }
}

impl Default for SliderStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

/// 滑杆在一次交互中的反馈信息。
#[derive(Clone, Copy, Debug, Default)]
pub struct SliderResponse {
    pub changed: bool,
    pub value: f32,
    pub drag_started: bool,
    pub drag_ended: bool,
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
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

    fn contains(&self, rect: Rect, point: Vec2) -> bool {
        match *self {
            SliderHandleShape::Rect { .. } => rect_contains(rect, point),
            SliderHandleShape::Circle { radius } => {
                let center = Vec2::new(
                    (rect.min.x + rect.max.x) * 0.5,
                    (rect.min.y + rect.max.y) * 0.5,
                );
                (point - center).length_squared() <= radius * radius
            }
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

impl Slider {
    fn apply_resolved_style(&mut self, style: SliderStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    pub(crate) fn set_declarative_style(&mut self, style: SliderStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl SliderStyle {
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.preferred_size == other.preferred_size
            && self.padding == other.padding
            && self.track_height == other.track_height
            && self.track_corner_radii == other.track_corner_radii
            && self.track_border_width == other.track_border_width
            && self.fill_corner_radii == other.fill_corner_radii
            && self.handle_shape == other.handle_shape
            && self.handle_border_width == other.handle_border_width
            && self.focus_ring_width == other.focus_ring_width
            && self.focus_ring_gap == other.focus_ring_gap
    }
}

impl Slider {
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{font::FontAtlas, widgets::PointerState};

    #[test]
    fn slot_slider_uses_external_track_geometry_and_keeps_legacy_preferred_size() {
        let mut slider = Slider::new(0.0, 100.0);
        let preferred = slider.preferred_size();
        let origin = Vec2::new(20.0, 40.0);
        let size = Vec2::new(400.0, 80.0);
        slider.layout(origin, size);
        assert_eq!(slider.bounds().size(), preferred);

        let slot = Rect::from_min_max(origin, origin + size);
        slider.arrange_in_slot(slot);
        assert_eq!(slider.bounds(), slot);
        assert_eq!(slider.preferred_size(), preferred);
        let track = slider.track_rect();
        assert_eq!(track.min.x, slot.min.x + slider.style.padding.x);
        assert_eq!(track.max.x, slot.max.x - slider.style.padding.x);
        assert_eq!(
            (track.min.y + track.max.y) * 0.5,
            (slot.min.y + slot.max.y) * 0.5
        );
        slider.update_from_pointer(Vec2::new(track.min.x + track.width() * 0.75, track.min.y));
        assert!((slider.value() - 75.0).abs() < 0.01);
        assert_eq!(slider.layout_support(), crate::layout::LayoutSupport::Slot);
    }

    #[test]
    fn slider_uses_design_metrics_motion_and_aa_geometry() {
        let mut slider = Slider::new(0.0, 100.0);
        assert_eq!(slider.style().track_height, 4.0);
        assert!(matches!(
            slider.style().handle_shape,
            SliderHandleShape::Circle { radius } if (radius - 7.0).abs() < f32::EPSILON
        ));
        slider.layout(Vec2::ZERO, slider.preferred_size());
        slider.mark_clean();
        let response = slider.update_interaction(EventState {
            pointer: Some(PointerState {
                position: Vec2::new(100.0, 14.0),
                pressed: true,
                released: false,
            }),
            focus: true,
            focus_visible: true,
            ..EventState::default()
        });
        assert!(response.drag_started);
        assert!((slider.value() - 50.0).abs() < 1.0);
        slider.advance_motion(0.03, MotionTheme::default());
        assert!(slider.motion.hover() > 0.0);
        assert!(slider.motion.press() > 0.0);
        assert!(slider.motion.focus() > 0.0);
        assert_eq!(slider.invalidation(), WidgetInvalidation::Paint);

        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        slider.render(&mut renderer);
        let mesh = renderer.into_mesh();
        assert!(
            mesh.vertices
                .iter()
                .any(|vertex| vertex.color.a() == 0 || vertex.mode < 0.0)
        );
    }

    #[test]
    fn managed_slider_follows_runtime_theme() {
        let mut slider = Slider::new(0.0, 1.0);
        slider.apply_theme(&Theme::light());
        assert_eq!(slider.style().fill_color, Theme::light().palette.accent);
        assert_eq!(slider.style().handle_color, Theme::light().palette.text);
    }

    #[test]
    fn disabled_slider_leaves_focus_and_pointer_interaction() {
        let mut slider = Slider::new(0.0, 100.0);
        slider.layout(Vec2::ZERO, slider.preferred_size());
        slider.set_enabled(false);

        let response = slider.update_interaction(EventState {
            pointer: Some(PointerState {
                position: Vec2::new(100.0, 14.0),
                pressed: true,
                released: false,
            }),
            focus: true,
            focus_visible: true,
            ..EventState::default()
        });

        assert!(!slider.is_focusable());
        assert!(!Widget::is_enabled(&slider));
        assert!(!response.drag_started);
        assert_eq!(slider.value(), 0.0);
    }
}

#[cfg(test)]
mod normalization_tests {
    use super::*;
    #[test]
    fn normalization_matches_setter_without_mutation() {
        let mut slider = Slider::new(-2., 10.);
        slider.set_step(Some(3.));
        for requested in [-10., -1., 0.5, 4.4, 20.] {
            let before = slider.value();
            let normalized = slider.normalize_value(requested);
            assert_eq!(slider.value(), before);
            slider.set_value(requested);
            assert_eq!(slider.value(), normalized);
        }
    }
}
