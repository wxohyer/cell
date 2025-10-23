use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use super::button::{Button, ButtonEvent, ButtonStyle};
use super::widget::{Widget, WidgetId, WidgetInteraction, estimate_text_size};
use crate::renderer::{Renderer, StrokeStyle};

use super::popover::PopoverStyle;

/// Popconfirm 控件的事件结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopconfirmEvent {
    None,
    Confirmed,
    Cancelled,
    Dismissed,
}

impl Default for PopconfirmEvent {
    fn default() -> Self {
        PopconfirmEvent::None
    }
}

/// Popconfirm 的额外样式配置。
#[derive(Clone, Copy, Debug)]
pub struct PopconfirmStyle {
    pub popover: PopoverStyle,
    pub button_spacing: f32,
    pub button_row_top_margin: f32,
    pub button_style: ButtonStyle,
    pub cancel_button_style: ButtonStyle,
}

impl Default for PopconfirmStyle {
    fn default() -> Self {
        let mut confirm_style = ButtonStyle::default();
        confirm_style.font_size = 16.0;
        confirm_style.padding = Vec2::new(14.0, 6.0);

        let mut cancel_style = confirm_style;
        cancel_style.normal.background = Color32::from_rgb(48, 54, 66);
        cancel_style.hover.background = Color32::from_rgb(60, 70, 84);
        cancel_style.focus.background = Color32::from_rgb(60, 70, 84);
        cancel_style.pressed.background = Color32::from_rgb(72, 82, 96);

        Self {
            popover: PopoverStyle::default(),
            button_spacing: 12.0,
            button_row_top_margin: 16.0,
            button_style: confirm_style,
            cancel_button_style: cancel_style,
        }
    }
}

/// 弹出式确认框。
#[derive(Clone, Debug)]
pub struct Popconfirm {
    id: WidgetId,
    title: Option<String>,
    description: String,
    style: PopconfirmStyle,
    bounds: Rect,
    title_origin: Option<Vec2>,
    description_origin: Vec2,
    confirm_button: Button,
    cancel_button: Button,
    visible: bool,
    dirty: bool,
}

impl Popconfirm {
    pub fn new(description: impl Into<String>) -> Self {
        Self::with_style(description, PopconfirmStyle::default())
    }

    pub fn with_style(description: impl Into<String>, style: PopconfirmStyle) -> Self {
        let confirm = Button::new("确认").with_style(style.button_style);
        let cancel = Button::new("取消").with_style(style.cancel_button_style);
        Self {
            id: Uuid::new_v4(),
            title: Some("是否继续操作?".to_string()),
            description: description.into(),
            style,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            title_origin: None,
            description_origin: Vec2::ZERO,
            confirm_button: confirm,
            cancel_button: cancel,
            visible: true,
            dirty: true,
        }
    }

    pub fn id(&self) -> WidgetId {
        self.id
    }

    pub fn set_title(&mut self, title: Option<String>) {
        if self.title != title {
            self.title = title;
            self.dirty = true;
        }
    }

    pub fn set_confirm_text(&mut self, text: impl Into<String>) {
        self.confirm_button.set_label(text);
        self.dirty = true;
    }

    pub fn set_cancel_text(&mut self, text: impl Into<String>) {
        self.cancel_button.set_label(text);
        self.dirty = true;
    }

    pub fn set_description(&mut self, description: impl Into<String>) {
        let description = description.into();
        if self.description != description {
            self.description = description;
            self.dirty = true;
        }
    }

