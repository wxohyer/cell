//! 二态开关控件，负责显示开关状态并产生切换事件。

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::widget::{Widget, WidgetId, WidgetInteraction};
use crate::renderer::{Renderer, StrokeStyle};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SwitchEvent {
    #[default]
    None,
    Toggled(bool),
}

#[derive(Clone, Debug)]
/// 表示开/关状态的二态控件。
pub struct Switch {
    id: WidgetId,
    bounds: Rect,
    knob_bounds: Rect,
    style: SwitchStyle,
    checked: bool,
    hovered: bool,
    pressed: bool,
    enabled: bool,
    dirty: bool,
}

impl Default for Switch {
    fn default() -> Self {
        Self::new()
    }
}

impl Switch {
    pub fn new() -> Self {
        Self::with_style(SwitchStyle::default())
    }

    pub fn with_style(style: SwitchStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            knob_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            style,
            checked: false,
            hovered: false,
            pressed: false,
            enabled: true,
            dirty: true,
        }
    }

    pub fn checked(&self) -> bool {
        self.checked
    }

    pub fn set_checked(&mut self, checked: bool) {
        if self.checked != checked {
            self.checked = checked;
            self.update_knob_bounds();
            self.dirty = true;
        }
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            if !enabled {
                self.hovered = false;
                self.pressed = false;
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

    fn update_knob_bounds(&mut self) {
        let padding = self.style.padding;
        let track = Rect::from_min_max(
            Vec2::new(self.bounds.min.x + padding.x, self.bounds.min.y + padding.y),
            Vec2::new(self.bounds.max.x - padding.x, self.bounds.max.y - padding.y),
        );
        let knob_diameter = (track.height() - self.style.knob_margin * 2.0).max(0.0);
        let knob_size = Vec2::splat(knob_diameter);
        let knob_min_x = if self.checked {
            track.max.x - knob_diameter - self.style.knob_margin
        } else {
            track.min.x + self.style.knob_margin
        };
        let knob_min = Vec2::new(knob_min_x, track.min.y + self.style.knob_margin);
        let knob_max = knob_min + knob_size;
        let new_bounds = Rect::from_min_max(knob_min, knob_max);
        if self.knob_bounds != new_bounds {
            self.knob_bounds = new_bounds;
            self.dirty = true;
        }
    }

    fn track_color(&self) -> Color32 {
        if !self.enabled {
            return self.style.background_disabled;
        }
        if self.checked {
            if self.hovered {
                return self.style.background_on_hover;
            }
            self.style.background_on
        } else {
            if self.hovered {
                return self.style.background_off_hover;
            }
            self.style.background_off
        }
    }

    pub fn update_interaction(&mut self, interaction: WidgetInteraction) -> SwitchEvent {
        if !self.enabled {
            return SwitchEvent::None;
        }

        let mut event = SwitchEvent::None;
        if let Some(pointer) = interaction.pointer {
            let inside = rect_contains(self.bounds, pointer.position);
            if self.hovered != inside {
                self.hovered = inside;
                self.dirty = true;
            }

            if inside && pointer.pressed && !self.pressed {
                self.pressed = true;
                self.dirty = true;
            }

            if pointer.released {
                if self.pressed && inside {
                    self.checked = !self.checked;
                    self.update_knob_bounds();
                    self.dirty = true;
                    event = SwitchEvent::Toggled(self.checked);
                }
                self.pressed = false;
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

        if interaction.activate {
            self.checked = !self.checked;
            self.update_knob_bounds();
            self.dirty = true;
            event = SwitchEvent::Toggled(self.checked);
        }

        event
    }
}

impl Widget for Switch {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn is_focusable(&self) -> bool {
        self.enabled
    }

    fn preferred_size(&self) -> Vec2 {
        self.style.size
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = Vec2::new(
            self.style.size.x.min(max_size.x),
            self.style.size.y.min(max_size.y),
        );
        let new_bounds = Rect::from_min_max(origin, origin + size);
        if self.bounds != new_bounds {
            self.bounds = new_bounds;
            self.dirty = true;
        }
        self.update_knob_bounds();
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let track_color = self.track_color();
        renderer.draw_rounded_rect_aa(
            self.bounds,
            self.style.corner_radii,
            Some(track_color),
            self.style
                .border_color
                .map(|color| StrokeStyle::new(color, self.style.border_width)),
        );

        let knob_color = if self.checked {
            self.style.knob_color_on
        } else {
            self.style.knob_color
        };
        renderer.draw_rounded_rect_aa(
            self.knob_bounds,
            CornerRadii::same(self.knob_bounds.height() * 0.5),
            Some(knob_color),
            None,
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

    fn mark_clean(&mut self) {
        self.dirty = false;
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SwitchStyle {
    pub size: Vec2,
    pub padding: Vec2,
    pub corner_radii: CornerRadii,
    pub background_on: Color32,
    pub background_on_hover: Color32,
    pub background_off: Color32,
    pub background_off_hover: Color32,
    pub background_disabled: Color32,
    pub knob_color: Color32,
    pub knob_color_on: Color32,
    pub knob_margin: f32,
    pub border_color: Option<Color32>,
    pub border_width: f32,
}

impl Default for SwitchStyle {
    fn default() -> Self {
        Self {
            size: Vec2::new(44.0, 24.0),
            padding: Vec2::splat(2.0),
            corner_radii: CornerRadii::same(12.0),
            background_on: Color32::from_rgb(52, 213, 135),
            background_on_hover: Color32::from_rgb(62, 223, 145),
            background_off: Color32::from_rgb(72, 76, 88),
            background_off_hover: Color32::from_rgb(86, 90, 102),
            background_disabled: Color32::from_rgb(54, 56, 64),
            knob_color: Color32::from_rgb(240, 242, 247),
            knob_color_on: Color32::from_rgb(240, 242, 247),
            knob_margin: 2.0,
            border_color: Some(Color32::from_rgba_unmultiplied(255, 255, 255, 30)),
            border_width: 1.0,
        }
    }
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}
