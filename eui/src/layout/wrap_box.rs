use math::{Rect, Vec2};
use uuid::Uuid;

use crate::{
    layout::container::{draw_container_background, ContainerStyle},
    renderer::Renderer,
    widgets::widget::{Widget, WidgetId, WidgetRef},
};

pub struct WrapBox {
    id: WidgetId,
    children: Vec<WidgetRef>,
    style: ContainerStyle,
    padding: Vec2,
    spacing: Vec2,
    bounds: Rect,
    dirty: bool,
}

impl WrapBox {
    pub fn new(style: ContainerStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            children: Vec::new(),
            style,
            padding: Vec2::splat(12.0),
            spacing: Vec2::new(8.0, 8.0),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
        }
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

    pub fn children(&self) -> &[WidgetRef] {
        &self.children
    }

    pub fn children_mut(&mut self) -> &mut Vec<WidgetRef> {
        &mut self.children
    }

    pub fn style(&self) -> &ContainerStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut ContainerStyle {
        self.dirty = true;
        &mut self.style
    }

    pub fn padding(&self) -> Vec2 {
        self.padding
    }

    pub fn set_padding(&mut self, padding: Vec2) {
        if (self.padding.x - padding.x).abs() > f32::EPSILON
            || (self.padding.y - padding.y).abs() > f32::EPSILON
        {
            self.padding = padding;
            self.dirty = true;
        }
    }

    pub fn spacing(&self) -> Vec2 {
        self.spacing
    }

    pub fn set_spacing(&mut self, spacing: Vec2) {
        if (self.spacing.x - spacing.x).abs() > f32::EPSILON
            || (self.spacing.y - spacing.y).abs() > f32::EPSILON
        {
            self.spacing = spacing;
            self.dirty = true;
        }
    }

    pub fn child_mut(&mut self, id: WidgetId) -> Option<&mut dyn Widget> {
        self.children
            .iter_mut()
            .find(|child| child.id() == id)
            .map(|child| child.as_mut())
    }
}

impl Default for WrapBox {
    fn default() -> Self {
        Self::new(ContainerStyle::default())
    }
}

impl Widget for WrapBox {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        if self.children.is_empty() {
            return Vec2::new(self.padding.x * 2.0, self.padding.y * 2.0);
        }

        let mut row_width: f32 = 0.0;
        let mut row_height: f32 = 0.0;

        for (index, child) in self.children.iter().enumerate() {
            let pref = child.preferred_size();
            if index > 0 {
                row_width += self.spacing.x;
            }
            row_width += pref.x;
            row_height = row_height.max(pref.y);
        }

        Vec2::new(
            row_width + self.padding.x * 2.0,
            row_height + self.padding.y * 2.0,
        )
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let content_origin = Vec2::new(origin.x + self.padding.x, origin.y + self.padding.y);
        let max_line_width = (max_size.x - self.padding.x * 2.0).max(0.0);
        let mut cursor = content_origin;
        let mut line_height: f32 = 0.0;
        let mut max_x = content_origin.x;
        let mut max_y = content_origin.y;

        for child in self.children.iter_mut() {
            let pref = child.preferred_size();
            let line_limit = if max_line_width > 0.0 {
                max_line_width
            } else {
                pref.x
            };
            if cursor.x > content_origin.x && cursor.x + pref.x > content_origin.x + line_limit {
                cursor.x = content_origin.x;
                cursor.y += line_height + self.spacing.y;
                line_height = 0.0;
            }

            let child_width = pref.x.min(line_limit);
            let child_height = pref.y;
            child.layout(cursor, Vec2::new(child_width, child_height));
            let bounds = child.bounds();
            cursor.x = bounds.max.x + self.spacing.x;
            line_height = line_height.max(bounds.height());
            max_x = max_x.max(bounds.max.x);
            max_y = max_y.max(bounds.max.y);
        }

        let width = (max_x - content_origin.x + self.padding.x).clamp(0.0, max_size.x);
        let height = (max_y - content_origin.y + self.padding.y).clamp(0.0, max_size.y);
        self.bounds = Rect::from_min_max(
            origin,
            Vec2::new(origin.x + width, origin.y + height),
        );
        self.dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if self.style.background.is_some()
            || self.style.border_color.is_some()
            || self.style.shadow.is_some()
        {
            draw_container_background(renderer, self.bounds, &self.style);
        }

        for child in &self.children {
            child.render(renderer);
        }
    }

    fn is_dirty(&self) -> bool {
        if self.dirty {
            return true;
        }
        self.children.iter().any(|child| child.is_dirty())
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        for child in &mut self.children {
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