    pub fn set_visible(&mut self, visible: bool) {
        if self.visible != visible {
            self.visible = visible;
            self.dirty = true;
        }
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    fn measure_title(&self) -> Vec2 {
        self.title
            .as_ref()
            .map(|text| estimate_text_size(text, self.style.popover.title_font_size))
            .unwrap_or(Vec2::ZERO)
    }

    fn measure_description(&self) -> Vec2 {
        if self.description.is_empty() {
            Vec2::ZERO
        } else {
            estimate_text_size(&self.description, self.style.popover.content_font_size)
        }
    }

    pub fn update_interaction(&mut self, interaction: WidgetInteraction) -> PopconfirmEvent {
        if !self.visible {
            return PopconfirmEvent::None;
        }

        let mut event = PopconfirmEvent::None;
        let confirm_event = self.confirm_button.update_interaction(interaction.clone());
        if matches!(confirm_event, ButtonEvent::Clicked) {
            self.visible = false;
            self.dirty = true;
            return PopconfirmEvent::Confirmed;
        }
        let cancel_event = self.cancel_button.update_interaction(interaction.clone());
        if matches!(cancel_event, ButtonEvent::Clicked) {
            self.visible = false;
            self.dirty = true;
            return PopconfirmEvent::Cancelled;
        }

        if self.style.popover.dismiss_on_background {
            if let Some(pointer) = interaction.pointer {
                if pointer.pressed && !rect_contains(self.bounds, pointer.position) {
                    self.visible = false;
                    self.dirty = true;
                    event = PopconfirmEvent::Dismissed;
                }
            }
        }

        event
    }
}

impl Widget for Popconfirm {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        if !self.visible {
            return Vec2::ZERO;
        }
        let title = self.measure_title();
        let content = self.measure_description();
        let confirm_pref = self.confirm_button.preferred_size();
        let cancel_pref = self.cancel_button.preferred_size();
        let buttons_width = confirm_pref.x + cancel_pref.x + self.style.button_spacing;
        let inner_width = title.x.max(content.x).max(buttons_width);
        let mut height =
            content.y + self.style.button_row_top_margin + confirm_pref.y.max(cancel_pref.y);
        if title.y > 0.0 {
            height += title.y + self.style.popover.spacing;
        }
        Vec2::new(
            self.style
                .popover
                .preferred_size
                .x
                .max(inner_width + self.style.popover.padding.x * 2.0),
            self.style
                .popover
                .preferred_size
                .y
                .max(height + self.style.popover.padding.y * 2.0),
        )
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        if !self.visible {
            self.bounds = Rect::from_min_max(origin, origin);
            self.title_origin = None;
            self.description_origin = origin;
            return;
        }

        let preferred = self.preferred_size();
        let width = preferred.x.min(max_size.x);
        let height = preferred.y.min(max_size.y);
        let new_bounds = Rect::from_min_max(origin, Vec2::new(origin.x + width, origin.y + height));
        if self.bounds.min != new_bounds.min || self.bounds.max != new_bounds.max {
            self.bounds = new_bounds;
            self.dirty = true;
        }

        let mut cursor = Vec2::new(
            self.bounds.min.x + self.style.popover.padding.x,
            self.bounds.min.y + self.style.popover.padding.y,
        );

        if let Some(title) = self.title.as_ref() {
            self.title_origin = Some(cursor);
            cursor.y += estimate_text_size(title, self.style.popover.title_font_size).y;
            cursor.y += self.style.popover.spacing;
        } else {
            self.title_origin = None;
        }

        self.description_origin = cursor;
        cursor.y += self
            .measure_description()
            .y
            .max(self.style.popover.content_font_size);
        cursor.y += self.style.button_row_top_margin;

        let inner_width = self.bounds.width() - self.style.popover.padding.x * 2.0;
        let confirm_pref = self.confirm_button.preferred_size();
        let cancel_pref = self.cancel_button.preferred_size();
        let button_height = confirm_pref.y.max(cancel_pref.y);

        let max_button_width = ((inner_width - self.style.button_spacing) * 0.5).max(0.0);
        let cancel_width = cancel_pref.x.min(max_button_width).max(48.0);
        let confirm_width = confirm_pref.x.min(max_button_width).max(48.0);
        let buttons_width = cancel_width + confirm_width + self.style.button_spacing;
        let start_x = self.bounds.min.x
            + self.style.popover.padding.x
            + (inner_width - buttons_width).max(0.0);

        self.cancel_button.layout(
            Vec2::new(start_x, cursor.y),
            Vec2::new(cancel_width, button_height),
        );
        self.confirm_button.layout(
            Vec2::new(start_x + cancel_width + self.style.button_spacing, cursor.y),
            Vec2::new(confirm_width, button_height),
        );
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if !self.visible {
            return;
        }

        renderer.draw_rounded_rect_with_shadow(
            self.bounds,
            self.style.popover.corner_radii,
            Some(self.style.popover.background),
            self.style
                .popover
                .border_color
                .map(|color| StrokeStyle::new(color, self.style.popover.border_width)),
            self.style.popover.shadow,
        );

        if let Some(origin) = self.title_origin {
            if let Some(title) = self.title.as_ref() {
                renderer.draw_text(
                    origin,
                    title,
                    self.style.popover.title_color,
                    self.style.popover.title_font_size,
                    None,
                );
            }
        }

        renderer.draw_text(
            self.description_origin,
            &self.description,
            self.style.popover.content_color,
            self.style.popover.content_font_size,
            None,
        );

        self.cancel_button.render(renderer);
        self.confirm_button.render(renderer);
    }

    fn is_dirty(&self) -> bool {
        self.dirty || self.cancel_button.is_dirty() || self.confirm_button.is_dirty()
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.cancel_button.mark_clean();
        self.confirm_button.mark_clean();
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
