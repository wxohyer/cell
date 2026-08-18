//! 按钮控件：维护 hover、focus、pressed 状态并产生点击事件。

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    UiAction, UiActionKind,
    visual::lerp_color,
    widget::{
        Widget, WidgetId, WidgetInteraction, WidgetInvalidation, WidgetRole, WidgetUpdate,
        estimate_text_size,
    },
};
use crate::{
    frame::Shadow,
    motion::{InteractionMotion, MotionTheme},
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// 按钮事件，用于反馈不同的交互阶段
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ButtonEvent {
    #[default]
    None,
    Pressed,
    Released,
    Clicked,
}

/// 保留式的按钮控件，会累计 hover / focus / press 状态
#[derive(Clone, Debug)]
/// 可点击按钮，内部保留交互状态并通过 `ButtonEvent` 输出结果。
pub struct Button {
    id: WidgetId,
    label: String,
    style: ButtonStyle,
    bounds: Rect,
    text_origin: Vec2,
    hovered: bool,
    focused: bool,
    focus_visible: bool,
    pressed: bool,
    enabled: bool,
    motion: InteractionMotion,
    theme_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Button {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            label: label.into(),
            style: ButtonStyle::from_theme(&Theme::default()),
            bounds: Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(0.0, 0.0)),
            text_origin: Vec2::new(0.0, 0.0),
            hovered: false,
            focused: false,
            focus_visible: false,
            pressed: false,
            enabled: true,
            motion: InteractionMotion::default(),
            theme_managed: true,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn with_style(mut self, style: ButtonStyle) -> Self {
        self.style = style;
        self.theme_managed = false;
        self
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

    pub fn style(&self) -> &ButtonStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut ButtonStyle {
        self.theme_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    pub fn is_hovered(&self) -> bool {
        self.hovered
    }

    pub fn set_hovered(&mut self, hovered: bool) {
        if !self.enabled {
            self.hovered = false;
        } else if self.hovered != hovered {
            self.hovered = hovered;
            self.dirty = true;
        }
    }

    pub fn is_focused(&self) -> bool {
        self.focused
    }

    pub fn set_focused(&mut self, focused: bool) {
        let focused = self.enabled && focused;
        if self.focused != focused || self.focus_visible != focused {
            self.focused = focused;
            self.focus_visible = focused;
            self.dirty = true;
        }
    }

    pub fn is_focus_visible(&self) -> bool {
        self.focus_visible
    }

    pub fn is_pressed(&self) -> bool {
        self.pressed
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
            self.motion.snap_to(false, false, false);
        }
    }

    /// 根据输入状态更新按钮，并返回一次性事件
    pub fn update_interaction(&mut self, interaction: WidgetInteraction) -> ButtonEvent {
        if !self.enabled {
            if self.hovered || self.focused || self.focus_visible || self.pressed {
                self.hovered = false;
                self.focused = false;
                self.focus_visible = false;
                self.pressed = false;
                self.dirty = true;
            }
            return ButtonEvent::None;
        }

        if self.focused != interaction.focus {
            self.focused = interaction.focus;
            self.dirty = true;
        }
        if self.focus_visible != interaction.focus_visible {
            self.focus_visible = interaction.focus_visible;
            self.dirty = true;
        }
        let mut event = ButtonEvent::None;

        if let Some(pointer) = interaction.pointer {
            let inside = rect_contains(self.bounds, pointer.position);
            if self.hovered != inside {
                self.hovered = inside;
                self.dirty = true;
            }

            if inside && pointer.pressed && !self.pressed {
                self.pressed = true;
                self.dirty = true;
                event = ButtonEvent::Pressed;
            }

            if pointer.released && self.pressed {
                self.pressed = false;
                self.dirty = true;
                if inside {
                    event = ButtonEvent::Clicked;
                } else {
                    event = ButtonEvent::Released;
                }
            }

            if !inside && !pointer.pressed && self.hovered {
                self.hovered = false;
                self.dirty = true;
            }
        } else if self.hovered {
            self.hovered = false;
            self.dirty = true;
        }

        if interaction.activate && self.focused {
            event = ButtonEvent::Clicked;
        }

        event
    }

    pub(crate) fn advance_motion(&mut self, delta_seconds: f32, theme: MotionTheme) {
        if self.motion.update(
            self.enabled && self.hovered,
            self.enabled && self.pressed,
            self.enabled && self.focus_visible,
            delta_seconds,
            theme,
        ) {
            self.dirty = true;
        }
    }

    fn measure_label(&self) -> Vec2 {
        estimate_text_size(&self.label, self.style.font_size)
    }
}

impl Widget for Button {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn is_focusable(&self) -> bool {
        self.enabled
    }

    fn role(&self) -> WidgetRole {
        WidgetRole::Button
    }

    fn update_runtime(
        &mut self,
        interaction: WidgetInteraction,
        delta_seconds: f32,
        motion_theme: MotionTheme,
    ) -> WidgetUpdate {
        let event = Button::update_interaction(self, interaction);
        self.advance_motion(delta_seconds, motion_theme);
        let kind = match event {
            ButtonEvent::None => return WidgetUpdate::default(),
            ButtonEvent::Pressed => UiActionKind::Pressed,
            ButtonEvent::Released => UiActionKind::Released,
            ButtonEvent::Clicked => UiActionKind::Activated,
        };
        WidgetUpdate::default().with_action(UiAction::new(self.id, kind))
    }

    fn preferred_size(&self) -> Vec2 {
        let text_size = self.measure_label();
        Vec2::new(
            (text_size.x + self.style.padding.x * 2.0).max(self.style.min_size.x),
            (text_size.y + self.style.padding.y * 2.0).max(self.style.min_size.y),
        )
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let preferred = self.preferred_size();
        let width = preferred.x.min(max_size.x.max(preferred.x));
        let height = preferred.y;
        let min = origin;
        let max = Vec2::new(origin.x + width, origin.y + height);
        let new_bounds = Rect::from_min_max(min, max);
        if self.bounds.min != new_bounds.min || self.bounds.max != new_bounds.max {
            self.bounds = new_bounds;
            self.dirty = true;
        }

        let text_size = self.measure_label();
        let text_x = self.bounds.min.x + (width - text_size.x) * 0.5;
        let text_y = self.bounds.min.y + (height - text_size.y) * 0.5;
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
            let pointer_visual = ButtonVisual::lerp(
                ButtonVisual::lerp(self.style.normal, self.style.hover, self.motion.hover()),
                self.style.pressed,
                self.motion.press(),
            );
            ButtonVisual::lerp(pointer_visual, self.style.focus, self.motion.focus())
        };

        renderer.draw_rounded_rect_with_shadow(
            self.bounds,
            self.style.corner_radii,
            Some(visual.background),
            visual
                .border_color
                .map(|color| StrokeStyle::new(color, self.style.border_width)),
            self.style.shadow,
        );
        renderer.draw_text(
            self.text_origin,
            &self.label,
            visual.text_color,
            self.style.font_size,
            None,
        );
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
            self.style = ButtonStyle::from_theme(theme);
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

/// 按钮在不同状态下的视觉配置
#[derive(Clone, Copy, Debug)]
pub struct ButtonVisual {
    pub background: Color32,
    pub text_color: Color32,
    pub border_color: Option<Color32>,
}

impl ButtonVisual {
    pub fn new(background: Color32, text_color: Color32, border_color: Option<Color32>) -> Self {
        Self {
            background,
            text_color,
            border_color,
        }
    }

    fn lerp(from: Self, to: Self, amount: f32) -> Self {
        Self {
            background: lerp_color(from.background, to.background, amount),
            text_color: lerp_color(from.text_color, to.text_color, amount),
            border_color: match (from.border_color, to.border_color) {
                (Some(from), Some(to)) => Some(lerp_color(from, to, amount)),
                (from, to) => {
                    if amount < 0.5 {
                        from
                    } else {
                        to
                    }
                }
            },
        }
    }
}

/// 按钮整体样式，包括不同状态的视觉参数
#[derive(Clone, Copy, Debug)]
pub struct ButtonStyle {
    pub normal: ButtonVisual,
    pub hover: ButtonVisual,
    pub focus: ButtonVisual,
    pub pressed: ButtonVisual,
    pub disabled: ButtonVisual,
    pub border_width: f32,
    pub padding: Vec2,
    pub font_size: f32,
    pub min_size: Vec2,
    pub corner_radii: CornerRadii,
    pub shadow: Option<Shadow>,
}

impl ButtonStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;
        let metrics = theme.metrics;
        Self {
            normal: ButtonVisual::new(palette.surface, palette.text, Some(palette.border)),
            hover: ButtonVisual::new(palette.elevated, palette.text, Some(palette.accent)),
            focus: ButtonVisual::new(palette.elevated, palette.text, Some(palette.accent)),
            pressed: ButtonVisual::new(palette.field, palette.text, Some(palette.accent)),
            disabled: ButtonVisual::new(palette.surface, palette.muted, Some(palette.border)),
            border_width: 1.0,
            padding: Vec2::new(12.0, 6.0),
            font_size: 15.0,
            min_size: Vec2::new(72.0, metrics.control_height),
            corner_radii: CornerRadii::same(metrics.corner_radius),
            shadow: None,
        }
    }

    pub fn with_padding(mut self, padding: Vec2) -> Self {
        self.padding = padding;
        self
    }

    pub fn with_font_size(mut self, size: f32) -> Self {
        self.font_size = size;
        self
    }

    pub fn with_min_size(mut self, min_size: Vec2) -> Self {
        self.min_size = min_size;
        self
    }

    pub fn with_corner_radius(mut self, radius: f32) -> Self {
        self.corner_radii = CornerRadii::same(radius.max(0.0));
        self
    }

    pub fn with_corner_radii(mut self, radii: impl Into<CornerRadii>) -> Self {
        self.corner_radii = radii.into();
        self
    }

    pub fn with_shadow(mut self, shadow: Option<Shadow>) -> Self {
        self.shadow = shadow;
        self
    }

    pub fn with_border_width(mut self, width: f32) -> Self {
        self.border_width = width.max(0.0);
        self
    }
}

impl Default for ButtonStyle {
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
    use math::Vec2;

    #[test]
    fn button_preferred_and_layout_and_interaction() {
        let mut btn = Button::new("OK");
        // preferred size must be at least the min_size
        let pref = btn.preferred_size();
        assert!(pref.x >= btn.style.min_size.x && pref.y >= btn.style.min_size.y);

        // layout should set bounds and text_origin inside bounds
        btn.layout(Vec2::new(10.0, 20.0), Vec2::new(200.0, 40.0));
        let b = btn.bounds();
        assert!(b.min.x >= 10.0 && b.min.y >= 20.0);

        // simulate pointer press inside -> Pressed then Clicked on release
        let inside_pos = Vec2::new(b.min.x + 1.0, b.min.y + 1.0);
        let interact_press = WidgetInteraction {
            focus: true,
            focus_visible: true,
            pointer: Some(crate::widgets::widget::PointerState {
                position: inside_pos,
                pressed: true,
                released: false,
            }),
            activate: false,
            text_edit: None,
        };
        let ev = btn.update_interaction(interact_press);
        assert_eq!(ev, ButtonEvent::Pressed);

        let interact_release = WidgetInteraction {
            focus: true,
            focus_visible: true,
            pointer: Some(crate::widgets::widget::PointerState {
                position: inside_pos,
                pressed: false,
                released: true,
            }),
            activate: false,
            text_edit: None,
        };
        let ev2 = btn.update_interaction(interact_release);
        assert_eq!(ev2, ButtonEvent::Clicked);

        // when disabled no events should be produced
        btn.set_enabled(false);
        let interact = WidgetInteraction {
            focus: false,
            focus_visible: false,
            pointer: None,
            activate: false,
            text_edit: None,
        };
        assert_eq!(btn.update_interaction(interact), ButtonEvent::None);
    }
}
