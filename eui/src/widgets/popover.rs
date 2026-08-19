//! 附着在目标控件附近的临时浮层。

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    UiAction, UiActionKind,
    widget::{
        SemanticsRole, Widget, WidgetId, WidgetInteraction, WidgetSemantics, WidgetUpdate,
        WidgetVisibility,
    },
};
use crate::{
    motion::MotionTheme,
    renderer::{Renderer, StrokeStyle},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PopoverEvent {
    #[default]
    None,
    Opened,
    Closed,
}

#[derive(Clone, Debug)]
pub struct Popover {
    id: WidgetId,
    bounds: Rect,
    style: PopoverStyle,
    content: String,
    text_origin: Vec2,
    visible: bool,
    dirty: bool,
}

impl Popover {
    pub fn new(content: impl Into<String>) -> Self {
        Self::with_style(content, PopoverStyle::default())
    }

    pub fn with_style(content: impl Into<String>, style: PopoverStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            style,
            content: content.into(),
            text_origin: Vec2::ZERO,
            visible: false,
            dirty: true,
        }
    }

    pub fn set_visible(&mut self, visible: bool) -> PopoverEvent {
        if self.visible != visible {
            self.visible = visible;
            self.dirty = true;
            if visible {
                PopoverEvent::Opened
            } else {
                PopoverEvent::Closed
            }
        } else {
            PopoverEvent::None
        }
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn set_content(&mut self, content: impl Into<String>) {
        let content = content.into();
        if self.content != content {
            self.content = content;
            self.update_text_origin();
            self.dirty = true;
        }
    }

    pub fn style(&self) -> &PopoverStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut PopoverStyle {
        self.dirty = true;
        &mut self.style
    }

    fn update_text_origin(&mut self) {
        let body = self.body_rect();
        let origin = Vec2::new(
            body.min.x + self.style.padding.x,
            body.min.y + self.style.padding.y,
        );
        if (self.text_origin - origin).length_squared() > f32::EPSILON {
            self.text_origin = origin;
            self.dirty = true;
        }
    }

    fn effective_arrow_size(&self) -> Vec2 {
        let width = self
            .style
            .arrow_size
            .x
            .max(0.0)
            .min((self.bounds.max.x - self.bounds.min.x).max(0.0));
        let height = self
            .style
            .arrow_size
            .y
            .max(0.0)
            .min((self.bounds.max.y - self.bounds.min.y).max(0.0));
        Vec2::new(width, height)
    }

    fn body_rect(&self) -> Rect {
        let arrow_height = self.effective_arrow_size().y;
        Rect::from_min_max(
            self.bounds.min,
            Vec2::new(self.bounds.max.x, self.bounds.max.y - arrow_height),
        )
    }

    fn content_max_width(&self) -> f32 {
        let body = self.body_rect();
        (body.width() - self.style.padding.x * 2.0).max(0.0)
    }

    pub fn contains_point(&self, point: Vec2) -> bool {
        let body = self.body_rect();
        if rect_contains(body, point) {
            return true;
        }

        let arrow = self.effective_arrow_size();
        if arrow.x <= 0.0 || arrow.y <= 0.0 {
            return false;
        }

        if point.y < body.max.y || point.y > body.max.y + arrow.y {
            return false;
        }

        let dy = point.y - body.max.y;
        if dy < 0.0 || dy > arrow.y {
            return false;
        }

        let center_x = (body.min.x + body.max.x) * 0.5;
        let half_width = arrow.x * 0.5;
        let allowance = half_width * (1.0 - dy / arrow.y);
        (point.x - center_x).abs() <= allowance
    }

    pub fn update_interaction(&mut self, interaction: WidgetInteraction) -> PopoverEvent {
        if !self.visible {
            return PopoverEvent::None;
        }

        if let Some(pointer) = interaction.pointer {
            let inside = self.contains_point(pointer.position);
            if pointer.pressed && !inside {
                self.visible = false;
                self.dirty = true;
                return PopoverEvent::Closed;
            }
        }

        PopoverEvent::None
    }
}

impl Widget for Popover {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::Dialog).with_label(self.content.clone())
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
        let kind = match Popover::update_interaction(self, interaction) {
            PopoverEvent::None => return WidgetUpdate::default(),
            PopoverEvent::Opened => UiActionKind::Opened,
            PopoverEvent::Closed => UiActionKind::Closed,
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
        self.update_text_origin();
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if !self.visible {
            return;
        }

        let arrow = self.effective_arrow_size();
        let body = self.body_rect();

        let border = self
            .style
            .border_color
            .map(|color| StrokeStyle::new(color, self.style.border_width));

        renderer.draw_rounded_rect_with_shadow(
            body,
            self.style.corner_radii,
            Some(self.style.background_color),
            border,
            self.style.shadow,
        );

        if arrow.x > 0.0 && arrow.y > 0.0 {
            let center_x = (body.min.x + body.max.x) * 0.5;
            let base_y = body.max.y;
            let half_width = arrow.x * 0.5;
            let points = [
                Vec2::new(center_x - half_width, base_y),
                Vec2::new(center_x, base_y + arrow.y),
                Vec2::new(center_x + half_width, base_y),
            ];

            renderer.draw_polygon_with_shadow(
                &points,
                Some(self.style.background_color),
                border,
                self.style.shadow,
            );
        }

        renderer.draw_text(
            self.text_origin,
            &self.content,
            self.style.text_color,
            self.style.font_size,
            Some(self.content_max_width()),
        );
    }

    fn overlay_descriptor(&self) -> Option<super::overlay::OverlayDescriptor> {
        self.visible.then_some(super::overlay::OverlayDescriptor {
            kind: super::overlay::OverlayKind::Popover,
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
        (self.set_visible(false) == PopoverEvent::Closed).then(|| {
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

#[derive(Clone, Copy, Debug)]
pub struct PopoverStyle {
    pub size: Vec2,
    pub padding: Vec2,
    pub background_color: Color32,
    pub text_color: Color32,
    pub font_size: f32,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub corner_radii: CornerRadii,
    pub shadow: Option<crate::frame::Shadow>,
    pub arrow_size: Vec2,
}

impl Default for PopoverStyle {
    fn default() -> Self {
        Self {
            size: Vec2::new(220.0, 148.0),
            padding: Vec2::new(16.0, 16.0),
            background_color: Color32::from_rgb(255, 255, 255),
            text_color: Color32::from_rgb(31, 31, 31),
            font_size: 14.0,
            border_color: Some(Color32::from_rgb(240, 240, 240)),
            border_width: 1.0,
            corner_radii: CornerRadii::same(8.0),
            shadow: Some(crate::frame::Shadow {
                offset: Vec2::new(0.0, 8.0),
                spread: 0.0,
                blur: 24.0,
                color: Color32::from_rgba_unmultiplied(15, 23, 42, 36),
            }),
            arrow_size: Vec2::new(18.0, 10.0),
        }
    }
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}
