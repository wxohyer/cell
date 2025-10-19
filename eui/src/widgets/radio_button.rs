use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use super::widget::{Widget, WidgetId, WidgetInteraction, estimate_text_size};
use crate::atlas::UiAssetId;
use crate::renderer::{Renderer, StrokeStyle};

/// 单选按钮事件：仅当进入选中状态时触发
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RadioButtonEvent {
    None,
    Selected,
}

impl Default for RadioButtonEvent {
    fn default() -> Self {
        RadioButtonEvent::None
    }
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
    pressed: bool,
    bounds: Rect,
    circle_center: Vec2,
    text_origin: Vec2,
    style: RadioButtonStyle,
    dirty: bool,
}

impl RadioButton {
    pub fn new(label: impl Into<String>) -> Self {
        Self::with_style(label, RadioButtonStyle::default())
    }

    pub fn with_style(label: impl Into<String>, style: RadioButtonStyle) -> Self {
        let label = label.into();
        Self {
            id: Uuid::new_v4(),
            label,
            selected: false,
            enabled: true,
            hovered: false,
            focused: false,
            pressed: false,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            circle_center: Vec2::ZERO,
            text_origin: Vec2::ZERO,
            style,
            dirty: true,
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
        }
    }

    pub fn is_selected(&self) -> bool {
        self.selected
    }

    pub fn set_selected(&mut self, selected: bool) {
        if self.selected != selected {
            self.selected = selected;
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

    pub fn style(&self) -> &RadioButtonStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut RadioButtonStyle {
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
                    if inside && !self.selected {
                        self.selected = true;
                        self.dirty = true;
                        event = RadioButtonEvent::Selected;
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

        if interaction.activate && self.focused && !self.selected {
            self.selected = true;
            self.dirty = true;
            event = RadioButtonEvent::Selected;
        }

        event
    }
}

impl Widget for RadioButton {
    fn id(&self) -> WidgetId {
        self.id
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
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let visual = if !self.enabled {
            self.style.disabled
        } else if self.pressed {
            self.style.pressed
        } else if self.focused {
            self.style.focus
        } else if self.hovered {
            self.style.hover
        } else {
            self.style.normal
        };

        if let Some(sprite) = self.style.sprite {
            renderer.draw_circle(
                self.circle_center,
                self.style.circle_radius,
                Some(visual.background),
                None,
            );
            let outer_rect = Rect::from_center_size(
                self.circle_center,
                Vec2::splat(self.style.circle_radius * 2.0),
            );
            renderer.draw_sprite(outer_rect, sprite.outer, visual.border_color);
            if self.selected {
                let inner_radius = (self.style.circle_radius - self.style.dot_inset)
                    .clamp(0.0, self.style.circle_radius);
                if inner_radius > f32::EPSILON {
                    let inner_rect =
                        Rect::from_center_size(self.circle_center, Vec2::splat(inner_radius * 2.0));
                    renderer.draw_sprite(inner_rect, sprite.inner, visual.dot_color);
                }
            }
        } else {
            renderer.draw_circle(
                self.circle_center,
                self.style.circle_radius,
                Some(visual.background),
                Some(StrokeStyle::new(
                    visual.border_color,
                    self.style.border_width,
                )),
            );

            if self.selected {
                let inner_radius = (self.style.circle_radius - self.style.dot_inset)
                    .clamp(0.0, self.style.circle_radius);
                if inner_radius > 0.0 {
                    renderer.draw_circle(
                        self.circle_center,
                        inner_radius,
                        Some(visual.dot_color),
                        None,
                    );
                }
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

/// 单选按钮不同状态下的视觉风格
#[derive(Clone, Copy, Debug)]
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
}

/// 纹理化渲染所需的贴图配置。
#[derive(Clone, Copy, Debug)]
pub struct RadioSpriteSet {
    pub outer: UiAssetId,
    pub inner: UiAssetId,
}

impl Default for RadioSpriteSet {
    fn default() -> Self {
        Self {
            outer: UiAssetId::RadioOuter,
            inner: UiAssetId::RadioInner,
        }
    }
}

/// 单选按钮样式配置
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
    pub sprite: Option<RadioSpriteSet>,
}

impl Default for RadioButtonStyle {
    fn default() -> Self {
        let normal = RadioVisual::new(
            Color32::from_rgb(40, 40, 45),
            Color32::from_rgb(200, 200, 210),
            Color32::from_rgb(65, 105, 225),
            Color32::from_rgb(220, 220, 225),
        );
        let hover = RadioVisual::new(
            Color32::from_rgb(55, 55, 60),
            Color32::from_rgb(235, 235, 240),
            Color32::from_rgb(90, 140, 255),
            Color32::from_rgb(240, 240, 245),
        );
        let focus = RadioVisual::new(
            Color32::from_rgb(50, 50, 55),
            Color32::from_rgb(255, 255, 255),
            Color32::from_rgb(90, 140, 255),
            Color32::from_rgb(240, 240, 245),
        );
        let pressed = RadioVisual::new(
            Color32::from_rgb(35, 35, 40),
            Color32::from_rgb(200, 200, 210),
            Color32::from_rgb(50, 90, 200),
            Color32::from_rgb(220, 220, 225),
        );
        let disabled = RadioVisual::new(
            Color32::from_rgb(30, 30, 35),
            Color32::from_rgb(100, 100, 105),
            Color32::from_rgb(100, 100, 110),
            Color32::from_rgb(120, 120, 130),
        );

        Self {
            normal,
            hover,
            focus,
            pressed,
            disabled,
            border_width: 1.0,
            padding: Vec2::new(8.0, 6.0),
            spacing: 8.0,
            font_size: 18.0,
            circle_radius: 10.0,
            dot_inset: 4.0,
            min_size: Vec2::new(80.0, 28.0),
            sprite: None,
        }
    }
}

impl RadioButtonStyle {
    pub fn with_textured(mut self) -> Self {
        self.sprite = Some(RadioSpriteSet::default());
        self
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
            activate: false,
            text_edit: None,
        };
        assert_eq!(
            radio.update_interaction(release_again),
            RadioButtonEvent::None
        );
        assert!(radio.is_selected());
    }
}
