//! 按行列放置子节点的网格布局。
//!
//! 行列数量由子节点声明的最大 `row`/`column` 推导，适合属性面板等二维排列。

use std::slice::{Iter, IterMut};

use math::{Rect, Vec2};
use uuid::Uuid;

use crate::{
    layout::metrics,
    renderer::Renderer,
    widgets::widget::{LayoutConstraints, LayoutParticipation, Widget, WidgetId, WidgetRef},
};

pub struct GridChild {
    widget: WidgetRef,
    row: usize,
    column: usize,
}

pub struct GridChildren<'a> {
    iter: Iter<'a, GridChild>,
}

impl<'a> Iterator for GridChildren<'a> {
    type Item = &'a WidgetRef;

    fn next(&mut self) -> Option<Self::Item> {
        self.iter.next().map(|child| &child.widget)
    }
}

impl<'a> DoubleEndedIterator for GridChildren<'a> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.iter.next_back().map(|child| &child.widget)
    }
}

pub struct GridChildrenMut<'a> {
    iter: IterMut<'a, GridChild>,
}

impl<'a> Iterator for GridChildrenMut<'a> {
    type Item = &'a mut WidgetRef;

    fn next(&mut self) -> Option<Self::Item> {
        self.iter.next().map(|child| &mut child.widget)
    }
}

impl<'a> DoubleEndedIterator for GridChildrenMut<'a> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.iter.next_back().map(|child| &mut child.widget)
    }
}

/// 根据子节点行列坐标计算尺寸并放置子节点的容器。
pub struct GridPanel {
    id: WidgetId,
    children: Vec<GridChild>,
    padding: Vec2,
    spacing: Vec2,
    bounds: Rect,
    dirty: bool,
}

impl GridPanel {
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
        self.children.push(GridChild {
            widget: Box::new(widget),
            row,
            column,
        });
        self.dirty = true;
        id
    }

    pub fn add_child_box(&mut self, widget: WidgetRef, row: usize, column: usize) -> WidgetId {
        let id = widget.id();
        self.children.push(GridChild {
            widget,
            row,
            column,
        });
        self.dirty = true;
        id
    }

    pub fn children(&self) -> GridChildren<'_> {
        GridChildren {
            iter: self.children.iter(),
        }
    }

    pub fn children_mut(&mut self) -> GridChildrenMut<'_> {
        self.dirty = true;
        GridChildrenMut {
            iter: self.children.iter_mut(),
        }
    }

    pub fn child_mut(&mut self, id: WidgetId) -> Option<&mut dyn Widget> {
        self.dirty = true;
        self.children
            .iter_mut()
            .find(|child| child.widget.id() == id)
            .map(|child| child.widget.as_mut())
    }

    pub fn remove_child(&mut self, id: WidgetId) -> Option<WidgetRef> {
        let index = self
            .children
            .iter()
            .position(|child| child.widget.id() == id)?;
        self.dirty = true;
        Some(self.children.remove(index).widget)
    }

    pub fn clear(&mut self) {
        if !self.children.is_empty() {
            self.children.clear();
            self.dirty = true;
        }
    }

    pub fn set_padding(&mut self, padding: Vec2) {
        let padding = metrics::size(padding);
        if (self.padding.x - padding.x).abs() > f32::EPSILON
            || (self.padding.y - padding.y).abs() > f32::EPSILON
        {
            self.padding = padding;
            self.dirty = true;
        }
    }

    pub fn set_spacing(&mut self, spacing: Vec2) {
        let spacing = metrics::size(spacing);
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
        let mut count = 0usize;
        for child in &self.children {
            if !child.widget.visibility().participates_in_layout()
                || child.widget.layout_participation() == LayoutParticipation::Overlay
            {
                continue;
            }
            max_row = max_row.max(child.row);
            max_col = max_col.max(child.column);
            count += 1;
        }
        if count == 0 {
            (0, 0)
        } else {
            (max_row + 1, max_col + 1)
        }
    }
}

