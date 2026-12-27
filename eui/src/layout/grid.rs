//! 按行列放置子节点的网格布局。
//!
//! 行列数量由子节点声明的最大 `row`/`column` 推导，适合属性面板等二维排列。

use crate::widgets::widget::WidgetSurface;
use self::slot_geometry::{desired, resolve, validate_support};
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

/// 网格拥有的子控件及其行列和可选父侧 Slot，移动时整体保留。
pub struct GridChild {
    widget: WidgetRef,
    row: usize,
    column: usize,
    slot: Option<OverlaySlot>,
}

/// 只读网格子控件迭代器，隐藏行列与 Slot 存储细节。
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

/// 借用网格子控件的可变迭代器，节点所有权仍归容器。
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
    padding_insets: Option<Insets>,
    cell_size: Option<Vec2>,
    arranged_cells: BTreeMap<(usize, usize), Rect>,
    last_error: Option<LayoutError>,
    spacing: Vec2,
    bounds: Rect,
    dirty: bool,
    tracks_w_scratch: Vec<f32>,
    tracks_h_scratch: Vec<f32>,
    offsets_x_scratch: Vec<f32>,
    offsets_y_scratch: Vec<f32>,
    positions_scratch: Vec<Option<(Rect, bool)>>,
}

impl GridPanel {
    /// 创建空行列网格，默认轨道尺寸由内容测量决定。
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
            tracks_w_scratch: Vec::new(),
            tracks_h_scratch: Vec::new(),
            offsets_x_scratch: Vec::new(),
            offsets_y_scratch: Vec::new(),
            positions_scratch: Vec::new(),
        }
    }

    /// 添加指定行列的 typed 子控件，保留旧式固有布局路径。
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
        self.children.push(GridChild {
            widget: Box::new(widget),
            row,
            column,
            slot: None,
        });
        self.dirty = true;
        id
    }

    /// 接管指定单元中的动态控件，并使布局失效。
    pub fn add_child_box(&mut self, widget: WidgetRef, row: usize, column: usize) -> WidgetId {
        let id = widget.id();
        if self.children.iter().any(|child| child.widget.id() == id) {
            self.last_error = Some(LayoutError::new("child", "duplicate widget ID"));
            return id;
        }
        self.children.push(GridChild {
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

    /// 先校验精确布局能力和 Slot，再把控件与策略加入指定单元。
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
        self.children.push(GridChild {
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

    /// 校验新的单元 Slot 后再替换，失败保留旧布局。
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

    /// 验证四边留白并使网格布局失效。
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

    /// 设置可选显式单元尺寸；显式尺寸为百分比提供基准，None 恢复固有轨道。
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

    fn tracks_into(
        &self,
        max: Vec2,
        widths: &mut Vec<f32>,
        heights: &mut Vec<f32>,
    ) -> Result<(), LayoutError> {
        let (rows, columns) = self.row_column_count();
        widths.clear();
        widths.resize(columns, self.cell_size.map_or(0.0, |s| s.x));
        heights.clear();
        heights.resize(rows, self.cell_size.map_or(0.0, |s| s.y));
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

        Ok(())
    }

    fn tracks(&self, max: Vec2) -> Result<(Vec<f32>, Vec<f32>), LayoutError> {
        let mut widths = Vec::new();
        let mut heights = Vec::new();
        self.tracks_into(max, &mut widths, &mut heights)?;
        Ok((widths, heights))
    }

    /// 验证测量输入后计算轨道和间距，再按父约束返回需求尺寸，不修改子几何。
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

    /// 计算完整单元与子 Slot 几何并校验后提交；固有轨道按可用空间受限排列。
    pub fn arrange_checked(&mut self, rect: Rect) -> Result<(), LayoutError> {
        let content = self.insets().inset_rect(rect)?;
        let mut widths = std::mem::take(&mut self.tracks_w_scratch);
        let mut heights = std::mem::take(&mut self.tracks_h_scratch);
        let mut column_offsets = std::mem::take(&mut self.offsets_x_scratch);
        let mut row_offsets = std::mem::take(&mut self.offsets_y_scratch);
        let mut positions = std::mem::take(&mut self.positions_scratch);
        let restore_tracks = |this: &mut Self,
                              mut widths: Vec<f32>,
                              mut heights: Vec<f32>,
                              mut column_offsets: Vec<f32>,
                              mut row_offsets: Vec<f32>,
                              mut positions: Vec<Option<(Rect, bool)>>| {
            for v in [&mut widths, &mut heights, &mut column_offsets, &mut row_offsets] {
                v.clear();
                if v.capacity() > 512 {
                    v.shrink_to(256);
                }
            }
            positions.clear();
            if positions.capacity() > 512 {
                positions.shrink_to(256);
            }
            this.tracks_w_scratch = widths;
            this.tracks_h_scratch = heights;
            this.offsets_x_scratch = column_offsets;
            this.offsets_y_scratch = row_offsets;
            this.positions_scratch = positions;
        };
        if let Err(err) = self.tracks_into(content.size(), &mut widths, &mut heights) {
            restore_tracks(self, widths, heights, column_offsets, row_offsets, positions);
            return Err(err);
        }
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
        let fill_offsets = |tracks: &[f32], gap: f32, out: &mut Vec<f32>| {
            out.clear();
            let mut offset = 0.0;
            for extent in tracks {
                out.push(offset);
                offset += extent + gap;
            }
        };
        fill_offsets(&widths, gaps.x, &mut column_offsets);
        fill_offsets(&heights, gaps.y, &mut row_offsets);
        positions.clear();
        let mut arranged_cells = BTreeMap::new();
        let resolve_result: Result<(), LayoutError> = (|| {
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
            Ok(())
        })();
        if let Err(err) = resolve_result {
            restore_tracks(self, widths, heights, column_offsets, row_offsets, positions);
            return Err(err);
        }
        for (child, &position) in self.children.iter_mut().zip(positions.iter()) {
            if let Some((bounds, exact)) = position {
                if exact {
                    child.widget.arrange_in_slot(bounds);
                } else {
                    child.widget.arrange(bounds);
                }
            }
        }
        restore_tracks(self, widths, heights, column_offsets, row_offsets, positions);
        self.arranged_cells = arranged_cells;
        self.bounds = rect;
        self.dirty = false;
        self.last_error = None;
        Ok(())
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

    /// 移出指定控件及其单元策略，存在时使布局失效。
    pub fn remove_child(&mut self, id: WidgetId) -> Option<WidgetRef> {
        let index = self
            .children
            .iter()
            .position(|child| child.widget.id() == id)?;
        self.dirty = true;
        Some(self.children.remove(index).widget)
    }

    /// 清空控件与单元布局记录，使后续布局重建。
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

        const INLINE_TRACK_CAP: usize = 16;
        let (total_col_w, total_row_h) = if columns <= INLINE_TRACK_CAP && rows <= INLINE_TRACK_CAP {
            let mut column_widths = [0.0_f32; INLINE_TRACK_CAP];
            let mut row_heights = [0.0_f32; INLINE_TRACK_CAP];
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
            (
                column_widths[..columns].iter().sum::<f32>(),
                row_heights[..rows].iter().sum::<f32>(),
            )
        } else {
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
            (
                column_widths.iter().sum::<f32>(),
                row_heights.iter().sum::<f32>(),
            )
        };

        let width: f32 = total_col_w
            + self.spacing.x * (columns.saturating_sub(1) as f32)
            + self.padding.x * 2.0;
        let height: f32 = total_row_h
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

        let mut column_widths = std::mem::take(&mut self.tracks_w_scratch);
        column_widths.clear();
        column_widths.resize(columns.max(1), 0.0_f32);
        let mut row_heights = std::mem::take(&mut self.tracks_h_scratch);
        row_heights.clear();
        row_heights.resize(rows.max(1), 0.0_f32);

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

        let mut column_offsets = std::mem::take(&mut self.offsets_x_scratch);
        column_offsets.clear();
        let mut acc = 0.0;
        for (index, width) in column_widths.iter().enumerate() {
            if index > 0 {
                acc += effective_spacing_x;
            }
            column_offsets.push(acc);
            acc += *width;
        }

        let mut row_offsets = std::mem::take(&mut self.offsets_y_scratch);
        row_offsets.clear();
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
        for v in [
            &mut column_widths,
            &mut row_heights,
            &mut column_offsets,
            &mut row_offsets,
        ] {
            v.clear();
            if v.capacity() > 512 {
                v.shrink_to(256);
            }
        }
        self.tracks_w_scratch = column_widths;
        self.tracks_h_scratch = row_heights;
        self.offsets_x_scratch = column_offsets;
        self.offsets_y_scratch = row_offsets;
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

impl crate::widgets::widget::WidgetSurface for GridPanel {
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

/// 共享单元几何；行列状态仍由各网格容器拥有。
pub(crate) mod slot_geometry {
    use super::*;
    use crate::layout::{Align, LayoutLength};

    pub(crate) fn validate_support(
        _widget: &dyn Widget,
        _slot: &OverlaySlot,
    ) -> Result<(), LayoutError> {
        Ok(())
    }

    pub(crate) fn desired(
        widget: &dyn Widget,
        slot: Option<&OverlaySlot>,
        max: Vec2,
        cell: Option<Vec2>,
    ) -> Result<Vec2, LayoutError> {
        let Some(slot) = slot else {
            return Ok(widget.measure(LayoutConstraints::loose(max)));
        };
        slot.validate()?;
        validate_support(widget, slot)?;
        let lengths = [slot.item.size.width, slot.item.size.height];
        let mut known = [None, None];
        for axis in 0..2 {
            known[axis] = match lengths[axis] {
                LayoutLength::Pixels(value) => Some(value),
                LayoutLength::Percent(value) => Some(cell.ok_or_else(|| LayoutError::new("slot.percent", "percentage requires an explicit cell_size; intrinsic grid cells have no determined percentage basis"))?[axis] * value),
                LayoutLength::Auto => {
                    let align = [slot.horizontal, slot.vertical][axis];
                    if align == Align::Stretch { cell.map(|cell| (cell[axis] - slot.item.margin.total()[axis]).max(0.0)) } else { None }
                },
            }.map(|value| value.max(slot.item.limits.min[axis]).min(slot.item.limits.max[axis].unwrap_or(f32::INFINITY)));
        }
        let intrinsic = widget.measure_with(MeasureInput {
            constraints: LayoutConstraints::new(
                Vec2::new(known[0].unwrap_or(0.0), known[1].unwrap_or(0.0)),
                Vec2::new(known[0].unwrap_or(max.x), known[1].unwrap_or(max.y)),
            ),
            known_outer_size: known,
        });
        let mut size = intrinsic;
        for axis in 0..2 {
            size[axis] = known[axis]
                .unwrap_or(intrinsic[axis])
                .max(slot.item.limits.min[axis])
                .min(slot.item.limits.max[axis].unwrap_or(f32::INFINITY));
        }
        Ok(size + slot.item.margin.total())
    }

    pub(crate) fn resolve(
        widget: &dyn Widget,
        slot: &OverlaySlot,
        cell: Rect,
    ) -> Result<Rect, LayoutError> {
        validate_support(widget, slot)?;
        let first = slot.resolve(cell, widget.measure_with(MeasureInput::loose(cell.size())))?;
        let fixed_height =
            slot.item.size.height != LayoutLength::Auto || slot.vertical == Align::Stretch;
        let measured = widget.measure_with(MeasureInput {
            constraints: LayoutConstraints::new(
                Vec2::new(
                    first.width(),
                    if fixed_height { first.height() } else { 0.0 },
                ),
                Vec2::new(
                    first.width(),
                    if fixed_height {
                        first.height()
                    } else {
                        cell.height()
                    },
                ),
            ),
            known_outer_size: [Some(first.width()), fixed_height.then_some(first.height())],
        });
        slot.resolve(cell, Vec2::new(first.width(), measured.y))
    }
}

#[cfg(test)]
mod slot_tests {
    use crate::widgets::widget::WidgetSurface;
    use super::*;
    use crate::layout::{Align, LayoutLength, UniformGridPanel};
    use crate::Button;

    struct Probe {
        id: WidgetId,
        bounds: Rect,
    }
    impl Probe {
        fn new(id: WidgetId) -> Self {
            Self {
                id,
                bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            }
        }
    }
    impl Widget for Probe {
        fn id(&self) -> WidgetId {
            self.id
        }
        fn preferred_size(&self) -> Vec2 {
            Vec2::new(20.0, 10.0)
        }
        fn layout(&mut self, origin: Vec2, max: Vec2) {
            self.bounds = Rect::from_min_max(origin, origin + max);
        }
        fn bounds(&self) -> Rect {
            self.bounds
        }
        fn render(&self, _: &mut Renderer) {}
        fn mark_clean(&mut self) {}
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
        fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
            if false {
                crate::widgets::widget::WidgetInvalidation::Layout
            } else {
                crate::widgets::widget::WidgetInvalidation::Clean
            }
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

impl crate::widgets::widget::WidgetSurface for Probe {
        fn arrange_in_slot(&mut self, rect: Rect) {
            self.bounds = rect;
        }
}

    macro_rules! grid_contract {
        ($name:ident, $grid:ty) => {
            #[test]
            fn $name() {
                let mut ownership = <$grid>::new();
                let repeated_id = Uuid::new_v4();
                ownership
                    .add_child_with_slot(Probe::new(repeated_id), 0, 0, OverlaySlot::default())
                    .unwrap();
                assert!(
                    ownership
                        .add_child_with_slot(Probe::new(repeated_id), 0, 1, OverlaySlot::default())
                        .is_err()
                );
                assert_eq!(ownership.children().count(), 1);
                let mut different_slot = OverlaySlot::default();
                different_slot.item.margin.top = 11.0;
                let second_id = ownership
                    .add_child_with_slot(Probe::new(Uuid::new_v4()), 0, 1, different_slot)
                    .unwrap();
                ownership.reorder_child(second_id, 0);
                assert_eq!(ownership.children().next().unwrap().id(), second_id);
                assert_eq!(*ownership.slot(second_id).unwrap(), different_slot);
                assert_eq!(
                    *ownership.slot(repeated_id).unwrap(),
                    OverlaySlot::default()
                );

                let mut grid = <$grid>::new();
                grid.set_padding(Vec2::ZERO);
                grid.set_spacing(Vec2::ZERO);
                grid.set_padding_insets(Insets {
                    left: 10.0,
                    top: 5.0,
                    right: 20.0,
                    bottom: 15.0,
                })
                .unwrap();
                grid.set_cell_size(Some(Vec2::new(200.0, 100.0))).unwrap();
                let mut slot = OverlaySlot::default();
                slot.item.size.width = LayoutLength::Percent(0.5);
                slot.item.size.height = LayoutLength::Pixels(20.0);
                slot.item.margin.left = 10.0;
                slot.horizontal = Align::End;
                slot.vertical = Align::Center;
                let id = grid
                    .add_child_with_slot(Button::new("A"), 0, 1, slot)
                    .unwrap();
                let rect = Rect::from_min_max(Vec2::new(30.0, 40.0), Vec2::new(630.0, 340.0));
                grid.arrange_checked(rect).unwrap();
                assert_eq!(grid.bounds(), rect);
                assert_eq!(
                    grid.cell_rect(0, 1),
                    Some(Rect::from_min_max(
                        Vec2::new(240.0, 45.0),
                        Vec2::new(440.0, 145.0)
                    ))
                );
                assert_eq!(grid.cell_rect(9, 9), None);
                assert_eq!(
                    grid.child_mut(id).unwrap().bounds(),
                    Rect::from_min_max(Vec2::new(340.0, 85.0), Vec2::new(440.0, 105.0))
                );
                grid.set_cell_size(Some(Vec2::new(300.0, 120.0))).unwrap();
                grid.arrange_checked(rect).unwrap();
                assert_eq!(grid.child_mut(id).unwrap().bounds().width(), 150.0);
                assert_eq!(
                    grid.cell_rect(0, 1).unwrap().size(),
                    Vec2::new(300.0, 120.0)
                );
                let old = *grid.slot(id).unwrap();
                slot.item.limits.max[0] = Some(-1.0);
                assert!(grid.set_slot(id, slot).is_err());
                assert_eq!(*grid.slot(id).unwrap(), old);
                assert!(grid.reorder_child(id, 0));
                assert_eq!(*grid.slot(id).unwrap(), old);
                assert!(grid.remove_child(id).is_some());
                assert!(grid.slot(id).is_none());

                let mut unknown = <$grid>::new();
                unknown.set_padding(Vec2::ZERO);
                let mut percent = OverlaySlot::default();
                percent.item.size.width = LayoutLength::Percent(0.5);
                unknown
                    .add_child_with_slot(Button::new("percent"), 0, 0, percent)
                    .unwrap();
                assert!(
                    unknown
                        .measure_checked(MeasureInput::loose(Vec2::new(800.0, 600.0)))
                        .is_err()
                );
                let before = unknown.bounds();
                unknown.arrange_in_slot(rect);
                assert!(unknown.last_layout_error().is_some());
                assert_eq!(unknown.bounds(), before);
                let mut stretch_grid = <$grid>::new();
                stretch_grid.set_padding(Vec2::ZERO);
                stretch_grid
                    .set_cell_size(Some(Vec2::new(100.0, 60.0)))
                    .unwrap();
                let mut stretch = OverlaySlot::default();
                stretch.horizontal = Align::Stretch;
                stretch.vertical = Align::Stretch;
                stretch.item.margin = Insets {
                    left: 5.0,
                    right: 15.0,
                    top: 7.0,
                    bottom: 3.0,
                };
                stretch.item.limits.min.x = 120.0;
                stretch.item.limits.max[1] = Some(40.0);
                let stretch_id = stretch_grid
                    .add_child_with_slot(Button::new("stretch"), 0, 0, stretch)
                    .unwrap();
                stretch_grid
                    .arrange_checked(Rect::from_min_max(Vec2::ZERO, Vec2::new(80.0, 50.0)))
                    .unwrap();
                let bounds = stretch_grid.child_mut(stretch_id).unwrap().bounds();
                assert_eq!(bounds.min, Vec2::new(5.0, 7.0));
                assert_eq!(bounds.size(), Vec2::new(120.0, 40.0));
                assert_eq!(stretch_grid.bounds().size(), Vec2::new(80.0, 50.0));
                assert!(
                    stretch_grid
                        .set_cell_size(Some(Vec2::new(f32::NAN, 2.0)))
                        .is_err()
                );
                stretch_grid
                    .arrange_checked(Rect::from_min_max(Vec2::ZERO, Vec2::new(80.0, 50.0)))
                    .unwrap();
                assert_eq!(stretch_grid.child_mut(stretch_id).unwrap().bounds(), bounds);
            }
        };
    }
    grid_contract!(grid_cell_slot_geometry_resize_and_validation, GridPanel);
    grid_contract!(
        uniform_cell_slot_geometry_resize_and_validation,
        UniformGridPanel
    );

    #[test]
    fn old_grid_api_keeps_intrinsic_bounds_while_slot_outer_is_exact() {
        let mut grid = GridPanel::new();
        grid.set_padding(Vec2::ZERO);
        let expected = Button::new("A").measure(LayoutConstraints::loose(Vec2::new(800.0, 600.0)));
        grid.add_child(Button::new("A"), 0, 0);
        grid.layout(Vec2::ZERO, Vec2::new(800.0, 600.0));
        assert_eq!(grid.bounds().size(), expected);
        grid.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(800.0, 600.0)));
        assert_eq!(grid.bounds().size(), Vec2::new(800.0, 600.0));
    }
}
