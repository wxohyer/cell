use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::widget::{Widget, WidgetId, WidgetInteraction};
use crate::renderer::{Renderer, StrokeStyle};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitchEvent {
    None,
    Toggled(bool),
}

impl Default for SwitchEvent {
    fn default() -> Self {
        SwitchEvent::None
    }
}

#[derive(Clone, Debug)]
pub struct Switch {
    id: WidgetId,
    checked: bool,
    style: SwitchStyle,
    bounds: Rect,
    knob_center: Vec2,
    hovered: bool,
    pressed: bool,
    enabled: bool,
    dirty: bool,
}

impl Switch {
    pub fn new(checked: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            checked,
            style: SwitchStyle::default(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            knob_center: Vec2::ZERO,
            hovered: false,
            pressed: false,
            enabled: true,
            dirty: true,
        }
    }

    pub fn with_style(mut self, style: SwitchStyle) -> Self {
        self.style = style;
        self.dirty = true;
        self
    }

    pub fn is_checked(&self) -> bool {
        self.checked
    }

    pub fn set_checked(&mut self, checked: bool) {
        if self.checked != checked {
            self.checked = checked;
            self.dirty = true;
            self.update_knob_center();
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            if !enabled {
                if self.hovered || self.pressed {
                    self.hovered = false;
                    self.pressed = false;
                }
            }
            self.dirty = true;
        }
    }

    pub fn style(&self) -> &SwitchStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut SwitchStyle {
        self.dirty = true;
        &mut self.style
    }

    fn update_knob_center(&mut self) {
        let radius = self.knob_radius();
        let padding = self.style.padding;
        let y = self.bounds.min.y + padding + radius;
        let x = if self.checked {
            self.bounds.max.x - padding - radius
        } else {
            self.bounds.min.x + padding + radius
        };
        self.knob_center = Vec2::new(x, y);
    }

    fn knob_radius(&self) -> f32 {
        ((self.bounds.height() - self.style.padding * 2.0) * 0.5).max(0.0)
    }

    pub fn update_interaction(&mut self, interaction: WidgetInteraction) -> SwitchEvent {
        if !self.enabled {
            if self.hovered || self.pressed {
                self.hovered = false;
                self.pressed = false;
                self.dirty = true;
            }
            return SwitchEvent::None;
        }

        if let Some(pointer) = interaction.pointer {
            let inside = rect_contains(self.bounds, pointer.position);
            if self.hovered != inside {
                self.hovered = inside;
                self.dirty = true;
            }

            if inside && pointer.pressed {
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
                        self.checked = !self.checked;
                        self.update_knob_center();
                        return SwitchEvent::Toggled(self.checked);
                    }
                }
            }

            if !inside && !pointer.pressed {
                if self.hovered {
                    self.hovered = false;
                    self.dirty = true;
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

        if interaction.activate && interaction.focus {
            self.checked = !self.checked;
            self.update_knob_center();
            self.dirty = true;
            return SwitchEvent::Toggled(self.checked);
        }

        SwitchEvent::None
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
            self.style.size.x.min(max_size.x),
            self.style.size.y.min(max_size.y),
        );
        let bounds = Rect::from_min_max(origin, origin + size);
        if self.bounds != bounds {
            self.bounds = bounds;
            self.dirty = true;
        }
        self.update_knob_center();
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let (background, knob_color, overlay) = if !self.enabled {
            (
                self.style.background_disabled,
                self.style.knob_disabled,
                None,
            )
        } else if self.pressed {
            (
                if self.checked {
                    self.style.background_on
                } else {
                    self.style.background_off
                },
                self.style.knob_color,
                self.style.pressed_overlay,
            )
        } else if self.hovered {
            (
                if self.checked {
                    self.style.background_on
                } else {
                    self.style.background_off
                },
                self.style.knob_color,
                self.style.hover_overlay,
            )
        } else if self.checked {
            (self.style.background_on, self.style.knob_color, None)
        } else {
            (self.style.background_off, self.style.knob_color, None)
        };

        renderer.draw_rounded_rect(
            self.bounds,
            CornerRadii::same(self.style.corner_radius),
            Some(background),
            self.style
                .border_color
                .map(|color| StrokeStyle::new(color, self.style.border_width)),
        );

        if let Some(overlay) = overlay {
            renderer.draw_rounded_rect(
                self.bounds,
                CornerRadii::same(self.style.corner_radius),
                Some(overlay),
                None,
            );
        }

        renderer.draw_circle(self.knob_center, self.knob_radius(), Some(knob_color), None);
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

#[derive(Clone, Copy, Debug)]
pub struct SwitchStyle {
    pub size: Vec2,
    pub background_on: Color32,
    pub background_off: Color32,
    pub background_disabled: Color32,
    pub knob_color: Color32,
    pub knob_disabled: Color32,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub padding: f32,
    pub corner_radius: f32,
    pub hover_overlay: Option<Color32>,
    pub pressed_overlay: Option<Color32>,
}

impl Default for SwitchStyle {
    fn default() -> Self {
        Self {
            size: Vec2::new(48.0, 24.0),
            background_on: Color32::from_rgb(82, 196, 26),
            background_off: Color32::from_rgb(70, 78, 102),
            background_disabled: Color32::from_rgba_unmultiplied(70, 78, 102, 120),
            knob_color: Color32::from_rgb(245, 247, 252),
            knob_disabled: Color32::from_rgb(200, 204, 210),
            border_color: Some(Color32::from_rgba_unmultiplied(12, 16, 32, 120)),
            border_width: 1.0,
            padding: 2.0,
            corner_radius: 12.0,
            hover_overlay: Some(Color32::from_rgba_unmultiplied(255, 255, 255, 24)),
            pressed_overlay: Some(Color32::from_rgba_unmultiplied(0, 0, 0, 40)),
        }
    }
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}