impl Default for GridPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for GridPanel {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.measure(LayoutConstraints::loose(Vec2::splat(f32::INFINITY)))
    }

    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        let (rows, columns) = self.row_column_count();
        if rows == 0 || columns == 0 {
            return constraints.constrain(Vec2::new(self.padding.x * 2.0, self.padding.y * 2.0));
        }
        let content = constraints.deflate(self.padding);

        let mut column_widths = vec![0.0_f32; columns];
        let mut row_heights = vec![0.0_f32; rows];

        for child in &self.children {
            if !child.widget.visibility().participates_in_layout()
                || child.widget.layout_participation() == LayoutParticipation::Overlay
            {
                continue;
            }
            let pref = child.widget.measure(LayoutConstraints::loose(content.max));
            column_widths[child.column] = column_widths[child.column].max(pref.x);
            row_heights[child.row] = row_heights[child.row].max(pref.y);
        }

        let width: f32 = column_widths.iter().sum::<f32>()
            + self.spacing.x * (columns.saturating_sub(1) as f32)
            + self.padding.x * 2.0;
        let height: f32 = row_heights.iter().sum::<f32>()
            + self.spacing.y * (rows.saturating_sub(1) as f32)
            + self.padding.y * 2.0;
        constraints.constrain(Vec2::new(width, height))
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let max_size = metrics::size(max_size);
        let (rows, columns) = self.row_column_count();
        let content_origin = Vec2::new(origin.x + self.padding.x, origin.y + self.padding.y);
        let content_size = Vec2::new(
            (max_size.x - self.padding.x * 2.0).max(0.0),
            (max_size.y - self.padding.y * 2.0).max(0.0),
        );

        let mut column_widths = vec![0.0_f32; columns.max(1)];
        let mut row_heights = vec![0.0_f32; rows.max(1)];

        for child in &self.children {
            if !child.widget.visibility().participates_in_layout()
                || child.widget.layout_participation() == LayoutParticipation::Overlay
            {
                continue;
            }
            let pref = child.widget.measure(LayoutConstraints::loose(content_size));
            if !column_widths.is_empty() {
                column_widths[child.column] = column_widths[child.column].max(pref.x);
            }
            if !row_heights.is_empty() {
                row_heights[child.row] = row_heights[child.row].max(pref.y);
            }
        }

        let horizontal_gaps = columns.saturating_sub(1) as f32;
        let vertical_gaps = rows.saturating_sub(1) as f32;
        let effective_spacing_x = if horizontal_gaps > 0.0 {
            self.spacing.x.min(content_size.x / horizontal_gaps)
        } else {
            0.0
        };
        let effective_spacing_y = if vertical_gaps > 0.0 {
            self.spacing.y.min(content_size.y / vertical_gaps)
        } else {
            0.0
        };
        let horizontal_spacing = effective_spacing_x * horizontal_gaps;
        let vertical_spacing = effective_spacing_y * vertical_gaps;
        let total_pref_width: f32 = column_widths.iter().sum();
        let total_pref_height: f32 = row_heights.iter().sum();
        let available_track_width = (content_size.x - horizontal_spacing).max(0.0);
        let available_track_height = (content_size.y - vertical_spacing).max(0.0);

        let width_scale = if total_pref_width > available_track_width && total_pref_width > 0.0 {
            available_track_width / total_pref_width
        } else {
            1.0
        };
        let height_scale = if total_pref_height > available_track_height && total_pref_height > 0.0
        {
            available_track_height / total_pref_height
        } else {
            1.0
        };

        for width in &mut column_widths {
            *width *= width_scale;
        }
        for height in &mut row_heights {
            *height *= height_scale;
        }

        let mut column_offsets = Vec::with_capacity(columns);
        let mut acc = 0.0;
        for (index, width) in column_widths.iter().enumerate() {
            if index > 0 {
                acc += effective_spacing_x;
            }
            column_offsets.push(acc);
            acc += *width;
        }

        let mut row_offsets = Vec::with_capacity(rows);
        let mut acc_y = 0.0;
        for (index, height) in row_heights.iter().enumerate() {
            if index > 0 {
                acc_y += effective_spacing_y;
            }
            row_offsets.push(acc_y);
            acc_y += *height;
        }

        let mut max_x = content_origin.x;
        let mut max_y = content_origin.y;

        for child in &mut self.children {
            if !child.widget.visibility().participates_in_layout() {
                continue;
            }
            if child.widget.layout_participation() == LayoutParticipation::Overlay {
                child
                    .widget
                    .arrange(Rect::from_min_max(origin, origin + max_size));
                continue;
            }
            if columns == 0 || rows == 0 {
                continue;
            }
            let offset_x = column_offsets[child.column];
            let offset_y = row_offsets[child.row];
            let size = Vec2::new(column_widths[child.column], row_heights[child.row]);
            let position = Vec2::new(content_origin.x + offset_x, content_origin.y + offset_y);
            child
                .widget
                .arrange(Rect::from_min_max(position, position + size));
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
        for child in self.children.iter().filter(|child| {
            child.widget.visibility().is_visible()
                && child.widget.layout_participation() == LayoutParticipation::Flow
        }) {
            renderer.render_widget(child.widget.as_ref());
        }
        for child in self.children.iter().filter(|child| {
            child.widget.visibility().is_visible()
                && child.widget.layout_participation() == LayoutParticipation::Overlay
        }) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::Label;

    #[test]
    fn spacing_larger_than_the_viewport_never_creates_negative_cells() {
        let mut grid = GridPanel::new();
        grid.set_padding(Vec2::ZERO);
        grid.set_spacing(Vec2::splat(100.0));
        grid.add_child(Label::new("A"), 0, 0);
        grid.add_child(Label::new("B"), 0, 1);
        grid.layout(Vec2::ZERO, Vec2::new(40.0, 30.0));

        for child in &grid.children {
            assert!(child.widget.bounds().width() >= 0.0);
            assert!(child.widget.bounds().height() >= 0.0);
        }
    }
}
