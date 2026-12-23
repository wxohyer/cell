//! 等尺寸网格布局，适合素材卡片、图标面板等重复单元。

use crate::widgets::widget::WidgetSurface;
use super::grid::slot_geometry::{desired, resolve, validate_support};
use super::{Insets, LayoutError, LayoutSupport, MeasureInput, OverlaySlot};

use std::{
    collections::BTreeMap,
    slice::{Iter, IterMut},
};

use math::{Rect, Vec2};
use uuid::Uuid;

use crate::{
    layout::metrics,
    renderer::Renderer,
    widgets::widget::{LayoutConstraints, LayoutParticipation, Widget, WidgetId, WidgetRef},
};

/// 均匀网格拥有的子控件及可选父侧 Slot。
pub struct UniformGridChild {
    widget: WidgetRef,
    row: usize,
    column: usize,
    slot: Option<OverlaySlot>,
}

/// 均匀网格子控件的只读双向迭代器。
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

/// 均匀网格子控件的可变双向迭代器，保持容器所有权。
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
    padding_insets: Option<Insets>,
    cell_size: Option<Vec2>,
    arranged_cells: BTreeMap<(usize, usize), Rect>,
    last_error: Option<LayoutError>,
    spacing: Vec2,
    bounds: Rect,
    dirty: bool,
}

impl UniformGridPanel {
    /// 创建空均匀网格，同一轴的单元共享尺寸。
    pub fn new() -> Self {
        Self {
            id: Uuid::new_v4(),
            children: Vec::new(),
            padding: Vec2::splat(12.0),
            padding_insets: None,
            cell_size: None,
            arranged_cells: BTreeMap::new(),
            last_error: None,
            spacing: Vec2::new(12.0, 12.0),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
        }
    }

