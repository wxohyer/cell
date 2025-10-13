use math::{Rect, Vec2};
use uuid::Uuid;

use crate::{
    layout::container::{ContainerStyle, draw_container_background},
    renderer::Renderer,
    widgets::widget::{Widget, WidgetId, WidgetRef},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Orientation {
    Vertical,
    Horizontal,
}

pub(crate) struct LinearPanel {
    id: WidgetId,
    children: Vec<WidgetRef>,
    style: ContainerStyle,
    padding: Vec2,
    spacing: f32,
    bounds: Rect,
    orientation: Orientation,
    dirty: bool,
}

impl LinearPanel {
    pub(crate) fn new(orientation: Orientation, style: ContainerStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            children: Vec::new(),
            style,
            padding: Vec2::splat(12.0),
            spacing: 8.0,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            orientation,
            dirty: true,
        }
    }

    pub(crate) fn id(&self) -> WidgetId {
        self.id
    }

    pub(crate) fn push<W: Widget + 'static>(&mut self, widget: W) -> WidgetId {
        let id = widget.id();
        self.children.push(Box::new(widget));
        self.dirty = true;
        id
    }

    pub(crate) fn add_child(&mut self, widget: WidgetRef) -> WidgetId {
        let id = widget.id();
        self.children.push(widget);
        self.dirty = true;
        id
    }

    pub(crate) fn children(&self) -> &[WidgetRef] {
        &self.children
    }

    pub(crate) fn children_mut(&mut self) -> &mut Vec<WidgetRef> {
        &mut self.children
    }

    pub(crate) fn child_mut(&mut self, id: WidgetId) -> Option<&mut dyn Widget> {
        self.children
            .iter_mut()
            .find(|child| child.id() == id)
            .map(|child| child.as_mut())
    }

    pub(crate) fn style(&self) -> &ContainerStyle {
        &self.style
    }

    pub(crate) fn style_mut(&mut self) -> &mut ContainerStyle {
        self.dirty = true;
        &mut self.style
    }

    pub(crate) fn padding(&self) -> Vec2 {
        self.padding
    }

    pub(crate) fn set_padding(&mut self, padding: Vec2) {
        if (self.padding.x - padding.x).abs() > f32::EPSILON
            || (self.padding.y - padding.y).abs() > f32::EPSILON
        {
            self.padding = padding;
            self.dirty = true;
        }
    }

    pub(crate) fn spacing(&self) -> f32 {
        self.spacing
    }

    pub(crate) fn set_spacing(&mut self, spacing: f32) {
        if (self.spacing - spacing).abs() > f32::EPSILON {
            self.spacing = spacing;
            self.dirty = true;
        }
    }

    pub(crate) fn preferred_size(&self) -> Vec2 {
        let mut main: f32 = 0.0;
        let mut cross: f32 = 0.0;
        let mut count = 0usize;

        for child in &self.children {
            let pref = child.preferred_size();
            match self.orientation {
                Orientation::Vertical => {
                    main += pref.y;
                    cross = cross.max(pref.x);
                }
                Orientation::Horizontal => {
                    main += pref.x;
                    cross = cross.max(pref.y);
                }
            }
            count += 1;
        }

        if count > 1 {
            main += self.spacing * (count as f32 - 1.0);
        }

        match self.orientation {
            Orientation::Vertical => {
                Vec2::new(cross + self.padding.x * 2.0, main + self.padding.y * 2.0)
            }
            Orientation::Horizontal => {
                Vec2::new(main + self.padding.x * 2.0, cross + self.padding.y * 2.0)
            }
        }
    }

    pub(crate) fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let content_origin = Vec2::new(origin.x + self.padding.x, origin.y + self.padding.y);
        let mut cursor = content_origin;
        let mut last_end = content_origin;
        let mut max_cross: f32 = 0.0;

        let available_cross = match self.orientation {
            Orientation::Vertical => (max_size.x - self.padding.x * 2.0).max(0.0),
            Orientation::Horizontal => (max_size.y - self.padding.y * 2.0).max(0.0),
        };

        for child in self.children.iter_mut() {
            let pref = child.preferred_size();
            let child_origin;
            let child_max;
            match self.orientation {
                Orientation::Vertical => {
                    child_origin = Vec2::new(content_origin.x, cursor.y);
                    child_max = Vec2::new(available_cross, pref.y);
                }
                Orientation::Horizontal => {
                    child_origin = Vec2::new(cursor.x, content_origin.y);
                    child_max = Vec2::new(pref.x, available_cross);
                }
            }

            child.layout(child_origin, child_max);
            let bounds = child.bounds();
            match self.orientation {
                Orientation::Vertical => {
                    cursor.y = bounds.max.y + self.spacing;
                    last_end = Vec2::new(bounds.max.x, bounds.max.y);
                    max_cross = max_cross.max(bounds.width());
                }
                Orientation::Horizontal => {
                    cursor.x = bounds.max.x + self.spacing;
                    last_end = Vec2::new(bounds.max.x, bounds.max.y);
                    max_cross = max_cross.max(bounds.height());
                }
            }
        }

        match self.orientation {
            Orientation::Vertical => {
                let used_main = if self.children.is_empty() {
                    0.0
                } else {
                    last_end.y - content_origin.y
                };
                let width = (max_cross + self.padding.x * 2.0).clamp(0.0, max_size.x);
                let height = (used_main + self.padding.y * 2.0).clamp(0.0, max_size.y);
                self.bounds =
                    Rect::from_min_max(origin, Vec2::new(origin.x + width, origin.y + height));
            }
            Orientation::Horizontal => {
                let used_main = if self.children.is_empty() {
                    0.0
                } else {
                    last_end.x - content_origin.x
                };
                let width = (used_main + self.padding.x * 2.0).clamp(0.0, max_size.x);
                let height = (max_cross + self.padding.y * 2.0).clamp(0.0, max_size.y);
                self.bounds =
                    Rect::from_min_max(origin, Vec2::new(origin.x + width, origin.y + height));
            }
        }

        self.dirty = false;
    }

    pub(crate) fn bounds(&self) -> Rect {
        self.bounds
    }

    pub(crate) fn render(&self, renderer: &mut Renderer) {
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

    pub(crate) fn is_dirty(&self) -> bool {
        if self.dirty {
            return true;
        }
        self.children.iter().any(|child| child.is_dirty())
    }

    pub(crate) fn mark_clean(&mut self) {
        self.dirty = false;
        for child in &mut self.children {
            child.mark_clean();
        }
    }
}
