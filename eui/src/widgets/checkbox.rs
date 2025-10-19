use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::widget::{Widget, WidgetId, WidgetInteraction, estimate_text_size};
use crate::{
    atlas::UiAssetId,
    frame::Shadow,
    renderer::{Renderer, StrokeStyle},
};

/// 复选框事件：仅在状态改变时产生
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckboxEvent {
    None,
    Changed(bool),
}

impl Default for CheckboxEvent {
    fn default() -> Self {
        CheckboxEvent::None
    }
}

/// 简单的复选框控件，带有文本标签
#[derive(Clone, Debug)]
pub struct Checkbox {
    id: WidgetId,
    label: String,
    checked: bool,
    enabled: bool,
    hovered: bool,
    focused: bool,
    pressed: bool,
    bounds: Rect,
    box_rect: Rect,
    text_origin: Vec2,
    style: CheckboxStyle,
    dirty: bool,
}

impl Checkbox {
    pub fn new(label: impl Into<String>) -> Self {
        Self::with_style(label, CheckboxStyle::default())
    }

    pub fn with_style(label: impl Into<String>, style: CheckboxStyle) -> Self {
        let label = label.into();
        Self {
            id: Uuid::new_v4(),
            label,
            checked: false,
            enabled: true,
            hovered: false,
            focused: false,
            pressed: false,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            box_rect: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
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
            if self.hovered {
                self.hovered = false;
                self.dirty = true;
            }
            if self.focused {
                self.focused = false;
                self.dirty = true;
            }
            if self.pressed {
                self.pressed = false;
                self.dirty = true;
            }
        }
    }

    pub fn style(&self) -> &CheckboxStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut CheckboxStyle {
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
                        self.checked = !self.checked;
                        self.dirty = true;
                        event = CheckboxEvent::Changed(self.checked);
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
            self.checked = !self.checked;
            self.dirty = true;
            event = CheckboxEvent::Changed(self.checked);
        }

        event
    }
}

impl Widget for Checkbox {
    fn id(&self) -> WidgetId {
        self.id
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
            renderer.draw_rounded_rect_with_shadow(
                self.box_rect,
                self.style.corner_radii,
                Some(visual.background),
                None,
                self.style.shadow,
            );
            renderer.draw_sprite(self.box_rect, sprite.background, visual.border_color);
            if self.checked {
                renderer.draw_sprite(self.box_rect, sprite.checkmark, visual.check_color);
            }
        } else {
            let stroke = StrokeStyle::new(visual.border_color, self.style.border_width);
            renderer.draw_rounded_rect_with_shadow(
                self.box_rect,
                self.style.corner_radii,
                Some(visual.background),
                Some(stroke),
                self.style.shadow,
            );

            if self.checked {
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
                    renderer.draw_rounded_rect(
                        inner,
                        inner_rounding,
                        Some(visual.check_color),
                        None,
                    );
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
                        StrokeStyle::new(visual.check_color, self.style.check_stroke_width),
                        false,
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
}

#[derive(Clone, Copy, Debug)]
pub struct CheckboxSpriteSet {
    pub background: UiAssetId,
    pub checkmark: UiAssetId,
}

impl Default for CheckboxSpriteSet {
    fn default() -> Self {
        Self {
            background: UiAssetId::CheckboxBackground,
            checkmark: UiAssetId::CheckboxCheckmark,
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
    pub sprite: Option<CheckboxSpriteSet>,
}

impl Default for CheckboxStyle {
    fn default() -> Self {
        let normal = CheckboxVisual::new(
            Color32::from_rgb(40, 40, 45),
            Color32::from_rgb(200, 200, 210),
            Color32::from_rgb(65, 105, 225),
            Color32::from_rgb(220, 220, 225),
        );
        let hover = CheckboxVisual::new(
            Color32::from_rgb(55, 55, 60),
            Color32::from_rgb(235, 235, 240),
            Color32::from_rgb(90, 140, 255),
            Color32::from_rgb(240, 240, 245),
        );
        let focus = CheckboxVisual::new(
            Color32::from_rgb(50, 50, 55),
            Color32::from_rgb(255, 255, 255),
            Color32::from_rgb(90, 140, 255),
            Color32::from_rgb(240, 240, 245),
        );
        let pressed = CheckboxVisual::new(
            Color32::from_rgb(35, 35, 40),
            Color32::from_rgb(200, 200, 210),
            Color32::from_rgb(50, 90, 200),
            Color32::from_rgb(220, 220, 225),
        );
        let disabled = CheckboxVisual::new(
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
            box_size: Vec2::new(20.0, 20.0),
            check_inset: 4.0,
            min_size: Vec2::new(80.0, 28.0),
            corner_radii: CornerRadii::same(5.0),
            shadow: Some(Shadow {
                offset: Vec2::new(0.0, 1.0),
                spread: 0.0,
                blur: 6.0,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 120),
            }),
            draw_check_fill: true,
            draw_checkmark: true,
            check_stroke_width: 2.5,
            sprite: None,
        }
    }
}

impl CheckboxStyle {
    pub fn with_textured(mut self) -> Self {
        self.sprite = Some(CheckboxSpriteSet::default());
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
            activate: false,
            text_edit: None,
        };
        let event = checkbox.update_interaction(release);
        assert_eq!(event, CheckboxEvent::Changed(true));
        assert!(checkbox.is_checked());
    }
}
