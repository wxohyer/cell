//! 带确认/取消操作的浮层提示控件。

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    UiAction, UiActionKind,
    widget::{
        SemanticsRole, Widget, WidgetId, WidgetInteraction, WidgetSemantics, WidgetUpdate,
        WidgetVisibility, estimate_text_size,
    },
};
use crate::{
    motion::MotionTheme,
    renderer::{Renderer, StrokeStyle},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PopconfirmEvent {
    #[default]
    None,
    Opened,
    Confirmed,
    Cancelled,
    Closed,
}

#[derive(Clone, Debug)]
pub struct Popconfirm {
    id: WidgetId,
    bounds: Rect,
    style: PopconfirmStyle,
    message: String,
    confirm_text: String,
    cancel_text: String,
    message_origin: Vec2,
    confirm_bounds: Rect,
    cancel_bounds: Rect,
    visible: bool,
    dirty: bool,
}

impl Popconfirm {
    pub fn new(message: impl Into<String>) -> Self {
        Self::with_style(message, PopconfirmStyle::default())
    }

    pub fn with_style(message: impl Into<String>, style: PopconfirmStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            style,
            message: message.into(),
            confirm_text: "确定".to_string(),
            cancel_text: "取消".to_string(),
            message_origin: Vec2::ZERO,
            confirm_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            cancel_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            visible: false,
            dirty: true,
        }
    }

    pub fn set_visible(&mut self, visible: bool) -> PopconfirmEvent {
        if self.visible != visible {
            self.visible = visible;
            self.dirty = true;
            if visible {
                return PopconfirmEvent::Opened;
            } else {
                return PopconfirmEvent::Closed;
            }
        }
        PopconfirmEvent::None
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn set_message(&mut self, message: impl Into<String>) {
        let message = message.into();
        if self.message != message {
            self.message = message;
            self.update_message_origin();
            self.dirty = true;
        }
    }

    pub fn set_button_labels(&mut self, confirm: impl Into<String>, cancel: impl Into<String>) {
        let confirm = confirm.into();
        let cancel = cancel.into();
        if self.confirm_text != confirm {
            self.confirm_text = confirm;
            self.dirty = true;
        }
        if self.cancel_text != cancel {
            self.cancel_text = cancel;
            self.dirty = true;
        }
    }

    pub fn style(&self) -> &PopconfirmStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut PopconfirmStyle {
        self.dirty = true;
        &mut self.style
    }

    fn update_message_origin(&mut self) {
        let origin = Vec2::new(
            self.bounds.min.x + self.style.padding.x,
            self.bounds.min.y + self.style.padding.y,
        );
        if (self.message_origin - origin).length_squared() > f32::EPSILON {
            self.message_origin = origin;
            self.dirty = true;
        }
    }

    fn update_button_rects(&mut self) {
        let button_size = Vec2::new(self.style.button_width, self.style.button_height);
        let spacing = self.style.button_spacing;
        let confirm_min = Vec2::new(
            self.bounds.max.x - self.style.padding.x - button_size.x,
            self.bounds.max.y - self.style.padding.y - button_size.y,
        );
        let confirm_rect = Rect::from_min_max(confirm_min, confirm_min + button_size);
        let cancel_min = Vec2::new(confirm_min.x - spacing - button_size.x, confirm_min.y);
        let cancel_rect = Rect::from_min_max(cancel_min, cancel_min + button_size);
        if self.confirm_bounds != confirm_rect {
            self.confirm_bounds = confirm_rect;
            self.dirty = true;
        }
        if self.cancel_bounds != cancel_rect {
            self.cancel_bounds = cancel_rect;
            self.dirty = true;
        }
    }

    pub fn update_interaction(&mut self, interaction: WidgetInteraction) -> PopconfirmEvent {
        if !self.visible {
            return PopconfirmEvent::None;
        }

        if let Some(pointer) = interaction.pointer {
            let inside = rect_contains(self.bounds, pointer.position);
            if pointer.pressed && !inside {
                self.visible = false;
                self.dirty = true;
                return PopconfirmEvent::Closed;
            }
            if pointer.released {
                if rect_contains(self.confirm_bounds, pointer.position) {
                    self.visible = false;
                    self.dirty = true;
                    return PopconfirmEvent::Confirmed;
                } else if rect_contains(self.cancel_bounds, pointer.position) {
                    self.visible = false;
                    self.dirty = true;
                    return PopconfirmEvent::Cancelled;
                }
            }
        }

        PopconfirmEvent::None
    }
}

impl Widget for Popconfirm {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::Dialog).with_label(self.message.clone())
    }

    fn visibility(&self) -> WidgetVisibility {
        if self.visible {
            WidgetVisibility::Visible
        } else {
            WidgetVisibility::Collapsed
        }
    }

    fn update_runtime(
        &mut self,
        interaction: WidgetInteraction,
        _delta_seconds: f32,
        _motion_theme: MotionTheme,
    ) -> WidgetUpdate {
        let kind = match Popconfirm::update_interaction(self, interaction) {
            PopconfirmEvent::None => return WidgetUpdate::default(),
            PopconfirmEvent::Opened => UiActionKind::Opened,
            PopconfirmEvent::Confirmed => UiActionKind::Confirmed,
            PopconfirmEvent::Cancelled => UiActionKind::Cancelled,
            PopconfirmEvent::Closed => UiActionKind::Closed,
        };
        WidgetUpdate::default().with_action(UiAction::new(self.id, kind))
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
        self.update_message_origin();
        self.update_button_rects();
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
            self.style.corner_radii,
            Some(self.style.background_color),
            self.style
                .border_color
                .map(|color| StrokeStyle::new(color, self.style.border_width)),
            self.style.shadow,
        );

        renderer.draw_text(
            self.message_origin,
            &self.message,
            self.style.text_color,
            self.style.font_size,
            None,
        );

        self.draw_button(renderer, self.cancel_bounds, &self.cancel_text, false);
        self.draw_button(renderer, self.confirm_bounds, &self.confirm_text, true);
    }

    fn overlay_descriptor(&self) -> Option<super::overlay::OverlayDescriptor> {
        self.visible.then_some(super::overlay::OverlayDescriptor {
            kind: super::overlay::OverlayKind::Popconfirm,
            bounds: self.bounds,
            pointer_policy: super::overlay::OverlayPointerPolicy::BlockAll,
            dismiss_policy: super::overlay::OverlayDismissPolicy::POPUP,
            focus_scope: false,
            portal: true,
            creates_stacking_context: false,
        })
    }

    fn dismiss_overlay(
        &mut self,
        _reason: super::overlay::OverlayDismissReason,
    ) -> Option<WidgetUpdate> {
        (self.set_visible(false) == PopconfirmEvent::Closed).then(|| {
            WidgetUpdate::default().with_action(UiAction::new(self.id, UiActionKind::Closed))
        })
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

impl Popconfirm {
    fn draw_button(&self, renderer: &mut Renderer, rect: Rect, label: &str, primary: bool) {
        let color = if primary {
            self.style.primary_button_color
        } else {
            self.style.secondary_button_color
        };
        renderer.draw_rounded_rect(
            rect,
            CornerRadii::same(self.style.button_height * 0.5),
            Some(color),
            Some(StrokeStyle::new(
                self.style.button_border_color,
                self.style.button_border_width,
            )),
        );
        let text_size = estimate_text_size(label, self.style.button_font_size);
        let origin = Vec2::new(
            rect.min.x + (rect.width() - text_size.x) * 0.5,
            rect.min.y + (rect.height() - text_size.y) * 0.5,
        );
        renderer.draw_text(
            origin,
            label,
            if primary {
                self.style.primary_button_text_color
            } else {
                self.style.secondary_button_text_color
            },
            self.style.button_font_size,
            None,
        );
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PopconfirmStyle {
    pub size: Vec2,
    pub padding: Vec2,
    pub background_color: Color32,
    pub text_color: Color32,
    pub font_size: f32,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub corner_radii: CornerRadii,
    pub shadow: Option<crate::frame::Shadow>,
    pub button_width: f32,
    pub button_height: f32,
    pub button_spacing: f32,
    pub button_font_size: f32,
    pub primary_button_color: Color32,
    pub primary_button_text_color: Color32,
    pub secondary_button_color: Color32,
    pub secondary_button_text_color: Color32,
    pub button_border_color: Color32,
    pub button_border_width: f32,
}

impl Default for PopconfirmStyle {
    fn default() -> Self {
        Self {
            size: Vec2::new(260.0, 160.0),
            padding: Vec2::new(18.0, 18.0),
            background_color: Color32::from_rgb(40, 42, 54),
            text_color: Color32::from_rgb(220, 224, 235),
            font_size: 16.0,
            border_color: Some(Color32::from_rgba_unmultiplied(255, 255, 255, 40)),
            border_width: 1.0,
            corner_radii: CornerRadii::same(12.0),
            shadow: Some(crate::frame::Shadow {
                offset: Vec2::new(0.0, 8.0),
                spread: 0.0,
                blur: 24.0,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 140),
            }),
            button_width: 96.0,
            button_height: 32.0,
            button_spacing: 12.0,
            button_font_size: 15.0,
            primary_button_color: Color32::from_rgb(64, 126, 255),
            primary_button_text_color: Color32::from_rgb(236, 240, 255),
            secondary_button_color: Color32::from_rgb(58, 60, 72),
            secondary_button_text_color: Color32::from_rgb(220, 224, 235),
            button_border_color: Color32::from_rgba_unmultiplied(255, 255, 255, 35),
            button_border_width: 1.0,
        }
    }
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}
