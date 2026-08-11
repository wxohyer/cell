//! 下拉选择控件及其展开、选择和关闭事件。

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::widget::{Widget, WidgetId, WidgetInteraction, estimate_text_size};
use crate::renderer::{Renderer, StrokeStyle};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectEvent {
    None,
    Opened,
    Closed,
    Changed(usize),
}

impl Default for SelectEvent {
    fn default() -> Self {
        SelectEvent::None
    }
}

#[derive(Clone, Debug)]
pub struct Select {
    id: WidgetId,
    bounds: Rect,
    dropdown_bounds: Rect,
    option_bounds: Vec<Rect>,
    style: SelectStyle,
    options: Vec<String>,
    selected: Option<usize>,
    open: bool,
    hovered: Option<usize>,
    pointer_down: bool,
    dirty: bool,
}

impl Select {
    pub fn new(options: Vec<String>) -> Self {
        let mut select = Self::with_style(SelectStyle::default());
        select.set_options(options);
        select
    }

    pub fn with_style(style: SelectStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dropdown_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            option_bounds: Vec::new(),
            style,
            options: Vec::new(),
            selected: None,
            open: false,
            hovered: None,
            pointer_down: false,
            dirty: true,
        }
    }

    pub fn set_options(&mut self, options: Vec<String>) {
        self.options = options;
        if let Some(selected) = self.selected {
            if selected >= self.options.len() {
                self.selected = None;
            }
        }
        self.option_bounds.resize(
            self.options.len(),
            Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
        );
        self.dirty = true;
    }

    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    pub fn set_selected(&mut self, index: Option<usize>) {
        if self.selected != index {
            self.selected = index;
            self.dirty = true;
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn style(&self) -> &SelectStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut SelectStyle {
        self.dirty = true;
        &mut self.style
    }

    fn update_dropdown_bounds(&mut self) {
        if !self.open {
            self.dropdown_bounds = Rect::from_min_max(self.bounds.max, self.bounds.max);
            return;
        }
        let height = self.style.option_height * self.options.len() as f32;
        let dropdown = Rect::from_min_max(
            Vec2::new(
                self.bounds.min.x,
                self.bounds.max.y + self.style.dropdown_offset,
            ),
            Vec2::new(
                self.bounds.max.x,
                self.bounds.max.y + self.style.dropdown_offset + height,
            ),
        );
        if self.dropdown_bounds != dropdown {
            self.dropdown_bounds = dropdown;
            self.dirty = true;
        }
        self.update_option_bounds();
    }

    fn update_option_bounds(&mut self) {
        let mut current_min = Vec2::new(self.dropdown_bounds.min.x, self.dropdown_bounds.min.y);
        for rect in &mut self.option_bounds {
            let next = Rect::from_min_max(
                current_min,
                Vec2::new(
                    self.dropdown_bounds.max.x,
                    current_min.y + self.style.option_height,
                ),
            );
            if *rect != next {
                *rect = next;
                self.dirty = true;
            }
            current_min.y += self.style.option_height;
        }
    }

    fn hit_test(&self, position: Vec2) -> Option<usize> {
        for (index, rect) in self.option_bounds.iter().enumerate() {
            if rect_contains(*rect, position) {
                return Some(index);
            }
        }
        None
    }

    pub fn update_interaction(&mut self, interaction: WidgetInteraction) -> SelectEvent {
        let mut event = SelectEvent::None;
        if let Some(pointer) = interaction.pointer {
            let just_pressed = pointer.pressed && !self.pointer_down;
            let just_released = pointer.released;
            self.pointer_down = pointer.pressed;

            let in_field = rect_contains(self.bounds, pointer.position);
            let hovered_index = self.hit_test(pointer.position);

            if just_pressed {
                if in_field {
                    self.open = !self.open;
                    self.update_dropdown_bounds();
                    if !self.open {
                        if self.hovered.take().is_some() {
                            self.dirty = true;
                        }
                    }
                    self.dirty = true;
                    event = if self.open {
                        SelectEvent::Opened
                    } else {
                        SelectEvent::Closed
                    };
                } else if self.open {
                    if let Some(index) = hovered_index {
                        if self.hovered != Some(index) {
                            self.hovered = Some(index);
                            self.dirty = true;
                        }
                    } else {
                        self.open = false;
                        self.update_dropdown_bounds();
                        self.dirty = true;
                        event = SelectEvent::Closed;
                    }
                }
            }

            if self.open {
                if self.hovered != hovered_index {
                    self.hovered = hovered_index;
                    self.dirty = true;
                }
            } else if self.hovered.take().is_some() {
                self.dirty = true;
            }

            if just_released && self.open {
                if let Some(index) = hovered_index {
                    if Some(index) != self.selected {
                        self.selected = Some(index);
                        self.dirty = true;
                        event = SelectEvent::Changed(index);
                    }
                    self.open = false;
                    self.update_dropdown_bounds();
                    if self.hovered.take().is_some() {
                        self.dirty = true;
                    }
                    self.dirty = true;
                    if matches!(event, SelectEvent::None) {
                        event = SelectEvent::Closed;
                    }
                } else if !in_field {
                    self.open = false;
                    self.update_dropdown_bounds();
                    if self.hovered.take().is_some() {
                        self.dirty = true;
                    }
                    self.dirty = true;
                    event = SelectEvent::Closed;
                }
            }
        } else {
            if self.open {
                if self.hovered.take().is_some() {
                    self.dirty = true;
                }
            } else if self.hovered.take().is_some() {
                self.dirty = true;
            }
            if self.pointer_down {
                self.pointer_down = false;
            }
        }

        event
    }
}

impl Widget for Select {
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
        let new_bounds = Rect::from_min_max(origin, origin + size);
        if self.bounds != new_bounds {
            self.bounds = new_bounds;
            self.dirty = true;
        }
        self.update_dropdown_bounds();
    }

    fn bounds(&self) -> Rect {
        if self.open {
            Rect::from_min_max(self.bounds.min, self.dropdown_bounds.max)
        } else {
            self.bounds
        }
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rounded_rect(
            self.bounds,
            self.style.corner_radii,
            Some(self.style.background_color),
            self.style
                .border_color
                .map(|color| StrokeStyle::new(color, self.style.border_width)),
        );

        let selected_text = self
            .selected
            .and_then(|index| self.options.get(index))
            .cloned()
            .unwrap_or_else(|| self.style.placeholder.clone());
        let text_size = estimate_text_size(&selected_text, self.style.font_size);
        let origin = Vec2::new(
            self.bounds.min.x + self.style.padding.x,
            self.bounds.min.y + (self.bounds.height() - text_size.y) * 0.5,
        );
        renderer.draw_text(
            origin,
            &selected_text,
            self.style.text_color,
            self.style.font_size,
            None,
        );

        if self.open {
            renderer.draw_rounded_rect(
                self.dropdown_bounds,
                CornerRadii::same(self.style.corner_radii.bottom_left),
                Some(self.style.dropdown_background_color),
                Some(StrokeStyle::new(
                    self.style.dropdown_border_color,
                    self.style.border_width,
                )),
            );

            for (index, rect) in self.option_bounds.iter().enumerate() {
                let hovered = self.hovered == Some(index);
                let fill = if hovered {
                    self.style.option_hover_background
                } else {
                    self.style.dropdown_background_color
                };
                renderer.draw_rect(*rect, Some(fill), None);

                if let Some(option) = self.options.get(index) {
                    let text_size = estimate_text_size(option, self.style.font_size);
                    let origin = Vec2::new(
                        rect.min.x + self.style.padding.x,
                        rect.min.y + (rect.height() - text_size.y) * 0.5,
                    );
                    renderer.draw_text(
                        origin,
                        option,
                        self.style.text_color,
                        self.style.font_size,
                        None,
                    );
                }
            }
        }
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

#[derive(Clone, Debug)]
pub struct SelectStyle {
    pub size: Vec2,
    pub padding: Vec2,
    pub font_size: f32,
    pub text_color: Color32,
    pub placeholder: String,
    pub background_color: Color32,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub corner_radii: CornerRadii,
    pub dropdown_background_color: Color32,
    pub dropdown_border_color: Color32,
    pub dropdown_offset: f32,
    pub option_height: f32,
    pub option_hover_background: Color32,
}

impl Default for SelectStyle {
    fn default() -> Self {
        Self {
            size: Vec2::new(200.0, 36.0),
            padding: Vec2::new(12.0, 0.0),
            font_size: 16.0,
            text_color: Color32::from_rgb(220, 224, 235),
            placeholder: "请选择".to_string(),
            background_color: Color32::from_rgb(36, 38, 48),
            border_color: Some(Color32::from_rgba_unmultiplied(255, 255, 255, 30)),
            border_width: 1.0,
            corner_radii: CornerRadii::same(8.0),
            dropdown_background_color: Color32::from_rgb(40, 42, 52),
            dropdown_border_color: Color32::from_rgba_unmultiplied(255, 255, 255, 25),
            dropdown_offset: 6.0,
            option_height: 32.0,
            option_hover_background: Color32::from_rgb(58, 60, 72),
        }
    }
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::widget::{PointerState, WidgetInteraction};

    #[test]
    fn select_opens_only_once_per_press() {
        let mut select = Select::new(vec!["A".into()]);
        select.layout(Vec2::ZERO, Vec2::new(120.0, 36.0));

        let first_press = WidgetInteraction {
            pointer: Some(PointerState {
                position: Vec2::new(10.0, 10.0),
                pressed: true,
                released: false,
            }),
            ..Default::default()
        };
        assert_eq!(select.update_interaction(first_press), SelectEvent::Opened);
        assert!(select.is_open());

        let held_press = WidgetInteraction {
            pointer: Some(PointerState {
                position: Vec2::new(10.0, 10.0),
                pressed: true,
                released: false,
            }),
            ..Default::default()
        };
        assert_eq!(select.update_interaction(held_press), SelectEvent::None);
        assert!(select.is_open());
    }
}
