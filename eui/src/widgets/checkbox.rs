//! 复选框控件，表示可独立切换的布尔值。

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    UiAction, UiActionKind, UiActionValue,
    visual::{lerp_color, multiply_alpha},
    widget::{
        Widget, WidgetId, WidgetInteraction, WidgetInvalidation, WidgetRole, WidgetUpdate,
        estimate_text_size,
    },
};
use crate::{
    frame::Shadow,
    motion::{InteractionMotion, MotionTheme, SelectionMotion},
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// 复选框事件：仅在状态改变时产生
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CheckboxEvent {
    #[default]
    None,
    Changed(bool),
}

/// 简单的复选框控件，带有文本标签
#[derive(Clone, Debug)]
/// 可切换的复选框控件。
pub struct Checkbox {
    id: WidgetId,
    label: String,
    checked: bool,
    enabled: bool,
    hovered: bool,
    focused: bool,
    focus_visible: bool,
    pressed: bool,
    bounds: Rect,
    box_rect: Rect,
    text_origin: Vec2,
    style: CheckboxStyle,
    interaction_motion: InteractionMotion,
    selection_motion: SelectionMotion,
    theme_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Checkbox {
    pub fn new(label: impl Into<String>) -> Self {
        Self::themed(
            label.into(),
            CheckboxStyle::from_theme(&Theme::default()),
            true,
        )
    }

    pub fn with_style(label: impl Into<String>, style: CheckboxStyle) -> Self {
        Self::themed(label.into(), style, false)
    }

    fn themed(label: String, style: CheckboxStyle, theme_managed: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            label,
            checked: false,
            enabled: true,
            hovered: false,
            focused: false,
            focus_visible: false,
            pressed: false,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            box_rect: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            text_origin: Vec2::ZERO,
            style,
            interaction_motion: InteractionMotion::default(),
            selection_motion: SelectionMotion::default(),
            theme_managed,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn set_label(&mut self, label: impl Into<String>) {
        let new_label = label.into();
        if self.label != new_label {
            self.label = new_label;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn is_checked(&self) -> bool {
        self.checked
    }

    pub fn set_checked(&mut self, checked: bool) {
        if self.checked != checked {
            self.checked = checked;
            self.selection_motion.snap_to(checked);
            self.dirty = true;
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            self.dirty = true;
        }
        if !enabled {
            if self.hovered {
                self.hovered = false;
                self.dirty = true;
            }
            if self.focused {
                self.focused = false;
                self.dirty = true;
            }
            if self.focus_visible {
                self.focus_visible = false;
                self.dirty = true;
            }
            if self.pressed {
                self.pressed = false;
                self.dirty = true;
            }
            self.interaction_motion.snap_to(false, false, false);
        }
    }

    pub fn style(&self) -> &CheckboxStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut CheckboxStyle {
        self.theme_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    fn measure_label(&self) -> Vec2 {
        if self.label.is_empty() {
            Vec2::ZERO
        } else {
            estimate_text_size(&self.label, self.style.font_size)
        }
    }

    pub fn update_interaction(&mut self, interaction: WidgetInteraction) -> CheckboxEvent {
        if !self.enabled {
            let mut changed = false;
            if self.hovered {
                self.hovered = false;
                changed = true;
            }
            if self.focused {
                self.focused = false;
                changed = true;
            }
            if self.focus_visible {
                self.focus_visible = false;
                changed = true;
            }
            if self.pressed {
                self.pressed = false;
                changed = true;
            }
            if changed {
                self.dirty = true;
            }
            return CheckboxEvent::None;
        }

        let mut event = CheckboxEvent::None;
        if self.focused != interaction.focus {
            self.focused = interaction.focus;
            self.dirty = true;
        }
        if self.focus_visible != interaction.focus_visible {
            self.focus_visible = interaction.focus_visible;
            self.dirty = true;
        }

        if let Some(pointer) = interaction.pointer {
            let inside = rect_contains(self.bounds, pointer.position);
            if self.hovered != inside {
                self.hovered = inside;
                self.dirty = true;
            }

            if pointer.pressed && inside && !self.pressed {
                self.pressed = true;
                self.dirty = true;
            }

            if pointer.released && self.pressed {
                self.pressed = false;
                self.dirty = true;
                if inside {
                    self.checked = !self.checked;
                    self.dirty = true;
                    event = CheckboxEvent::Changed(self.checked);
                }
            }
        } else {
            if self.hovered {
                self.hovered = false;
                self.dirty = true;
            }
            if self.pressed {
                self.pressed = false;
                self.dirty = true;
            }
        }

        if interaction.activate && self.focused {
            self.checked = !self.checked;
            self.dirty = true;
            event = CheckboxEvent::Changed(self.checked);
        }

        event
    }

    pub(crate) fn advance_motion(&mut self, delta_seconds: f32, theme: MotionTheme) {
        let interaction_changed = self.interaction_motion.update(
            self.enabled && self.hovered,
            self.enabled && self.pressed,
            self.enabled && self.focus_visible,
            delta_seconds,
            theme,
        );
        let selection_changed = self
            .selection_motion
            .update(self.checked, delta_seconds, theme);
        if interaction_changed || selection_changed {
            self.dirty = true;
        }
    }
}

impl Widget for Checkbox {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn is_focusable(&self) -> bool {
        self.enabled
    }

    fn role(&self) -> WidgetRole {
        WidgetRole::Checkbox
    }

    fn update_runtime(
        &mut self,
        interaction: WidgetInteraction,
        delta_seconds: f32,
        motion_theme: MotionTheme,
    ) -> WidgetUpdate {
        let event = Checkbox::update_interaction(self, interaction);
        self.advance_motion(delta_seconds, motion_theme);
        match event {
            CheckboxEvent::None => WidgetUpdate::default(),
            CheckboxEvent::Changed(value) => WidgetUpdate::default().with_action(
                UiAction::new(self.id, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Bool(value)),
            ),
        }
    }

    fn preferred_size(&self) -> Vec2 {
        let label_size = self.measure_label();
        let mut width = self.style.padding.x * 2.0 + self.style.box_size.x;
        if label_size.x > 0.0 {
            width += self.style.spacing + label_size.x;
        }
        width = width.max(self.style.min_size.x);

        let content_height = self.style.box_size.y.max(label_size.y);
        let height = (content_height + self.style.padding.y * 2.0).max(self.style.min_size.y);
        Vec2::new(width, height)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let preferred = self.preferred_size();
        let width = preferred.x.min(max_size.x.max(preferred.x));
        let height = preferred.y.min(max_size.y.max(preferred.y));
        let min = origin;
        let max = Vec2::new(origin.x + width, origin.y + height);
        let new_bounds = Rect::from_min_max(min, max);
        if self.bounds.min != new_bounds.min || self.bounds.max != new_bounds.max {
            self.bounds = new_bounds;
            self.dirty = true;
        }

        let box_min = Vec2::new(
            self.bounds.min.x + self.style.padding.x,
            self.bounds.min.y + (self.bounds.height() - self.style.box_size.y).max(0.0) * 0.5,
        );
        let new_box = Rect::from_min_max(
            box_min,
            Vec2::new(
                box_min.x + self.style.box_size.x,
                box_min.y + self.style.box_size.y,
            ),
        );
        if self.box_rect.min != new_box.min || self.box_rect.max != new_box.max {
            self.box_rect = new_box;
            self.dirty = true;
        }

        let label_size = self.measure_label();
        let text_x = self.box_rect.max.x
            + if label_size.x > 0.0 {
                self.style.spacing
            } else {
                0.0
            };
        let text_y = self.bounds.min.y + (self.bounds.height() - label_size.y) * 0.5;
        let new_origin = Vec2::new(text_x, text_y);
        if self.text_origin != new_origin {
            self.text_origin = new_origin;
            self.dirty = true;
        }
        self.layout_dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let visual = if !self.enabled {
            self.style.disabled
        } else {
            let pointer = CheckboxVisual::lerp(
                CheckboxVisual::lerp(
                    self.style.normal,
                    self.style.hover,
                    self.interaction_motion.hover(),
                ),
                self.style.pressed,
                self.interaction_motion.press(),
            );
            CheckboxVisual::lerp(pointer, self.style.focus, self.interaction_motion.focus())
        };

        let stroke = StrokeStyle::new(visual.border_color, self.style.border_width);
        if self.style.shadow.is_some() {
            renderer.draw_rounded_rect_with_shadow(
                self.box_rect,
                self.style.corner_radii,
                Some(visual.background),
                Some(stroke),
                self.style.shadow,
            );
        } else {
            renderer.draw_rounded_rect_aa(
                self.box_rect,
                self.style.corner_radii,
                Some(visual.background),
                Some(stroke),
            );
        }

        let selection = self.selection_motion.value();
        if selection > 0.0 {
            let check_color = multiply_alpha(visual.check_color, selection);
            let inset = self
                .style
                .check_inset
                .min(self.style.box_size.x * 0.5)
                .min(self.style.box_size.y * 0.5);
            if self.style.draw_check_fill {
                let inner = Rect::from_min_max(
                    Vec2::new(self.box_rect.min.x + inset, self.box_rect.min.y + inset),
                    Vec2::new(self.box_rect.max.x - inset, self.box_rect.max.y - inset),
                );
                let inner_rounding = self.style.corner_radii.shrink(inset);
                renderer.draw_rounded_rect_aa(inner, inner_rounding, Some(check_color), None);
            }

            if self.style.draw_checkmark {
                let width = self.box_rect.width();
                let height = self.box_rect.height();
                let start = Vec2::new(
                    self.box_rect.min.x + width * 0.22,
                    self.box_rect.min.y + height * 0.55,
                );
                let mid = Vec2::new(
                    self.box_rect.min.x + width * 0.43,
                    self.box_rect.max.y - height * 0.24,
                );
                let end = Vec2::new(
                    self.box_rect.max.x - width * 0.18,
                    self.box_rect.min.y + height * 0.28,
                );
                renderer.draw_polyline(
                    &[start, mid, end],
                    StrokeStyle::new(check_color, self.style.check_stroke_width),
                    false,
                );
            }
        }

        if !self.label.is_empty() {
            renderer.draw_text(
                self.text_origin,
                &self.label,
                visual.label_color,
                self.style.font_size,
                None,
            );
        }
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
        self.interaction_motion.is_active() || self.selection_motion.is_active()
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.style = CheckboxStyle::from_theme(theme);
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

/// 不同状态下的复选框视觉样式
#[derive(Clone, Copy, Debug)]
pub struct CheckboxVisual {
    pub background: Color32,
    pub border_color: Color32,
    pub check_color: Color32,
    pub label_color: Color32,
}

impl CheckboxVisual {
    pub fn new(
        background: Color32,
        border_color: Color32,
        check_color: Color32,
        label_color: Color32,
    ) -> Self {
        Self {
            background,
            border_color,
            check_color,
            label_color,
        }
    }

    fn lerp(from: Self, to: Self, amount: f32) -> Self {
        Self {
            background: lerp_color(from.background, to.background, amount),
            border_color: lerp_color(from.border_color, to.border_color, amount),
            check_color: lerp_color(from.check_color, to.check_color, amount),
            label_color: lerp_color(from.label_color, to.label_color, amount),
        }
    }
}

/// 复选框样式配置
#[derive(Clone, Copy, Debug)]
pub struct CheckboxStyle {
    pub normal: CheckboxVisual,
    pub hover: CheckboxVisual,
    pub focus: CheckboxVisual,
    pub pressed: CheckboxVisual,
    pub disabled: CheckboxVisual,
    pub border_width: f32,
    pub padding: Vec2,
    pub spacing: f32,
    pub font_size: f32,
    pub box_size: Vec2,
    pub check_inset: f32,
    pub min_size: Vec2,
    pub corner_radii: CornerRadii,
    pub shadow: Option<Shadow>,
    pub draw_check_fill: bool,
    pub draw_checkmark: bool,
    pub check_stroke_width: f32,
}

impl CheckboxStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;
        let metrics = theme.metrics;
        Self {
            normal: CheckboxVisual::new(
                palette.field,
                palette.border,
                palette.accent,
                palette.text,
            ),
            hover: CheckboxVisual::new(
                palette.elevated,
                palette.accent,
                palette.accent,
                palette.text,
            ),
            focus: CheckboxVisual::new(palette.field, palette.accent, palette.accent, palette.text),
            pressed: CheckboxVisual::new(
                palette.surface,
                palette.accent,
                palette.accent,
                palette.text,
            ),
            disabled: CheckboxVisual::new(
                palette.surface,
                palette.border,
                palette.muted,
                palette.muted,
            ),
            border_width: 1.0,
            padding: Vec2::new(4.0, 4.0),
            spacing: metrics.spacing,
            font_size: 15.0,
            box_size: Vec2::splat(16.0),
            check_inset: 3.0,
            min_size: Vec2::new(72.0, metrics.control_height_compact),
            corner_radii: CornerRadii::same(4.0),
            shadow: None,
            draw_check_fill: true,
            draw_checkmark: true,
            check_stroke_width: 2.0,
        }
    }
}

impl Default for CheckboxStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::widget::PointerState;

    #[test]
    fn checkbox_toggle_with_pointer() {
        let mut checkbox = Checkbox::new("Agree");
        checkbox.layout(Vec2::ZERO, Vec2::new(200.0, 40.0));
        let bounds = checkbox.bounds();
        let pointer_pos = Vec2::new(bounds.min.x + 5.0, bounds.min.y + 5.0);

        let press = WidgetInteraction {
            pointer: Some(PointerState {
                position: pointer_pos,
                pressed: true,
                released: false,
            }),
            focus: true,
            focus_visible: true,
            activate: false,
            text_edit: None,
        };
        assert_eq!(checkbox.update_interaction(press), CheckboxEvent::None);
        assert!(checkbox.is_dirty());

        let release = WidgetInteraction {
            pointer: Some(PointerState {
                position: pointer_pos,
                pressed: false,
                released: true,
            }),
            focus: true,
            focus_visible: true,
            activate: false,
            text_edit: None,
        };
        let event = checkbox.update_interaction(release);
        assert_eq!(event, CheckboxEvent::Changed(true));
        assert!(checkbox.is_checked());
    }

    #[test]
    fn checkbox_theme_and_selection_motion_are_paint_only() {
        let mut checkbox = Checkbox::new("Animated");
        assert_eq!(checkbox.style().box_size, Vec2::splat(16.0));
        checkbox.layout(Vec2::ZERO, Vec2::new(200.0, 40.0));
        checkbox.mark_clean();
        checkbox.checked = true;
        checkbox.advance_motion(0.08, MotionTheme::default());
        assert!(checkbox.selection_motion.value() > 0.0);
        assert!(checkbox.needs_frame());
        assert_eq!(checkbox.invalidation(), WidgetInvalidation::Paint);

        checkbox.apply_theme(&Theme::light());
        assert_eq!(
            checkbox.style().normal.background,
            Theme::light().palette.field
        );
    }
}