    /// 添加指定行列的 typed 子控件，保持均匀轨道语义。
    pub fn add_child<W: Widget + 'static>(
        &mut self,
        widget: W,
        row: usize,
        column: usize,
    ) -> WidgetId {
        let id = widget.id();
        if self.children.iter().any(|child| child.widget.id() == id) {
            self.last_error = Some(LayoutError::new("child", "duplicate widget ID"));
            return id;
        }
        self.children.push(UniformGridChild {
            widget: Box::new(widget),
            row,
            column,
            slot: None,
        });
        self.dirty = true;
        id
    }

    /// 接管指定单元中的动态控件并请求重新布局。
    pub fn add_child_box(&mut self, widget: WidgetRef, row: usize, column: usize) -> WidgetId {
        let id = widget.id();
        if self.children.iter().any(|child| child.widget.id() == id) {
            self.last_error = Some(LayoutError::new("child", "duplicate widget ID"));
            return id;
        }
        self.children.push(UniformGridChild {
            widget,
            row,
            column,
            slot: None,
        });
        self.dirty = true;
        id
    }

    /// 让子节点在父容器拥有的网格单元内使用精确布局。
    pub fn add_child_with_slot<W: Widget + 'static>(
        &mut self,
        widget: W,
        row: usize,
        column: usize,
        slot: OverlaySlot,
    ) -> Result<WidgetId, LayoutError> {
        self.add_child_box_with_slot(Box::new(widget), row, column, slot)
    }

    /// 先校验精确布局能力与 Slot，再同时登记控件和行列策略。
    pub fn add_child_box_with_slot(
        &mut self,
        widget: WidgetRef,
        row: usize,
        column: usize,
        slot: OverlaySlot,
    ) -> Result<WidgetId, LayoutError> {
        slot.validate()?;
        validate_support(widget.as_ref(), &slot)?;
        if row > 65535 || column > 65535 {
            return Err(LayoutError::new(
                "cell",
                "row and column must be at most 65535",
            ));
        }
        let id = widget.id();
        if self.children.iter().any(|child| child.widget.id() == id) {
            return Err(LayoutError::new("child", "duplicate widget ID"));
        }
        self.children.push(UniformGridChild {
            widget,
            row,
            column,
            slot: Some(slot),
        });
        self.dirty = true;
        Ok(id)
    }

    pub fn slot(&self, id: WidgetId) -> Option<&OverlaySlot> {
        self.children
            .iter()
            .find(|child| child.widget.id() == id)
            .and_then(|child| child.slot.as_ref())
    }

    /// 验证单元 Slot 后再替换，非法请求保留旧值。
    pub fn set_slot(&mut self, id: WidgetId, slot: OverlaySlot) -> Result<bool, LayoutError> {
        slot.validate()?;
        let Some(child) = self
            .children
            .iter_mut()
            .find(|child| child.widget.id() == id)
        else {
            return Ok(false);
        };
        validate_support(child.widget.as_ref(), &slot)?;
        child.slot = Some(slot);
        self.dirty = true;
        Ok(true)
    }

    pub fn reorder_child(&mut self, id: WidgetId, index: usize) -> bool {
        let Some(previous) = self
            .children
            .iter()
            .position(|child| child.widget.id() == id)
        else {
            return false;
        };
        let child = self.children.remove(previous);
        self.children.insert(index.min(self.children.len()), child);
        self.dirty = true;
        true
    }

    /// 验证并设置四边留白，使下次重新测量/排列。
    pub fn set_padding_insets(&mut self, padding: Insets) -> Result<(), LayoutError> {
        padding.validate()?;
        self.padding_insets = Some(padding);
        self.dirty = true;
        Ok(())
    }

    /// 显式单元尺寸提供百分比基准；None 保留固有轨道尺寸。
    /// 返回显式尺寸网格最近排列的单元分配；固有尺寸单元不能作为百分比基准。
    pub fn cell_rect(&self, row: usize, column: usize) -> Option<Rect> {
        self.cell_size?;
        self.arranged_cells.get(&(row, column)).copied()
    }

    pub fn cell_size(&self) -> Option<Vec2> {
        self.cell_size
    }

    /// 设置可选显式均匀单元尺寸；None 由内容测量推导。
    pub fn set_cell_size(&mut self, size: Option<Vec2>) -> Result<(), LayoutError> {
        if size.is_some_and(|size| {
            !size.x.is_finite() || !size.y.is_finite() || size.x < 0.0 || size.y < 0.0
        }) {
            return Err(LayoutError::new(
                "cell_size",
                "must be finite and nonnegative",
            ));
        }
        self.cell_size = size;
        self.dirty = true;
        Ok(())
    }

    pub fn last_layout_error(&self) -> Option<&LayoutError> {
        self.last_error.as_ref()
    }

    fn insets(&self) -> Insets {
        self.padding_insets.unwrap_or(Insets {
            left: self.padding.x,
            right: self.padding.x,
            top: self.padding.y,
            bottom: self.padding.y,
        })
    }

    fn tracks(&self, max: Vec2) -> Result<(Vec<f32>, Vec<f32>), LayoutError> {
        let (rows, columns) = self.row_column_count();
        let mut widths = vec![self.cell_size.map_or(0.0, |s| s.x); columns];
        let mut heights = vec![self.cell_size.map_or(0.0, |s| s.y); rows];
        for child in &self.children {
            if !child.widget.visibility().participates_in_layout()
                || child.widget.layout_participation() == LayoutParticipation::Overlay
            {
                continue;
            }
            let size = desired(
                child.widget.as_ref(),
                child.slot.as_ref(),
                max,
                self.cell_size,
            )?;
            if self.cell_size.is_none() {
                widths[child.column] = widths[child.column].max(size.x);
                heights[child.row] = heights[child.row].max(size.y);
            }
        }
        if self.cell_size.is_none() {
            let width = widths.iter().copied().fold(0.0_f32, f32::max);
            let height = heights.iter().copied().fold(0.0_f32, f32::max);
            widths.fill(width);
            heights.fill(height);
        }
        Ok((widths, heights))
    }

    /// 验证输入并测量共享单元尺寸，返回父约束内需求，不修改子节点。
    pub fn measure_checked(&self, input: MeasureInput) -> Result<Vec2, LayoutError> {
        input.validate()?;
        let pad = self.insets().total();
        let max = Vec2::new(
            (input.constraints.max.x - pad.x).max(0.0),
            (input.constraints.max.y - pad.y).max(0.0),
        );
        let (widths, heights) = self.tracks(max)?;
        let desired = Vec2::new(
            widths.iter().sum::<f32>() + self.spacing.x * widths.len().saturating_sub(1) as f32,
            heights.iter().sum::<f32>() + self.spacing.y * heights.len().saturating_sub(1) as f32,
        ) + pad;
        Ok(input.constraints.constrain(Vec2::new(
            input.known_outer_size[0].unwrap_or(desired.x),
            input.known_outer_size[1].unwrap_or(desired.y),
        )))
    }

    /// 先计算并校验全部均匀单元和子 Slot，再统一更新几何。
    pub fn arrange_checked(&mut self, rect: Rect) -> Result<(), LayoutError> {
        let content = self.insets().inset_rect(rect)?;
        let (mut widths, mut heights) = self.tracks(content.size())?;
        let mut gaps = self.spacing;
        for (axis, tracks) in [(0, &mut widths), (1, &mut heights)] {
            let count = tracks.len().saturating_sub(1) as f32;
            gaps[axis] = if count > 0.0 {
                gaps[axis].min(content.size()[axis] / count)
            } else {
                0.0
            };
            if self.cell_size.is_none() {
                let total: f32 = tracks.iter().sum();
                let available = (content.size()[axis] - gaps[axis] * count).max(0.0);
                if total > available && total > 0.0 {
                    for track in tracks {
                        *track *= available / total;
                    }
                }
            }
        }
        let offsets = |tracks: &[f32], gap: f32| {
            let mut offset = 0.0;
            tracks
                .iter()
                .map(|extent| {
                    let current = offset;
                    offset += extent + gap;
                    current
                })
                .collect::<Vec<_>>()
        };
        let column_offsets = offsets(&widths, gaps.x);
        let row_offsets = offsets(&heights, gaps.y);
        let mut positions = Vec::with_capacity(self.children.len());
        let mut arranged_cells = BTreeMap::new();
        for child in &self.children {
            if !child.widget.visibility().participates_in_layout() {
                positions.push(None);
                continue;
            }
            if child.widget.layout_participation() == LayoutParticipation::Overlay {
                positions.push(Some((rect, false)));
                continue;
            }
            let position =
                content.min + Vec2::new(column_offsets[child.column], row_offsets[child.row]);
            let cell = Rect::from_min_max(
                position,
                position + Vec2::new(widths[child.column], heights[child.row]),
            );
            arranged_cells.insert((child.row, child.column), cell);
            let bounds = match child.slot.as_ref() {
                Some(slot) => resolve(child.widget.as_ref(), slot, cell)?,
                None => cell,
            };
            positions.push(Some((bounds, child.slot.is_some())));
        }
        for (child, position) in self.children.iter_mut().zip(positions) {
            if let Some((bounds, exact)) = position {
                if exact {
                    child.widget.arrange_in_slot(bounds);
                } else {
                    child.widget.arrange(bounds);
                }
            }
        }
        self.arranged_cells = arranged_cells;
        self.bounds = rect;
        self.dirty = false;
        self.last_error = None;
        Ok(())
    }

    pub fn children(&self) -> UniformGridChildren<'_> {
        UniformGridChildren {
            iter: self.children.iter(),
        }
    }

    pub fn children_mut(&mut self) -> UniformGridChildrenMut<'_> {
        self.dirty = true;
        UniformGridChildrenMut {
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

    /// 移出指定控件及其布局项，保留返回控件身份并使布局失效。
    pub fn remove_child(&mut self, id: WidgetId) -> Option<WidgetRef> {
        let index = self
            .children
            .iter()
            .position(|child| child.widget.id() == id)?;
        self.dirty = true;
        Some(self.children.remove(index).widget)
    }

    /// 移除全部控件与布局项，等待下次重建网格几何。
    pub fn clear(&mut self) {
        if !self.children.is_empty() {
            self.children.clear();
            self.dirty = true;
        }
    }

    pub fn set_padding(&mut self, padding: Vec2) {
        self.padding_insets = None;
        self.dirty = true;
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

    /// 按指定列数重排所有常规流子节点为顺序行列，支持响应式双列/单列切换。
    pub fn set_columns(&mut self, columns: usize) -> Result<(), LayoutError> {
        if columns == 0 || columns > 65535 {
            return Err(LayoutError::new(
                "columns",
                "columns must be in 1..=65535",
            ));
        }
        let mut flow_index = 0usize;
        for child in &mut self.children {
            if child.widget.layout_participation() == LayoutParticipation::Overlay {
                continue;
            }
            let next_row = flow_index / columns;
            let next_col = flow_index % columns;
            if child.row != next_row || child.column != next_col {
                child.row = next_row;
                child.column = next_col;
                self.dirty = true;
            }
            flow_index += 1;
        }
        Ok(())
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
        self.measure(LayoutConstraints::loose(Vec2::splat(f32::INFINITY)))
    }

    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        if self.padding_insets.is_some()
            || self.cell_size.is_some()
            || self.children.iter().any(|child| child.slot.is_some())
        {
            return self.measure_with(MeasureInput {
                constraints,
                known_outer_size: [None, None],
            });
        }
        let (rows, columns) = self.row_column_count();
        if rows == 0 || columns == 0 {
            return constraints.constrain(Vec2::new(self.padding.x * 2.0, self.padding.y * 2.0));
        }
        let content = constraints.deflate(self.padding);

        let mut cell = Vec2::ZERO;
        for child in &self.children {
            if !child.widget.visibility().participates_in_layout()
                || child.widget.layout_participation() == LayoutParticipation::Overlay
            {
                continue;
            }
            let pref = child.widget.measure(LayoutConstraints::loose(content.max));
            cell.x = cell.x.max(pref.x);
            cell.y = cell.y.max(pref.y);
        }

        let width = cell.x * columns as f32
            + self.spacing.x * (columns.saturating_sub(1) as f32)
            + self.padding.x * 2.0;
        let height = cell.y * rows as f32
            + self.spacing.y * (rows.saturating_sub(1) as f32)
            + self.padding.y * 2.0;
        constraints.constrain(Vec2::new(width, height))
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        if self.padding_insets.is_some()
            || self.cell_size.is_some()
            || self.children.iter().any(|child| child.slot.is_some())
        {
            self.arrange_in_slot(Rect::from_min_max(origin, origin + metrics::size(max_size)));
            return;
        }
        let max_size = metrics::size(max_size);
        let (rows, columns) = self.row_column_count();
        let content_origin = Vec2::new(origin.x + self.padding.x, origin.y + self.padding.y);
        let content_size = Vec2::new(
            (max_size.x - self.padding.x * 2.0).max(0.0),
            (max_size.y - self.padding.y * 2.0).max(0.0),
        );

        let mut cell = Vec2::ZERO;
        for child in &self.children {
            if !child.widget.visibility().participates_in_layout()
                || child.widget.layout_participation() == LayoutParticipation::Overlay
            {
                continue;
            }
            let pref = child.widget.measure(LayoutConstraints::loose(content_size));
            cell.x = cell.x.max(pref.x);
            cell.y = cell.y.max(pref.y);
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

        if columns > 0 {
            cell.x = cell.x.min(
                ((content_size.x - effective_spacing_x * horizontal_gaps).max(0.0))
                    / columns as f32,
            );
        }
        if rows > 0 {
            cell.y = cell.y.min(
                ((content_size.y - effective_spacing_y * vertical_gaps).max(0.0)) / rows as f32,
            );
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
            let offset_x = child.column as f32 * (cell.x + effective_spacing_x);
            let offset_y = child.row as f32 * (cell.y + effective_spacing_y);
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
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            layout_support: LayoutSupport::Slot,
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl crate::widgets::widget::WidgetSurface for UniformGridPanel {
    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        self.measure_checked(input).unwrap_or(Vec2::ZERO)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        if let Err(error) = self.arrange_checked(rect) {
            self.last_error = Some(error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::Label;

    #[test]
    fn constrained_layout_never_produces_negative_uniform_cells() {
        let mut grid = UniformGridPanel::new();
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

    #[test]
    fn set_columns_reflows_children_and_rejects_zero() {
        let mut grid = UniformGridPanel::new();
        grid.add_child(Label::new("0"), 0, 0);
        grid.add_child(Label::new("1"), 0, 1);
        grid.add_child(Label::new("2"), 1, 0);
        grid.add_child(Label::new("3"), 1, 1);

        assert!(grid.set_columns(0).is_err());
        grid.set_columns(1).unwrap();
        let positions_1col: Vec<(usize, usize)> =
            grid.children.iter().map(|c| (c.row, c.column)).collect();
        assert_eq!(positions_1col, vec![(0, 0), (1, 0), (2, 0), (3, 0)]);

        grid.set_columns(2).unwrap();
        let positions_2col: Vec<(usize, usize)> =
            grid.children.iter().map(|c| (c.row, c.column)).collect();
        assert_eq!(positions_2col, vec![(0, 0), (0, 1), (1, 0), (1, 1)]);
    }
}
