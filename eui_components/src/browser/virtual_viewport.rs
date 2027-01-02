//! 通用虚拟化视口内核（固定/可变行高列表与二维网格），仅负责区间裁剪、滚动钳制、命中定位与键盘导航。
//!
//! 与业务数据模型和具体控件解耦；宿主仅需为 [`VirtualListViewport::visible_range`] 或
//! [`VirtualGridViewport::visible_items`] 返回的可见切片构建/绘制节点。

use std::ops::Range;

use eui::UiKey;
use math::{Rect, Vec2};

#[inline]
fn sanitize_extent(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

/// 固定行高（`O(1)`）与可变行高前缀和（`O(log N)`）统一行布局计算。
#[derive(Clone, Debug, PartialEq)]
pub enum VirtualRowLayout {
    Fixed {
        count: usize,
        row_height: f32,
        gap: f32,
    },
    Variable {
        /// 每项起始偏移（含前置间距），长度为 `count`。
        starts: Vec<f32>,
        /// 每项结束偏移（不含后置间距），长度为 `count`。
        ends: Vec<f32>,
        total_height: f32,
    },
}

impl Default for VirtualRowLayout {
    fn default() -> Self {
        Self::Fixed {
            count: 0,
            row_height: 24.0,
            gap: 0.0,
        }
    }
}

impl VirtualRowLayout {
    /// 构建固定行高布局。
    pub fn fixed(count: usize, row_height: f32, gap: f32) -> Self {
        Self::Fixed {
            count,
            row_height: sanitize_extent(row_height),
            gap: sanitize_extent(gap),
        }
    }

    /// 构建可变行高布局（非有限或负行高按 `0.0` 安全处理）。
    pub fn variable(heights: &[f32], gap: f32) -> Self {
        let gap = sanitize_extent(gap);
        let mut starts = Vec::with_capacity(heights.len());
        let mut ends = Vec::with_capacity(heights.len());
        let mut cursor = 0.0_f32;
        for (idx, &raw) in heights.iter().enumerate() {
            if idx > 0 {
                cursor += gap;
            }
            let h = sanitize_extent(raw);
            starts.push(cursor);
            cursor += h;
            ends.push(cursor);
        }
        Self::Variable {
            starts,
            ends,
            total_height: cursor,
        }
    }

    pub fn count(&self) -> usize {
        match self {
            Self::Fixed { count, .. } => *count,
            Self::Variable { starts, .. } => starts.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.count() == 0
    }

    pub fn content_height(&self) -> f32 {
        match self {
            Self::Fixed {
                count,
                row_height,
                gap,
            } => {
                if *count == 0 {
                    0.0
                } else {
                    *count as f32 * *row_height + (*count - 1) as f32 * *gap
                }
            }
            Self::Variable { total_height, .. } => *total_height,
        }
    }

    /// 返回指定条目在内容空间中的纵向区间 `(start_y, end_y)`。
    pub fn item_span(&self, index: usize) -> Option<(f32, f32)> {
        match self {
            Self::Fixed {
                count,
                row_height,
                gap,
            } => {
                if index >= *count {
                    return None;
                }
                let stride = *row_height + *gap;
                let start = index as f32 * stride;
                Some((start, start + *row_height))
            }
            Self::Variable { starts, ends, .. } => {
                Some((*starts.get(index)?, *ends.get(index)?))
            }
        }
    }

    /// 返回覆盖 `scroll_offset..scroll_offset + viewport_height`（含 `overscan`）的条目下标范围。
    pub fn visible_range(
        &self,
        scroll_offset: f32,
        viewport_height: f32,
        overscan: usize,
    ) -> Range<usize> {
        let count = self.count();
        let view_h = sanitize_extent(viewport_height);
        if count == 0 || view_h <= 0.0 {
            return 0..0;
        }
        let start_y = sanitize_extent(scroll_offset);
        let end_y = start_y + view_h;
        let (first, last_excl) = match self {
            Self::Fixed {
                row_height, gap, ..
            } => {
                let stride = *row_height + *gap;
                if stride <= 0.0 {
                    (0, count)
                } else {
                    let first = ((start_y / stride).floor().max(0.0) as usize).min(count);
                    let last = ((end_y / stride).ceil().max(0.0) as usize).min(count);
                    (first, last.max(first))
                }
            }
            Self::Variable { starts, ends, .. } => {
                let first = ends.partition_point(|&end| end <= start_y);
                let last = starts.partition_point(|&start| start < end_y);
                (first, last.max(first))
            }
        };
        let lo = first.saturating_sub(overscan);
        let hi = last_excl.saturating_add(overscan).min(count);
        lo..hi
    }

    /// 命中内容纵向坐标 `content_y` 所在的条目；落在行间距或越界时返回 `None`。
    pub fn row_at(&self, content_y: f32) -> Option<usize> {
        if !content_y.is_finite() || content_y < 0.0 {
            return None;
        }
        match self {
            Self::Fixed {
                count,
                row_height,
                gap,
            } => {
                if *count == 0 || *row_height <= 0.0 {
                    return None;
                }
                let stride = *row_height + *gap;
                let index = (content_y / stride).floor() as usize;
                if index >= *count {
                    return None;
                }
                let local = content_y - index as f32 * stride;
                (local <= *row_height).then_some(index)
            }
            Self::Variable { starts, ends, .. } => {
                let index = ends.partition_point(|&end| end <= content_y);
                let start = *starts.get(index)?;
                let end = *ends.get(index)?;
                (content_y >= start && content_y <= end).then_some(index)
            }
        }
    }

    /// 计算将 `index` 完全滚动进视口所需的最小新偏移。
    pub fn scroll_to_reveal(
        &self,
        index: usize,
        current_offset: f32,
        viewport_height: f32,
    ) -> f32 {
        let view_h = sanitize_extent(viewport_height);
        let max_scroll = (self.content_height() - view_h).max(0.0);
        let current = sanitize_extent(current_offset).clamp(0.0, max_scroll);
        let Some((top, bottom)) = self.item_span(index) else {
            return current;
        };
        let next = if top < current {
            top
        } else if bottom > current + view_h {
            bottom - view_h
        } else {
            current
        };
        next.clamp(0.0, max_scroll)
    }
}

/// 一维虚拟列表视口状态机（管理滚动偏移、焦点项、可见切片与键盘导航）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VirtualListViewport {
    layout: VirtualRowLayout,
    scroll_offset: f32,
    viewport_height: f32,
    active: Option<usize>,
}

impl VirtualListViewport {
    pub fn new(layout: VirtualRowLayout) -> Self {
        Self {
            layout,
            scroll_offset: 0.0,
            viewport_height: 0.0,
            active: None,
        }
    }

    pub fn layout(&self) -> &VirtualRowLayout {
        &self.layout
    }

    pub fn set_layout(&mut self, layout: VirtualRowLayout) {
        self.layout = layout;
        self.scroll_offset = sanitize_extent(self.scroll_offset).clamp(0.0, self.max_scroll_offset());
        if self.active.is_some_and(|i| i >= self.layout.count()) {
            self.active = (!self.layout.is_empty()).then_some(self.layout.count() - 1);
        }
    }

    pub fn viewport_height(&self) -> f32 {
        self.viewport_height
    }

    pub fn set_viewport_height(&mut self, height: f32) {
        self.viewport_height = sanitize_extent(height);
        self.scroll_offset = self.scroll_offset.clamp(0.0, self.max_scroll_offset());
    }

    pub fn scroll_offset(&self) -> f32 {
        self.scroll_offset
    }

    pub fn max_scroll_offset(&self) -> f32 {
        (self.layout.content_height() - self.viewport_height).max(0.0)
    }

    pub fn set_scroll_offset(&mut self, offset: f32) -> bool {
        if !offset.is_finite() {
            return false;
        }
        let next = offset.clamp(0.0, self.max_scroll_offset());
        if next == self.scroll_offset {
            return false;
        }
        self.scroll_offset = next;
        true
    }

    pub fn scroll_by(&mut self, delta_y: f32) -> bool {
        if !delta_y.is_finite() {
            return false;
        }
        self.set_scroll_offset(self.scroll_offset + delta_y)
    }

    pub fn visible_range(&self, overscan: usize) -> Range<usize> {
        self.layout
            .visible_range(self.scroll_offset, self.viewport_height, overscan)
    }

    pub fn active(&self) -> Option<usize> {
        self.active
    }

    pub fn set_active(&mut self, index: Option<usize>) {
        self.active = index.filter(|&i| i < self.layout.count());
        if let Some(i) = self.active {
            self.scroll_offset =
                self.layout
                    .scroll_to_reveal(i, self.scroll_offset, self.viewport_height);
        }
    }

    /// 处理 `ArrowUp`/`ArrowDown`/`Home`/`End`/`PageUp`/`PageDown` 并自动将新焦点滚入视口。
    pub fn navigate(&mut self, key: UiKey) -> Option<usize> {
        let count = self.layout.count();
        if count == 0 {
            return None;
        }
        let last = count - 1;
        let current = self.active.unwrap_or(0).min(last);
        let page = self.visible_range(0).len().max(1);
        let next = match key {
            UiKey::ArrowUp => current.saturating_sub(1),
            UiKey::ArrowDown => (current + 1).min(last),
            UiKey::Home => 0,
            UiKey::End => last,
            UiKey::PageUp => current.saturating_sub(page),
            UiKey::PageDown => current.saturating_add(page).min(last),
            _ => return None,
        };
        self.set_active(Some(next));
        Some(next)
    }
}

/// 二维虚拟网格视口状态机（自适应列数、可见范围裁剪、单元命中与二维键盘导航）。
#[derive(Clone, Debug, PartialEq)]
pub struct VirtualGridViewport {
    item_count: usize,
    cell_size: Vec2,
    gap: Vec2,
    scroll_offset: f32,
    active: Option<usize>,
}

impl VirtualGridViewport {
    pub fn new(item_count: usize, cell_size: Vec2, gap: Vec2) -> Self {
        Self {
            item_count,
            cell_size: Vec2::new(sanitize_extent(cell_size.x), sanitize_extent(cell_size.y)),
            gap: Vec2::new(sanitize_extent(gap.x), sanitize_extent(gap.y)),
            scroll_offset: 0.0,
            active: None,
        }
    }

    pub fn item_count(&self) -> usize {
        self.item_count
    }

    pub fn set_item_count(&mut self, count: usize) {
        self.item_count = count;
        if self.active.is_some_and(|i| i >= count) {
            self.active = (count > 0).then_some(count - 1);
        }
    }

    pub fn columns(&self, viewport_width: f32) -> usize {
        let width = sanitize_extent(viewport_width);
        let stride_x = self.cell_size.x + self.gap.x;
        if width <= 0.0 || stride_x <= 0.0 {
            return 1;
        }
        (((width + self.gap.x) / stride_x).floor() as usize).max(1)
    }

    pub fn row_count(&self, viewport_width: f32) -> usize {
        if self.item_count == 0 {
            0
        } else {
            self.item_count.div_ceil(self.columns(viewport_width))
        }
    }

    fn row_layout(&self, viewport_width: f32) -> VirtualRowLayout {
        VirtualRowLayout::fixed(
            self.row_count(viewport_width),
            self.cell_size.y,
            self.gap.y,
        )
    }

    pub fn scroll_offset(&self) -> f32 {
        self.scroll_offset
    }

    pub fn max_scroll_offset(&self, viewport_size: Vec2) -> f32 {
        (self.row_layout(viewport_size.x).content_height() - sanitize_extent(viewport_size.y))
            .max(0.0)
    }

    pub fn set_scroll_offset(&mut self, offset: f32, viewport_size: Vec2) -> bool {
        if !offset.is_finite() {
            return false;
        }
        let next = offset.clamp(0.0, self.max_scroll_offset(viewport_size));
        if next == self.scroll_offset {
            return false;
        }
        self.scroll_offset = next;
        true
    }

    /// 返回当前视口内（含 `overscan_rows` 行）的条目下标连续范围。
    pub fn visible_items(&self, viewport_size: Vec2, overscan_rows: usize) -> Range<usize> {
        if self.item_count == 0 {
            return 0..0;
        }
        let cols = self.columns(viewport_size.x);
        let rows = self
            .row_layout(viewport_size.x)
            .visible_range(self.scroll_offset, viewport_size.y, overscan_rows);
        let start = rows.start.saturating_mul(cols).min(self.item_count);
        let end = rows.end.saturating_mul(cols).min(self.item_count);
        start..end
    }

    /// 返回指定条目在内容空间中的矩形。
    pub fn cell_rect(&self, index: usize, viewport_width: f32) -> Option<Rect> {
        if index >= self.item_count {
            return None;
        }
        let cols = self.columns(viewport_width);
        let row = index / cols;
        let col = index % cols;
        let x = col as f32 * (self.cell_size.x + self.gap.x);
        let y = row as f32 * (self.cell_size.y + self.gap.y);
        Some(Rect::from_min_max(Vec2::new(x, y), Vec2::new(x, y) + self.cell_size))
    }

    /// 命中内容坐标对应的条目；落在单元格间隙或越界时返回 `None`。
    pub fn item_at(&self, content_pos: Vec2, viewport_width: f32) -> Option<usize> {
        if !content_pos.x.is_finite()
            || !content_pos.y.is_finite()
            || content_pos.x < 0.0
            || content_pos.y < 0.0
        {
            return None;
        }
        let cols = self.columns(viewport_width);
        let stride_x = self.cell_size.x + self.gap.x;
        let stride_y = self.cell_size.y + self.gap.y;
        if stride_x <= 0.0 || stride_y <= 0.0 {
            return None;
        }
        let col = (content_pos.x / stride_x).floor() as usize;
        let row = (content_pos.y / stride_y).floor() as usize;
        if col >= cols {
            return None;
        }
        let local_x = content_pos.x - col as f32 * stride_x;
        let local_y = content_pos.y - row as f32 * stride_y;
        if local_x > self.cell_size.x || local_y > self.cell_size.y {
            return None;
        }
        let index = row.checked_mul(cols)?.checked_add(col)?;
        (index < self.item_count).then_some(index)
    }

    pub fn active(&self) -> Option<usize> {
        self.active
    }

    /// 二维键盘导航（方向键、`Home`/`End`、`PageUp`/`PageDown`）并自动滚动揭示。
    pub fn navigate(&mut self, key: UiKey, viewport_size: Vec2) -> Option<usize> {
        if self.item_count == 0 {
            return None;
        }
        let cols = self.columns(viewport_size.x);
        let last = self.item_count - 1;
        let current = self.active.unwrap_or(0).min(last);
        let rows_layout = self.row_layout(viewport_size.x);
        let page_rows = rows_layout
            .visible_range(self.scroll_offset, viewport_size.y, 0)
            .len()
            .max(1);
        let next = match key {
            UiKey::ArrowLeft => current.saturating_sub(1),
            UiKey::ArrowRight => (current + 1).min(last),
            UiKey::ArrowUp => current.saturating_sub(cols),
            UiKey::ArrowDown => current.saturating_add(cols).min(last),
            UiKey::PageUp => current.saturating_sub(page_rows.saturating_mul(cols)),
            UiKey::PageDown => current.saturating_add(page_rows.saturating_mul(cols)).min(last),
            UiKey::Home => 0,
            UiKey::End => last,
            _ => return None,
        };
        self.active = Some(next);
        self.scroll_offset =
            rows_layout.scroll_to_reveal(next / cols, self.scroll_offset, viewport_size.y);
        Some(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_and_variable_layouts_slice_large_collections_accurately() {
        let fixed = VirtualRowLayout::fixed(100_000, 30.0, 2.0);
        assert_eq!(fixed.item_span(0), Some((0.0, 30.0)));
        assert_eq!(fixed.item_span(1), Some((32.0, 62.0)));
        assert_eq!(fixed.row_at(31.0), None);
        assert_eq!(fixed.row_at(35.0), Some(1));
        let range = fixed.visible_range(320.0, 96.0, 1);
        assert_eq!(range, 9..14);

        let mut heights = vec![20.0; 10_000];
        heights[5] = 100.0;
        let variable = VirtualRowLayout::variable(&heights, 4.0);
        assert_eq!(variable.item_span(5), Some((120.0, 220.0)));
        assert_eq!(variable.row_at(180.0), Some(5));
        assert_eq!(variable.row_at(118.0), None);
        let range = variable.visible_range(130.0, 100.0, 0);
        assert_eq!(range, 5..7);
        assert_eq!(variable.visible_range(0.0, 0.0, 2), 0..0);
        assert_eq!(
            VirtualRowLayout::variable(&[f32::NAN, -5.0, 40.0], 0.0).content_height(),
            40.0
        );
    }

    #[test]
    fn virtual_list_navigation_reveals_items_and_clamps_non_finite_scroll() {
        let mut list = VirtualListViewport::new(VirtualRowLayout::fixed(50, 20.0, 0.0));
        list.set_viewport_height(60.0);
        assert!(!list.set_scroll_offset(f32::NAN));
        assert_eq!(list.navigate(UiKey::PageDown), Some(3));
        assert_eq!(list.scroll_offset(), 20.0);
        assert_eq!(list.navigate(UiKey::End), Some(49));
        assert_eq!(list.scroll_offset(), 940.0);
        assert_eq!(list.navigate(UiKey::Home), Some(0));
        assert_eq!(list.scroll_offset(), 0.0);
        assert!(list.visible_range(0).len() <= 3);
    }

    #[test]
    fn virtual_grid_handles_columns_gaps_and_2d_keyboard_navigation() {
        let mut grid = VirtualGridViewport::new(25, Vec2::new(80.0, 60.0), Vec2::new(10.0, 10.0));
        let viewport = Vec2::new(260.0, 130.0);
        assert_eq!(grid.columns(viewport.x), 3);
        assert_eq!(grid.row_count(viewport.x), 9);
        assert_eq!(grid.item_at(Vec2::new(10.0, 10.0), viewport.x), Some(0));
        assert_eq!(grid.item_at(Vec2::new(85.0, 10.0), viewport.x), None);
        assert_eq!(grid.item_at(Vec2::new(100.0, 80.0), viewport.x), Some(4));
        assert_eq!(grid.visible_items(viewport, 0), 0..6);
        assert_eq!(grid.navigate(UiKey::ArrowRight, viewport), Some(1));
        assert_eq!(grid.navigate(UiKey::ArrowDown, viewport), Some(4));
        assert_eq!(grid.navigate(UiKey::ArrowDown, viewport), Some(7));
        assert_eq!(grid.scroll_offset(), 70.0);
        assert_eq!(grid.navigate(UiKey::ArrowLeft, viewport), Some(6));
        assert_eq!(grid.navigate(UiKey::End, viewport), Some(24));
        assert_eq!(grid.navigate(UiKey::Home, viewport), Some(0));
        assert_eq!(grid.scroll_offset(), 0.0);
    }
}
