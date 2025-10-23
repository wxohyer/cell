use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use super::widget::{Widget, WidgetId, WidgetInteraction};
use crate::{
    frame::Shadow,
    renderer::{Renderer, StrokeStyle},
};

/// 开关控件的事件反馈。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitchEvent {
    None,
    Changed(bool),
}

impl Default for SwitchEvent {
    fn default() -> Self {
        SwitchEvent::None
    }
}

/// 开关控件的整体外观配置。
#[derive(Clone, Copy, Debug)]
pub struct SwitchStyle {
    pub size: Vec2,
    pub track_corner_radius: f32,
    pub track_padding: f32,
    pub track_color_off: Color32,
    pub track_color_on: Color32,
    pub track_color_disabled: Color32,
    pub track_color_hover: Color32,
    pub track_border_color: Option<Color32>,
    pub track_border_width: f32,
    pub handle_radius: f32,
    pub handle_color_off: Color32,
    pub handle_color_on: Color32,
    pub handle_color_disabled: Color32,
    pub handle_shadow: Option<Shadow>,
    pub focus_border_color: Option<Color32>,
}

impl Default for SwitchStyle {
    fn default() -> Self {
        Self {
            size: Vec2::new(52.0, 28.0),
            track_corner_radius: 14.0,
            track_padding: 3.0,
            track_color_off: Color32::from_rgb(80, 82, 92),
            track_color_on: Color32::from_rgb(90, 160, 255),
            track_color_disabled: Color32::from_rgb(58, 58, 64),
            track_color_hover: Color32::from_rgb(110, 178, 255),
            track_border_color: Some(Color32::from_rgb(36, 36, 42)),
            track_border_width: 1.0,
            handle_radius: 11.0,
            handle_color_off: Color32::from_rgb(230, 232, 240),
            handle_color_on: Color32::from_rgb(255, 255, 255),
            handle_color_disabled: Color32::from_rgb(110, 110, 120),
            handle_shadow: Some(Shadow {
                offset: Vec2::new(0.0, 1.5),
                spread: 0.0,
                blur: 4.0,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 100),
            }),
            focus_border_color: Some(Color32::from_rgb(160, 205, 255)),
        }
    }
}

/// Ant Design 风格的轻量级开关控件。
#[derive(Clone, Debug)]
pub struct Switch {
    id: WidgetId,
    checked: bool,
    enabled: bool,
    hovered: bool,
    focused: bool,
    pressed: bool,
    bounds: Rect,
    style: SwitchStyle,
    dirty: bool,
}

impl Switch {
    pub fn new() -> Self {
        Self::with_style(SwitchStyle::default())
    }

    pub fn with_style(style: SwitchStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            checked: false,
            enabled: true,
            hovered: false,
            focused: false,
            pressed: false,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            style,
            dirty: true,
        }
    }

    pub fn id(&self) -> WidgetId {
        self.id
    }

    pub fn is_checked(&self) -> bool {
        self.checked
    }

    pub fn set_checked(&mut self, checked: bool) {
        if self.checked != checked {
            self.checked = checked;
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
            if self.pressed {
                self.pressed = false;
                changed = true;
            }
            if changed {
                self.dirty = true;
            }
        }
    }

    pub fn style(&self) -> &SwitchStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut SwitchStyle {
        self.dirty = true;
        &mut self.style
    }

    fn track_rect(&self) -> Rect {
        self.bounds
    }

    fn handle_center(&self) -> Vec2 {
        let padding = self.style.track_padding + self.style.handle_radius;
        let min_x = self.bounds.min.x + padding;
        let max_x = self.bounds.max.x - padding;
        let y = (self.bounds.min.y + self.bounds.max.y) * 0.5;
        let t = if self.checked { 1.0 } else { 0.0 };
        Vec2::new(min_x + (max_x - min_x) * t, y)
    }

    fn update_state(&mut self, new_state: bool) -> SwitchEvent {
        if self.checked != new_state {
            self.checked = new_state;
            self.dirty = true;
            SwitchEvent::Changed(self.checked)
        } else {
            SwitchEvent::None
        }
    }

    pub fn update_interaction(&mut self, interaction: WidgetInteraction) -> SwitchEvent {
        if !self.enabled {
            if self.hovered || self.focused || self.pressed {
                self.hovered = false;
                self.focused = false;
                self.pressed = false;
                self.dirty = true;
            }
            return SwitchEvent::None;
        }

        if self.focused != interaction.focus {
            self.focused = interaction.focus;
            self.dirty = true;
        }

        let mut event = SwitchEvent::None;

        if let Some(pointer) = interaction.pointer {
            let inside = rect_contains(self.bounds, pointer.position);
            if self.hovered != inside {
                self.hovered = inside;
                self.dirty = true;
            }

            if pointer.pressed && inside {
                if !self.pressed {
                    self.pressed = true;
                    self.dirty = true;
                }
            }

            if pointer.released {
                if self.pressed {
                    self.pressed = false;
                    self.dirty = true;
                    if inside {
                        event = self.update_state(!self.checked);
                    }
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
            event = self.update_state(!self.checked);
        }

        event
    }
}

impl Widget for Switch {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.style.size
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = Vec2::new(
            self.style.size.x.min(max_size.x.max(self.style.size.x)),
            self.style.size.y.min(max_size.y.max(self.style.size.y)),
        );
        let new_bounds =
            Rect::from_min_max(origin, Vec2::new(origin.x + size.x, origin.y + size.y));
        if self.bounds.min != new_bounds.min || self.bounds.max != new_bounds.max {
            self.bounds = new_bounds;
            self.dirty = true;
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let track_color = if !self.enabled {
            self.style.track_color_disabled
        } else if self.checked {
            if self.hovered {
                self.style.track_color_hover
            } else {
                self.style.track_color_on
            }
        } else if self.hovered {
            self.style.track_color_hover
        } else {
            self.style.track_color_off
        };

        let border = if self.focused {
            self.style
                .focus_border_color
                .or(self.style.track_border_color)
        } else {
            self.style.track_border_color
        };

        renderer.draw_rounded_rect_with_shadow(
            self.track_rect(),
            self.style.track_corner_radius,
            Some(track_color),
            border.map(|color| StrokeStyle::new(color, self.style.track_border_width)),
            None,
        );

        let center = self.handle_center();
        let handle_color = if !self.enabled {
            self.style.handle_color_disabled
        } else if self.checked {
            self.style.handle_color_on
        } else {
            self.style.handle_color_off
        };

        if let Some(shadow) = self.style.handle_shadow {
            renderer.draw_rounded_rect_with_shadow(
                Rect::from_center_size(center, Vec2::splat(self.style.handle_radius * 2.0)),
                self.style.handle_radius,
                Some(handle_color),
                None,
                Some(shadow),
            );
        } else {
            renderer.draw_circle(center, self.style.handle_radius, Some(handle_color), None);
        }
    }

    fn is_dirty(&self) -> bool {
        self.dirty
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}
