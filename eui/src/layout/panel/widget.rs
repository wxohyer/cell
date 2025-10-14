use math::{Rect, Vec2};
use uuid::Uuid;

use crate::widgets::widget::{Widget, WidgetId, WidgetRef};

/// Vertical stacking container responsible purely for layout.
///
/// The panel computes child positions and sizes but leaves any visual
/// decoration to higher level widgets such as [`FrameContainer`].
pub struct Panel {
    id: WidgetId,
    children: Vec<WidgetRef>,
    overlays: Vec<WidgetRef>,
    padding: Vec2,
    spacing: f32,
    bounds: Rect,
    content_bounds: Rect,
    dirty: bool,
}

impl Panel {
    /// Create a new layout-only panel with default padding and spacing.
    pub fn new() -> Self {
        Self {
            id: Uuid::new_v4(),
            children: Vec::new(),
            overlays: Vec::new(),
            padding: Vec2::splat(12.0),
            spacing: 8.0,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            content_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
        }
    }

    pub fn id(&self) -> WidgetId {
        self.id
    }

    pub fn push<W: Widget + 'static>(&mut self, widget: W) -> WidgetId {
        let id = widget.id();
        self.children.push(Box::new(widget));
        self.dirty = true;
        id
    }

    pub fn add_child(&mut self, widget: WidgetRef) -> WidgetId {
        let id = widget.id();
        self.children.push(widget);
        self.dirty = true;
        id
    }

    pub fn push_overlay<W: Widget + 'static>(&mut self, widget: W) -> WidgetId {
        let id = widget.id();
        self.overlays.push(Box::new(widget));
        self.dirty = true;
        id
    }

    pub fn add_overlay(&mut self, widget: WidgetRef) -> WidgetId {
        let id = widget.id();
        self.overlays.push(widget);
        self.dirty = true;
        id
    }

    pub fn child_mut(&mut self, id: WidgetId) -> Option<&mut dyn Widget> {
        self.children
            .iter_mut()
            .find(|child| child.id() == id)
            .map(|child| child.as_mut())
    }

    pub fn children(&self) -> &[WidgetRef] {
        &self.children
    }

    pub fn children_mut(&mut self) -> &mut Vec<WidgetRef> {
        &mut self.children
    }

    pub fn overlays(&self) -> &[WidgetRef] {
        &self.overlays
    }

    pub fn overlays_mut(&mut self) -> &mut Vec<WidgetRef> {
        &mut self.overlays
    }

    pub fn padding(&self) -> Vec2 {
        self.padding
    }

    pub fn set_padding(&mut self, padding: f32) {
        let new_padding = Vec2::splat(padding.max(0.0));
        if (self.padding.x - new_padding.x).abs() > f32::EPSILON
            || (self.padding.y - new_padding.y).abs() > f32::EPSILON
        {
            self.padding = new_padding;
            self.dirty = true;
        }
    }

    pub fn set_padding_xy(&mut self, padding: Vec2) {
        let new_padding = Vec2::new(padding.x.max(0.0), padding.y.max(0.0));
        if (self.padding.x - new_padding.x).abs() > f32::EPSILON
            || (self.padding.y - new_padding.y).abs() > f32::EPSILON
        {
            self.padding = new_padding;
            self.dirty = true;
        }
    }

    pub fn spacing(&self) -> f32 {
        self.spacing
    }

    pub fn set_spacing(&mut self, spacing: f32) {
        let spacing = spacing.max(0.0);
        if (self.spacing - spacing).abs() > f32::EPSILON {
            self.spacing = spacing;
            self.dirty = true;
        }
    }

    pub fn viewport_rect(&self) -> Rect {
        self.content_bounds
    }

    fn layout_children(&mut self, origin: Vec2, max_size: Vec2) {
        let content_origin = Vec2::new(origin.x + self.padding.x, origin.y + self.padding.y);
        let available_width = (max_size.x - self.padding.x * 2.0).max(0.0);

        let total_children = self.children.len();
        let mut cursor_y = content_origin.y;
        let mut max_x = content_origin.x;
        let mut last_bottom = content_origin.y;

        for (index, child) in self.children.iter_mut().enumerate() {
            let child_widget = child.as_mut();

            let preferred = child_widget.preferred_size();
            let child_width = preferred.x.max(available_width);
            let child_origin = Vec2::new(content_origin.x, cursor_y);
            child_widget.layout(child_origin, Vec2::new(child_width, preferred.y));

            let bounds = child_widget.bounds();
            max_x = max_x.max(bounds.max.x);
            last_bottom = bounds.max.y;
            cursor_y = bounds.max.y;

            if index + 1 < total_children {
                cursor_y += self.spacing;
            }
        }

        let used_height = if total_children == 0 {
            0.0
        } else {
            (last_bottom - content_origin.y).max(0.0)
        };
        let used_width = (max_x - content_origin.x).max(0.0);

        let new_content_bounds = Rect::from_min_max(
            content_origin,
            Vec2::new(
                content_origin.x + used_width,
                content_origin.y + used_height,
            ),
        );

        if self.content_bounds.min != new_content_bounds.min
            || self.content_bounds.max != new_content_bounds.max
        {
            self.content_bounds = new_content_bounds;
            self.dirty = true;
        }

        for overlay in self.overlays.iter_mut() {
            overlay.layout(origin, max_size);
        }
    }
}

impl Default for Panel {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for Panel {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        if self.children.is_empty() {
            return Vec2::new(self.padding.x * 2.0, self.padding.y * 2.0);
        }

        let mut total_height = self.padding.y * 2.0;
        let mut max_width = 0.0f32;

        for child in self.children.iter() {
            let size = child.preferred_size();
            if total_height > self.padding.y * 2.0 {
                total_height += self.spacing;
            }
            total_height += size.y;
            max_width = max_width.max(size.x);
        }

        if self.children.is_empty() {
            Vec2::new(self.padding.x * 2.0, self.padding.y * 2.0)
        } else {
            Vec2::new(max_width + self.padding.x * 2.0, total_height)
        }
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

        self.layout_children(origin, max_size);
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut crate::renderer::Renderer) {
        for child in &self.children {
            child.render(renderer);
        }

        for overlay in &self.overlays {
            overlay.render(renderer);
        }
    }

    fn is_dirty(&self) -> bool {
        if self.dirty {
            return true;
        }
        self.children
            .iter()
            .chain(self.overlays.iter())
            .any(|child| child.is_dirty())
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        for child in self.children.iter_mut().chain(self.overlays.iter_mut()) {
            child.mark_clean();
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}
