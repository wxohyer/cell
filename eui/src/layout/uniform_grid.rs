//! 等尺寸网格布局，适合素材卡片、图标面板等重复单元。

use std::slice::{Iter, IterMut};

use math::{Rect, Vec2};
use uuid::Uuid;

use crate::{
    renderer::Renderer,
    widgets::widget::{LayoutConstraints, Widget, WidgetId, WidgetRef},
};

pub struct UniformGridChild {
    widget: WidgetRef,
    row: usize,
    column: usize,
}

pub struct UniformGridChildren<'a> {
    iter: Iter<'a, UniformGridChild>,
}

impl<'a> Iterator for UniformGridChildren<'a> {
    type Item = &'a WidgetRef;

    fn next(&mut self) -> Option<Self::Item> {
        self.iter.next().map(|child| &child.widget)
    }
}

impl<'a> DoubleEndedIterator for UniformGridChildren<'a> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.iter.next_back().map(|child| &child.widget)
    }
}

pub struct UniformGridChildrenMut<'a> {
    iter: IterMut<'a, UniformGridChild>,
}

impl<'a> Iterator for UniformGridChildrenMut<'a> {
    type Item = &'a mut WidgetRef;

    fn next(&mut self) -> Option<Self::Item> {
        self.iter.next().map(|child| &mut child.widget)
    }
}

impl<'a> DoubleEndedIterator for UniformGridChildrenMut<'a> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.iter.next_back().map(|child| &mut child.widget)
    }
}

/// 每个单元尺寸一致的网格容器。
pub struct UniformGridPanel {
    id: WidgetId,
    children: Vec<UniformGridChild>,
    padding: Vec2,
    spacing: Vec2,
    bounds: Rect,
    dirty: bool,
}

impl UniformGridPanel {
    pub fn new() -> Self {
        Self {
            id: Uuid::new_v4(),
            children: Vec::new(),
            padding: Vec2::splat(12.0),
            spacing: Vec2::new(12.0, 12.0),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
        }
    }

    pub fn add_child<W: Widget + 'static>(
        &mut self,
        widget: W,
        row: usize,
        column: usize,
    ) -> WidgetId {
        let id = widget.id();
        self.children.push(UniformGridChild {
            widget: Box::new(widget),
            row,
            column,
        });
        self.dirty = true;
        id
    }

    pub fn add_child_box(&mut self, widget: WidgetRef, row: usize, column: usize) -> WidgetId {
        let id = widget.id();
        self.children.push(UniformGridChild {
            widget,
            row,
            column,
        });
        self.dirty = true;
        id
    }

    pub fn children(&self) -> UniformGridChildren<'_> {
        UniformGridChildren {
            iter: self.children.iter(),
        }
    }

    pub fn children_mut(&mut self) -> UniformGridChildrenMut<'_> {
        UniformGridChildrenMut {
            iter: self.children.iter_mut(),
        }
    }

    pub fn child_mut(&mut self, id: WidgetId) -> Option<&mut dyn Widget> {
        self.children
            .iter_mut()
            .find(|child| child.widget.id() == id)
            .map(|child| child.widget.as_mut())
    }

    pub fn set_padding(&mut self, padding: Vec2) {
        if (self.padding.x - padding.x).abs() > f32::EPSILON
            || (self.padding.y - padding.y).abs() > f32::EPSILON
        {
            self.padding = padding;
            self.dirty = true;
        }
    }

    pub fn set_spacing(&mut self, spacing: Vec2) {
        if (self.spacing.x - spacing.x).abs() > f32::EPSILON
            || (self.spacing.y - spacing.y).abs() > f32::EPSILON
        {
            self.spacing = spacing;
            self.dirty = true;
        }
    }

    fn row_column_count(&self) -> (usize, usize) {
        let mut max_row = 0usize;
        let mut max_col = 0usize;
        for child in &self.children {
            max_row = max_row.max(child.row);
            max_col = max_col.max(child.column);
        }
        if self.children.is_empty() {
            (0, 0)
        } else {
            (max_row + 1, max_col + 1)
        }
    }
}

impl Default for UniformGridPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for UniformGridPanel {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        let (rows, columns) = self.row_column_count();
        if rows == 0 || columns == 0 {
            return Vec2::new(self.padding.x * 2.0, self.padding.y * 2.0);
        }

        let mut cell = Vec2::ZERO;
        for child in &self.children {
            let pref = child.widget.preferred_size();
            cell.x = cell.x.max(pref.x);
            cell.y = cell.y.max(pref.y);
        }

        let width = cell.x * columns as f32
            + self.spacing.x * (columns.saturating_sub(1) as f32)
            + self.padding.x * 2.0;
        let height = cell.y * rows as f32
            + self.spacing.y * (rows.saturating_sub(1) as f32)
            + self.padding.y * 2.0;
        Vec2::new(width, height)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let (rows, columns) = self.row_column_count();
        let content_origin = Vec2::new(origin.x + self.padding.x, origin.y + self.padding.y);
        let content_size = Vec2::new(
            (max_size.x - self.padding.x * 2.0).max(0.0),
            (max_size.y - self.padding.y * 2.0).max(0.0),
        );

        let mut cell = Vec2::ZERO;
        for child in &self.children {
            let pref = child.widget.measure(LayoutConstraints::loose(content_size));
            cell.x = cell.x.max(pref.x);
            cell.y = cell.y.max(pref.y);
        }

        if columns > 0 {
            cell.x = cell.x.min(
                (content_size.x - self.spacing.x * (columns.saturating_sub(1) as f32))
                    / columns.max(1) as f32,
            );
        }
        if rows > 0 {
            cell.y = cell.y.min(
                (content_size.y - self.spacing.y * (rows.saturating_sub(1) as f32))
                    / rows.max(1) as f32,
            );
        }

        let mut max_x = content_origin.x;
        let mut max_y = content_origin.y;

        for child in &mut self.children {
            let offset_x = child.column as f32 * (cell.x + self.spacing.x);
            let offset_y = child.row as f32 * (cell.y + self.spacing.y);
            let position = Vec2::new(content_origin.x + offset_x, content_origin.y + offset_y);
            child
                .widget
                .arrange(Rect::from_min_max(position, position + cell));
            let bounds = child.widget.bounds();
            max_x = max_x.max(bounds.max.x);
            max_y = max_y.max(bounds.max.y);
        }

        let used_width = if columns == 0 {
            0.0
        } else {
            (max_x - content_origin.x).max(0.0)
        };
        let used_height = if rows == 0 {
            0.0
        } else {
            (max_y - content_origin.y).max(0.0)
        };
        let width = (used_width + self.padding.x * 2.0).clamp(0.0, max_size.x);
        let height = (used_height + self.padding.y * 2.0).clamp(0.0, max_size.y);
        self.bounds = Rect::from_min_max(origin, Vec2::new(origin.x + width, origin.y + height));
        self.dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        for child in &self.children {
            renderer.render_widget(child.widget.as_ref());
        }
    }

    fn is_dirty(&self) -> bool {
        if self.dirty {
            return true;
        }
        self.children.iter().any(|child| child.widget.is_dirty())
    }

    fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
        if self.dirty {
            crate::widgets::widget::WidgetInvalidation::Layout
        } else {
            crate::widgets::widget::WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        for child in &mut self.children {
            child.widget.mark_clean();
        }
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        for child in &self.children {
            visitor(child.widget.as_ref());
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        for child in &mut self.children {
            visitor(child.widget.as_mut());
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}
