use math::{Rect, Vec2};
use uuid::Uuid;

use crate::{
    frame::{Frame, FrameRenderMode},
    renderer::{Renderer, StrokeStyle},
    widgets::widget::{Widget, WidgetId, WidgetRef},
};

/// A decorator widget that wraps arbitrary content with a [`Frame`].
///
/// The container delegates layout to the child while expanding the
/// allocated rect to account for the frame margins and rendering the
/// configured fill, stroke, and shadow.
pub struct FrameContainer {
    id: WidgetId,
    frame: Frame,
    content: WidgetRef,
    bounds: Rect,
    content_rect: Rect,
    dirty: bool,
}

impl FrameContainer {
    /// Construct a new frame container around the provided widget.
    pub fn new(frame: Frame, content: WidgetRef) -> Self {
        Self {
            id: Uuid::new_v4(),
            frame,
            content,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            content_rect: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
        }
    }

    /// Access the underlying frame configuration.
    pub fn frame(&self) -> &Frame {
        &self.frame
    }

    /// Mutate the frame configuration.
    pub fn frame_mut(&mut self) -> &mut Frame {
        self.dirty = true;
        &mut self.frame
    }

    /// Immutable access to the child widget.
    pub fn content(&self) -> &WidgetRef {
        &self.content
    }

    /// Mutable access to the child widget.
    pub fn content_mut(&mut self) -> &mut WidgetRef {
        &mut self.content
    }

    /// Replace the wrapped widget.
    pub fn set_content(&mut self, content: WidgetRef) {
        self.content = content;
        self.dirty = true;
    }

    fn total_margin_size(&self) -> Vec2 {
        let margin = self.frame.total_margin();
        Vec2::new(margin.horizontal(), margin.vertical())
    }
}

impl Widget for FrameContainer {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        let content = self.content.preferred_size();
        let margin = self.total_margin_size();
        Vec2::new(content.x + margin.x, content.y + margin.y)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let new_bounds = Rect::from_min_max(
            origin,
            Vec2::new(origin.x + max_size.x, origin.y + max_size.y),
        );

        if self.bounds.min != new_bounds.min || self.bounds.max != new_bounds.max {
            self.bounds = new_bounds;
            self.dirty = true;
        }

        let content_rect = self.frame.content_rect_from_outer(new_bounds);
        let size = Vec2::new(
            (content_rect.width()).max(0.0),
            (content_rect.height()).max(0.0),
        );
        self.content.layout(content_rect.min, size);
        if self.content_rect.min != content_rect.min || self.content_rect.max != content_rect.max {
            self.content_rect = content_rect;
            self.dirty = true;
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        match self.frame.render_mode() {
            FrameRenderMode::Solid => {
                let fill_rect = self.frame.fill_rect(self.content_rect);
                let stroke = self
                    .frame
                    .stroke()
                    .filter(|stroke| stroke.width > f32::EPSILON);
                let stroke = stroke.map(|stroke| StrokeStyle::new(stroke.color, stroke.width));
                let shadow = self.frame.shadow();
                let shadow = if shadow.color.a() > 0
                    && (shadow.blur > 0.0
                        || shadow.spread.abs() > f32::EPSILON
                        || shadow.offset.length_squared() > f32::EPSILON)
                {
                    Some(shadow)
                } else {
                    None
                };

                if self.frame.fill().is_some() || stroke.is_some() || shadow.is_some() {
                    renderer.draw_rounded_rect_with_shadow(
                        fill_rect,
                        self.frame.rounding(),
                        self.frame.fill(),
                        stroke,
                        shadow,
                    );
                }
            }
            FrameRenderMode::NineSlice(slice) => {
                let fill_rect = self.frame.fill_rect(self.content_rect);
                renderer.draw_frame_nine_slice(fill_rect, slice);
            }
        }

        self.content.render(renderer);
    }

    fn is_dirty(&self) -> bool {
        if self.dirty {
            return true;
        }
        self.content.is_dirty()
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.content.mark_clean();
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}
