//! 单选按钮控件，通常与同组按钮共享一个选中值。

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
    motion::{InteractionMotion, MotionTheme, SelectionMotion},
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// 单选按钮事件：仅当进入选中状态时触发
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RadioButtonEvent {
    #[default]
    None,
    Selected,
}

/// 单选按钮控件，通常需要结合外部逻辑互斥使用
#[derive(Clone, Debug)]
pub struct RadioButton {
    id: WidgetId,
    label: String,
    selected: bool,
    enabled: bool,
    hovered: bool,
    focused: bool,
    focus_visible: bool,
    pressed: bool,
    bounds: Rect,
    circle_center: Vec2,
    text_origin: Vec2,
    style: RadioButtonStyle,
    interaction_motion: InteractionMotion,
    selection_motion: SelectionMotion,
    theme_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl RadioButton {
    pub fn new(label: impl Into<String>) -> Self {
        Self::themed(
            label.into(),
            RadioButtonStyle::from_theme(&Theme::default()),
            true,
        )
    }

    pub fn with_style(label: impl Into<String>, style: RadioButtonStyle) -> Self {
        Self::themed(label.into(), style, false)
    }

    fn themed(label: String, style: RadioButtonStyle, theme_managed: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            label,
            selected: false,
            enabled: true,
            hovered: false,
            focused: false,
            focus_visible: false,
            pressed: false,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            circle_center: Vec2::ZERO,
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

    pub fn is_selected(&self) -> bool {
        self.selected
    }

    pub fn set_selected(&mut self, selected: bool) {
        if self.selected != selected {
            self.selected = selected;
            self.selection_motion.snap_to(selected);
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
            self.interaction_motion.snap_to(false, false, false);
        }
    }

    pub fn style(&self) -> &RadioButtonStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut RadioButtonStyle {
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

    pub fn update_interaction(&mut self, interaction: WidgetInteraction) -> RadioButtonEvent {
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
            return RadioButtonEvent::None;
        }

        let mut event = RadioButtonEvent::None;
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
                if inside && !self.selected {
                    self.selected = true;
                    self.dirty = true;
                    event = RadioButtonEvent::Selected;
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

        if interaction.activate && self.focused && !self.selected {
            self.selected = true;
            self.dirty = true;
            event = RadioButtonEvent::Selected;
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
            .update(self.selected, delta_seconds, theme);
        if interaction_changed || selection_changed {
            self.dirty = true;
        }
    }
}

impl Widget for RadioButton {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn is_focusable(&self) -> bool {
        self.enabled
    }

    fn role(&self) -> WidgetRole {
        WidgetRole::RadioButton
    }

    fn update_runtime(
        &mut self,
        interaction: WidgetInteraction,
        delta_seconds: f32,
        motion_theme: MotionTheme,
    ) -> WidgetUpdate {
        let event = RadioButton::update_interaction(self, interaction);
        self.advance_motion(delta_seconds, motion_theme);
        match event {
            RadioButtonEvent::None => WidgetUpdate::default(),
            RadioButtonEvent::Selected => WidgetUpdate::default().with_action(
                UiAction::new(self.id, UiActionKind::SelectionChanged)
                    .with_value(UiActionValue::Bool(true)),
            ),
        }
    }

    fn preferred_size(&self) -> Vec2 {
        let label_size = self.measure_label();
        let diameter = self.style.circle_radius * 2.0;
        let mut width = self.style.padding.x * 2.0 + diameter;
        if label_size.x > 0.0 {
            width += self.style.spacing + label_size.x;
        }
        width = width.max(self.style.min_size.x);

        let content_height = diameter.max(label_size.y);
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

        let center = Vec2::new(
            self.bounds.min.x + self.style.padding.x + self.style.circle_radius,
            self.bounds.min.y + self.bounds.height() * 0.5,
        );
        if self.circle_center != center {
            self.circle_center = center;
            self.dirty = true;
        }

        let label_size = self.measure_label();
        let text_x = center.x
            + self.style.circle_radius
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
            let pointer = RadioVisual::lerp(
                RadioVisual::lerp(
                    self.style.normal,
                    self.style.hover,
                    self.interaction_motion.hover(),
                ),
                self.style.pressed,
                self.interaction_motion.press(),
            );
            RadioVisual::lerp(pointer, self.style.focus, self.interaction_motion.focus())
        };

        let circle_bounds = Rect::from_center_size(
            self.circle_center,
            Vec2::splat(self.style.circle_radius * 2.0),
        );
        renderer.draw_rounded_rect_aa(
            circle_bounds,
            CornerRadii::same(self.style.circle_radius),
            Some(visual.background),
            Some(StrokeStyle::new(
                visual.border_color,
                self.style.border_width,
            )),
        );

        let selection = self.selection_motion.value();
        if selection > 0.0 {
            let inner_radius = (self.style.circle_radius - self.style.dot_inset)
                .clamp(0.0, self.style.circle_radius);
            if inner_radius > 0.0 {
                let dot_bounds = Rect::from_center_size(
                    self.circle_center,
                    Vec2::splat(inner_radius * 2.0 * selection),
                );
                renderer.draw_rounded_rect_aa(
                    dot_bounds,
                    CornerRadii::same(inner_radius * selection),
                    Some(multiply_alpha(visual.dot_color, selection)),
                    None,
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
            self.style = RadioButtonStyle::from_theme(theme);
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

/// 单选按钮不同状态下的视觉风格
#[derive(Clone, Copy, Debug)]
/// 单选按钮在不同状态下的视觉参数集合。
pub struct RadioVisual {
    pub background: Color32,
    pub border_color: Color32,
    pub dot_color: Color32,
    pub label_color: Color32,
}

impl RadioVisual {
    pub fn new(
        background: Color32,
        border_color: Color32,
        dot_color: Color32,
        label_color: Color32,
    ) -> Self {
        Self {
            background,
            border_color,
            dot_color,
            label_color,
        }
    }

    fn lerp(from: Self, to: Self, amount: f32) -> Self {
        Self {
            background: lerp_color(from.background, to.background, amount),
            border_color: lerp_color(from.border_color, to.border_color, amount),
            dot_color: lerp_color(from.dot_color, to.dot_color, amount),
            label_color: lerp_color(from.label_color, to.label_color, amount),
        }
    }
}

/// 单选按钮样式配置
/// 单选按钮的外观配置，包括不同状态的颜色与尺寸。
#[derive(Clone, Copy, Debug)]
pub struct RadioButtonStyle {
    pub normal: RadioVisual,
    pub hover: RadioVisual,
    pub focus: RadioVisual,
    pub pressed: RadioVisual,
    pub disabled: RadioVisual,
    pub border_width: f32,
    pub padding: Vec2,
    pub spacing: f32,
    pub font_size: f32,
    pub circle_radius: f32,
    pub dot_inset: f32,
    pub min_size: Vec2,
}

impl RadioButtonStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;
        let metrics = theme.metrics;
        Self {
            normal: RadioVisual::new(palette.field, palette.border, palette.accent, palette.text),
            hover: RadioVisual::new(
                palette.elevated,
                palette.accent,
                palette.accent,
                palette.text,
            ),
            focus: RadioVisual::new(palette.field, palette.accent, palette.accent, palette.text),
            pressed: RadioVisual::new(
                palette.surface,
                palette.accent,
                palette.accent,
                palette.text,
            ),
            disabled: RadioVisual::new(
                palette.surface,
                palette.border,
                palette.muted,
                palette.muted,
            ),
            border_width: 1.0,
            padding: Vec2::new(4.0, 4.0),
            spacing: metrics.spacing,
            font_size: 15.0,
            circle_radius: 8.0,
            dot_inset: 5.0,
            min_size: Vec2::new(72.0, metrics.control_height_compact),
        }
    }
}

impl Default for RadioButtonStyle {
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
    fn radio_button_selects_once() {
        let mut radio = RadioButton::new("Option");
        radio.layout(Vec2::ZERO, Vec2::new(200.0, 40.0));
        let bounds = radio.bounds();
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
        assert_eq!(radio.update_interaction(press), RadioButtonEvent::None);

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
        let event = radio.update_interaction(release);
        assert_eq!(event, RadioButtonEvent::Selected);
        assert!(radio.is_selected());

        // 再次点击不会取消选择
        let press_again = WidgetInteraction {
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
        assert_eq!(
            radio.update_interaction(press_again),
            RadioButtonEvent::None
        );

        let release_again = WidgetInteraction {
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
        assert_eq!(
            radio.update_interaction(release_again),
            RadioButtonEvent::None
        );
        assert!(radio.is_selected());
    }

    #[test]
    fn radio_theme_and_selection_motion_are_paint_only() {
        let mut radio = RadioButton::new("Animated");
        assert_eq!(radio.style().circle_radius, 8.0);
        assert_eq!(radio.style().circle_radius - radio.style().dot_inset, 3.0);
        radio.layout(Vec2::ZERO, Vec2::new(200.0, 40.0));
        radio.mark_clean();
        radio.selected = true;
        radio.advance_motion(0.08, MotionTheme::default());
        assert!(radio.selection_motion.value() > 0.0);
        assert!(radio.needs_frame());
        assert_eq!(radio.invalidation(), WidgetInvalidation::Paint);

        radio.apply_theme(&Theme::light());
        assert_eq!(
            radio.style().normal.background,
            Theme::light().palette.field
        );
    }
}
