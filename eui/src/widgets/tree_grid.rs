//! 固定表头与行高的虚拟树形表格。控件消费展示行，通过稳定身份报告交互。

use std::{cell::Cell, collections::HashMap, ops::Range};

use cell_icons::IconRef;
use math::{Rect, Vec2};
use uuid::Uuid;

use super::{
    BoundedSemanticsWidget, EventContext, FocusPolicy, UiEvent, Widget, WidgetId,
    WidgetInvalidation, WidgetPolicy, WidgetSurface,
};
use crate::{Theme, UiModifiers, layout::LayoutSupport, renderer::Renderer};

mod inline;
mod interaction;
mod paint;
mod semantics;
#[cfg(test)]
mod tests;

use interaction::Press;
pub use paint::TreeGridStyle;

/// 由宿主提供的稳定行身份。标题、父节点和列值可独立更新。
pub type TreeGridRowId = Uuid;

/// Optional cross-widget drag from a tree row. All positions use scene logical pixels.
pub trait TreeGridRowDragHandler {
    /// Admit a row and return the label to show beside the captured pointer.
    fn drag_label(&self, row: TreeGridRowId) -> Option<&str>;

    /// Preview rectangle relative to the pointer, measured once at press time.
    fn drag_preview_rect(&self, _label: &str, _font_size: f32) -> Rect {
        Rect::from_min_max(Vec2::splat(14.0), Vec2::new(206.0, 44.0))
    }

    /// Report the original row and final position once after a completed drag.
    fn drop_row(&mut self, row: TreeGridRowId, position: Vec2, modifiers: UiModifiers);
}

const DEFAULT_MIN_COLUMN_WIDTH: f32 = 24.0;

fn sanitize_width(width: f32) -> f32 {
    if width.is_finite() {
        width.max(0.0)
    } else {
        0.0
    }
}

/// 可通过表头分隔线调节宽度的显示列。首列承载树缩进和展开按钮。
#[derive(Clone, Debug, PartialEq)]
pub struct TreeGridColumn {
    title: String,
    width: f32,
    min_width: f32,
    double_click_key: Option<String>,
}

impl TreeGridColumn {
    /// 宽度以逻辑像素计；非有限或负值折算为零宽。
    pub fn new(title: impl Into<String>, width: f32) -> Self {
        Self {
            title: title.into(),
            width: sanitize_width(width),
            min_width: DEFAULT_MIN_COLUMN_WIDTH,
            double_click_key: None,
        }
    }

    /// 设置表头拖拽时的最小列宽（逻辑像素）。
    pub fn with_min_width(mut self, min_width: f32) -> Self {
        self.min_width = sanitize_width(min_width);
        self
    }

    /// 仅此列双击同一单元格时报告 Activated，Item.key 携带指定键。
    /// 默认只选中行；键盘和辅助功能的整行激活仍不带键。
    pub fn with_double_click_key(mut self, key: impl Into<String>) -> Self {
        self.double_click_key = Some(key.into());
        self
    }

    /// 列标题。
    pub fn title(&self) -> &str {
        &self.title
    }

    /// 当前列宽（逻辑像素）。
    pub fn width(&self) -> f32 {
        self.width
    }

    /// 最小列宽（逻辑像素）。
    pub fn min_width(&self) -> f32 {
        self.min_width
    }
}

/// 一行展示数据。单元格顺序与列一致，父行可出现在输入序列任意位置。
#[derive(Clone, Debug)]
pub struct TreeGridRow {
    id: TreeGridRowId,
    parent: Option<TreeGridRowId>,
    cells: Vec<String>,
    marker: Option<(usize, super::ThemedMarker)>,
    icons: Option<Box<RowIcons>>,
    emphasized: bool,
    expanded: bool,
    has_children: bool,
}

#[derive(Clone, Debug, Default)]
struct RowIcons {
    leading: Option<IconRef>,
    action: Option<(String, IconRef)>,
}

impl TreeGridRow {
    /// 在首列展开箭头和文字之间绘制图标。点击图标与点击行文字相同。
    pub fn with_icon(mut self, icon: IconRef) -> Self {
        self.icons.get_or_insert_with(Default::default).leading = Some(icon);
        self
    }

    /// 悬停本行时，在首列右端显示图标按钮。点击只发出带行 ID 与指定键的
    /// Activated，不改变选择或展开状态；无需预先提供子行。
    pub fn with_hover_action(mut self, key: impl Into<String>, icon: IconRef) -> Self {
        self.icons.get_or_insert_with(Default::default).action = Some((key.into(), icon));
        self
    }

    /// 为本行指定一个带色标的列。重复调用会移动色标，空缺列不绘制。
    pub fn with_cell_marker(mut self, column: usize, marker: super::ThemedMarker) -> Self {
        self.marker = (column < self.cells.len()).then_some((column, marker));
        self
    }

    /// Emphasize a row independently of keyboard focus and selection.
    pub fn with_emphasis(mut self, emphasized: bool) -> Self {
        self.emphasized = emphasized;
        self
    }

    /// 创建默认折叠的根行，使用宿主提供的 ID；缺少的单元格显示为空。
    pub fn new(id: TreeGridRowId, cells: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            id,
            parent: None,
            cells: cells.into_iter().map(Into::into).collect(),
            marker: None,
            icons: None,
            emphasized: false,
            expanded: false,
            has_children: false,
        }
    }

    /// 指定同一数据集中的直接父行。
    pub fn with_parent(mut self, parent: TreeGridRowId) -> Self {
        self.parent = Some(parent);
        self
    }

    /// 指定行首次作为分支出现时的展开状态。
    pub fn with_expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self
    }

    /// 声明另有可由宿主加载的子行。实际子行存在时始终显示为分支。
    pub fn with_children(mut self, has_children: bool) -> Self {
        self.has_children = has_children;
        self
    }
}

/// 拒绝替换数据的原因。当前行、展开、选择及滚动状态保留。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TreeGridError {
    DuplicateId(TreeGridRowId),
    MissingParent {
        row: TreeGridRowId,
        parent: TreeGridRowId,
    },
    ParentCycle(TreeGridRowId),
}

impl std::fmt::Display for TreeGridError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DuplicateId(id) => write!(f, "duplicate tree grid row {id}"),
            Self::MissingParent { row, parent } => {
                write!(f, "tree grid row {row} has missing parent {parent}")
            }
            Self::ParentCycle(id) => write!(f, "tree grid row {id} belongs to a cyclic branch"),
        }
    }
}

impl std::error::Error for TreeGridError {}

/// 最近一次绘制访问的行、发出的单元格排版调用和挂载行数，表头单独处理。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TreeGridPaintStats {
    pub visited_rows: usize,
    pub laid_out_cells: usize,
    pub mounted_rows: usize,
}

struct RowState {
    data: TreeGridRow,
    parent: Option<usize>,
    children: Vec<usize>,
    depth: usize,
    visible_position: Option<usize>,
}

impl RowState {
    fn is_branch(&self) -> bool {
        self.data.has_children || !self.children.is_empty()
    }
}

#[derive(Default)]
struct Rows {
    by_id: HashMap<TreeGridRowId, usize>,
    entries: Vec<RowState>,
    roots: Vec<usize>,
    visible: Vec<usize>,
}

impl Rows {
    fn new(data: Vec<TreeGridRow>) -> Result<Self, TreeGridError> {
        let mut by_id = HashMap::with_capacity(data.len());
        for (position, row) in data.iter().enumerate() {
            if by_id.insert(row.id, position).is_some() {
                return Err(TreeGridError::DuplicateId(row.id));
            }
        }
        let mut rows = Self {
            by_id,
            entries: data
                .into_iter()
                .map(|data| RowState {
                    data,
                    parent: None,
                    children: Vec::new(),
                    depth: 0,
                    visible_position: None,
                })
                .collect(),
            ..Self::default()
        };
        for index in 0..rows.entries.len() {
            let row = &rows.entries[index].data;
            if let Some(parent) = row.parent {
                let parent = *rows
                    .by_id
                    .get(&parent)
                    .ok_or(TreeGridError::MissingParent {
                        row: row.id,
                        parent,
                    })?;
                rows.entries[index].parent = Some(parent);
                rows.entries[parent].children.push(index);
            } else {
                rows.roots.push(index);
            }
        }
        // 每行只有一个父指针，所有未从根抵达的行都属于含环分支。
        // 以栈遍历，深层输入也无需递归。
        let mut pending = rows.roots.clone();
        let mut visited = 0;
        while let Some(index) = pending.pop() {
            let depth = rows.entries[index]
                .parent
                .map_or(0, |p| rows.entries[p].depth + 1);
            let row = &mut rows.entries[index];
            row.depth = depth;
            pending.extend(row.children.iter().copied());
            visited += 1;
        }
        if visited != rows.entries.len() {
            let orphan = rows
                .entries
                .iter()
                .find(|row| row.parent.is_some() && row.depth == 0)
                .expect("unvisited entries have a parent and depth zero");
            return Err(TreeGridError::ParentCycle(orphan.data.id));
        }
        Ok(rows)
    }

    fn rebuild_visible_filtered(
        &mut self,
        sort: Option<(usize, TreeGridSortOrder)>,
        filter: &str,
    ) {
        for index in self.visible.drain(..) {
            self.entries[index].visible_position = None;
        }
        let lower_query = filter.trim().to_lowercase();
        let filtering = !lower_query.is_empty();
        let mut keep = if filtering {
            let mut flags = vec![false; self.entries.len()];
            for (idx, row) in self.entries.iter().enumerate() {
                if row_matches_filter(row, &lower_query) {
                    let mut cursor = Some(idx);
                    while let Some(node) = cursor {
                        if flags[node] {
                            break;
                        }
                        flags[node] = true;
                        cursor = self.entries[node].parent;
                    }
                }
            }
            Some(flags)
        } else {
            None
        };
        let order_indices = |entries: &[RowState],
                             keep: Option<&[bool]>,
                             indices: &[usize]|
         -> Vec<usize> {
            let mut ordered: Vec<usize> = indices
                .iter()
                .copied()
                .filter(|&idx| keep.is_none_or(|flags| flags[idx]))
                .collect();
            if let Some((col, order)) = sort
                && order != TreeGridSortOrder::None
            {
                ordered.sort_by(|&a, &b| {
                    let ca = entries[a].data.cells.get(col).map_or("", String::as_str);
                    let cb = entries[b].data.cells.get(col).map_or("", String::as_str);
                    let cmp = compare_cell_natural(ca, cb);
                    if order == TreeGridSortOrder::Descending {
                        cmp.reverse()
                    } else {
                        cmp
                    }
                });
            }
            ordered
        };
        let mut pending: Vec<_> = order_indices(&self.entries, keep.as_deref(), &self.roots)
            .into_iter()
            .rev()
            .collect();
        while let Some(index) = pending.pop() {
            let expanded = self.entries[index].data.expanded || filtering;
            let children = if expanded {
                order_indices(&self.entries, keep.as_deref(), &self.entries[index].children)
            } else {
                Vec::new()
            };
            let row = &mut self.entries[index];
            row.visible_position = Some(self.visible.len());
            self.visible.push(index);
            pending.extend(children.into_iter().rev());
        }
        let _ = keep.take();
    }

    fn get(&self, id: TreeGridRowId) -> Option<&RowState> {
        self.by_id.get(&id).map(|&index| &self.entries[index])
    }

    fn at(&self, position: usize) -> Option<&RowState> {
        self.visible
            .get(position)
            .map(|&index| &self.entries[index])
    }

    fn position(&self, id: TreeGridRowId) -> Option<usize> {
        self.get(id)?.visible_position
    }

    fn first_surviving_ancestor(
        &self,
        id: TreeGridRowId,
        replacement: &Self,
    ) -> Option<TreeGridRowId> {
        let mut candidate = Some(id);
        while let Some(id) = candidate {
            if replacement.by_id.contains_key(&id) {
                return Some(id);
            }
            candidate = self.get(id)?.data.parent;
        }
        None
    }

    fn visible_ancestor(&self, mut id: TreeGridRowId) -> Option<TreeGridRowId> {
        loop {
            let row = self.get(id)?;
            if row.visible_position.is_some() {
                return Some(id);
            }
            id = row.data.parent?;
        }
    }
}

/// `TreeGrid` 列排序方向。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TreeGridSortOrder {
    #[default]
    None,
    Ascending,
    Descending,
}

fn compare_cell_natural(left: &str, right: &str) -> std::cmp::Ordering {
    match (left.trim().parse::<f64>(), right.trim().parse::<f64>()) {
        (Ok(a), Ok(b)) if a.is_finite() && b.is_finite() => {
            a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal)
        }
        _ => left
            .to_lowercase()
            .cmp(&right.to_lowercase())
            .then_with(|| left.cmp(right)),
    }
}

fn row_matches_filter(row: &RowState, lower_query: &str) -> bool {
    row.data
        .cells
        .iter()
        .any(|cell| cell.to_lowercase().contains(lower_query))
}

/// 具有单选、排序、筛选、键盘树导航和单一纵向视口的表格。
/// 行是展示数据，通过固定行高计算视口，无独立行 Widget。
pub struct TreeGrid {
    id: WidgetId,
    columns: Vec<TreeGridColumn>,
    rows: Rows,
    inline: Option<inline::InlineEditor>,
    style: TreeGridStyle,
    theme_managed: bool,
    marker_mode: crate::ThemeMode,
    bounds: Rect,
    offset: f32,
    h_offset: f32,
    frozen_columns: usize,
    selected: Option<TreeGridRowId>,
    active: Option<TreeGridRowId>,
    sort: Option<(usize, TreeGridSortOrder)>,
    filter: String,
    enabled: bool,
    focused: bool,
    focus_visible: bool,
    pointer_inside: bool,
    hover: Option<interaction::RowHit>,
    hovered_divider: Option<usize>,
    press: Option<Press>,
    last_cell_click: Option<(TreeGridRowId, usize, Vec2, web_time::Instant)>,
    column_widths_customized: bool,
    row_drag_handler: Option<Box<dyn TreeGridRowDragHandler>>,
    invalidation: WidgetInvalidation,
    visible_index_revision: u64,
    paint_stats: Cell<TreeGridPaintStats>,
}

const SCROLLBAR_WIDTH: f32 = 10.0;
const PREFERRED_ROWS: f32 = 8.0;

impl TreeGrid {
    /// 创建空表。Scene 负责应用当前主题，所有列按提供顺序显示。
    pub fn new(columns: Vec<TreeGridColumn>) -> Self {
        Self::create(columns, TreeGridStyle::default(), true)
    }

    /// 使用完整显式样式创建空表，后续 Scene 换肤不修改该样式。
    pub fn with_style(columns: Vec<TreeGridColumn>, style: TreeGridStyle) -> Self {
        Self::create(columns, style, false)
    }

    fn create(columns: Vec<TreeGridColumn>, style: TreeGridStyle, theme_managed: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            columns,
            rows: Rows::default(),
            inline: None,
            style: style.normalized(),
            theme_managed,
            marker_mode: crate::ThemeMode::Dark,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            offset: 0.0,
            h_offset: 0.0,
            frozen_columns: 0,
            selected: None,
            active: None,
            sort: None,
            filter: String::new(),
            enabled: true,
            focused: false,
            focus_visible: false,
            pointer_inside: false,
            hover: None,
            hovered_divider: None,
            press: None,
            last_cell_click: None,
            column_widths_customized: false,
            row_drag_handler: None,
            invalidation: WidgetInvalidation::Layout,
            visible_index_revision: 0,
            paint_stats: Cell::new(TreeGridPaintStats::default()),
        }
    }

    /// Replace the row drag handler and retire any press started under the previous handler.
    pub fn set_row_drag_handler(&mut self, handler: Option<Box<dyn TreeGridRowDragHandler>>) {
        self.cancel_row_drag();
        self.row_drag_handler = handler;
    }

    fn cancel_row_drag(&mut self) {
        if matches!(self.press, Some(Press::Row { drag: Some(_), .. })) {
            self.press = None;
            self.request_paint();
        }
    }

    /// 当前列定义（含用户通过表头拖拽后的实时列宽）。
    pub fn columns(&self) -> &[TreeGridColumn] {
        &self.columns
    }

    /// 查询指定列当前宽度（逻辑像素）。
    pub fn column_width(&self, index: usize) -> Option<f32> {
        self.columns.get(index).map(|col| col.width)
    }

    /// 主动设置单列宽度；宽度受列最小宽度约束，并标记列宽已被自定义。
    pub fn set_column_width(&mut self, index: usize, width: f32) -> bool {
        let Some(column) = self.columns.get_mut(index) else {
            return false;
        };
        let next = sanitize_width(width).max(column.min_width);
        if (column.width - next).abs() <= f32::EPSILON {
            return false;
        }
        column.width = next;
        self.column_widths_customized = true;
        self.invalidation = WidgetInvalidation::Layout;
        true
    }

    /// 静默替换表头与列宽，保留行和交互身份，重新测量控件宽度。
    /// 若列结构未变且用户已通过表头调节列宽，则按新总宽等比保留用户列宽比例。
    pub fn set_columns(&mut self, columns: Vec<TreeGridColumn>) {
        if self.column_widths_customized
            && self.columns.len() == columns.len()
            && self.columns.iter().zip(&columns).all(|(old, new)| {
                old.title == new.title
                    && old.double_click_key == new.double_click_key
                    && (old.width > 0.0) == (new.width > 0.0)
            })
        {
            let old_total: f32 = self.columns.iter().map(|col| col.width).sum();
            let new_total: f32 = columns.iter().map(|col| col.width).sum();
            if old_total > 0.0 && new_total > 0.0 {
                if (new_total - old_total).abs() <= 0.5 {
                    let mut min_changed = false;
                    for (old, new) in self.columns.iter_mut().zip(&columns) {
                        if old.min_width != new.min_width {
                            old.min_width = new.min_width;
                            min_changed = true;
                        }
                    }
                    if min_changed {
                        self.request_paint();
                    }
                    return;
                }
                let scale = new_total / old_total;
                let last_visible = self.columns.iter().rposition(|col| col.width > 0.0);
                let mut assigned = 0.0;
                for (index, (old, new)) in self.columns.iter_mut().zip(&columns).enumerate() {
                    old.min_width = new.min_width;
                    if old.width <= 0.0 {
                        continue;
                    }
                    if Some(index) == last_visible {
                        old.width = (new_total - assigned).max(0.0);
                    } else {
                        let scaled = (old.width * scale).round().max(0.0);
                        old.width = scaled;
                        assigned += scaled;
                    }
                }
                self.hover = None;
                self.hovered_divider = None;
                if !matches!(self.press, Some(Press::ColumnResize { .. })) {
                    self.press = None;
                }
                self.invalidation = WidgetInvalidation::Layout;
                return;
            }
        }
        if self.columns != columns {
            self.last_cell_click = None;
            self.columns = columns;
            self.column_widths_customized = false;
            self.hover = None;
            self.hovered_divider = None;
            self.press = None;
            self.invalidation = WidgetInvalidation::Layout;
        }
    }

    /// 替换完整行集。先校验拓扑，再按稳定身份保留展开状态、选中、焦点与滚动锚点。
    /// 被移除的行回到最近仍存在的祖先。成功后重建可见索引并标记重绘，保持静默。
    pub fn set_rows(&mut self, data: Vec<TreeGridRow>) -> Result<(), TreeGridError> {
        let mut rows = Rows::new(data)?;
        for row in &mut rows.entries {
            if let Some(old) = self
                .rows
                .get(row.data.id)
                .filter(|old| old.is_branch() && row.is_branch())
            {
                row.data.expanded = old.data.expanded;
            }
        }
        let recover = |id| self.rows.first_surviving_ancestor(id, &rows);
        let anchor = self
            .scroll_anchor()
            .and_then(|(id, offset)| Some((recover(id)?, offset)));
        self.selected = self.selected.and_then(recover);
        let previous_active = self.active;
        self.active = self.active.and_then(recover);
        self.rows = rows;
        self.last_cell_click = None;
        self.press = None;
        self.rebuild_visible(anchor, previous_active);
        Ok(())
    }

    /// 读取这一列的色标，不要求该行已展开或位于可见区域。
    pub fn cell_marker(&self, id: TreeGridRowId, column: usize) -> Option<super::ThemedMarker> {
        let (index, marker) = self.rows.get(id)?.data.marker?;
        (index == column).then_some(marker)
    }

    /// 读取分支展开状态；叶行或未知身份返回 None。
    pub fn is_expanded(&self, id: TreeGridRowId) -> Option<bool> {
        self.rows
            .get(id)
            .filter(|row| row.is_branch())
            .map(|row| row.data.expanded)
    }

    /// 静默切换分支，仅在状态变化时重建索引。折叠隐藏当前行时，选中及行焦点回到可见祖先。
    pub fn set_expanded(&mut self, id: TreeGridRowId, expanded: bool) -> bool {
        let Some(&index) = self.rows.by_id.get(&id) else {
            return false;
        };
        let row = &self.rows.entries[index];
        if !row.is_branch() || row.data.expanded == expanded {
            return false;
        }
        self.rows.entries[index].data.expanded = expanded;
        let row = &self.rows.entries[index];
        if row.visible_position.is_some() && !row.children.is_empty() {
            let anchor = self.scroll_anchor();
            self.press = None;
            self.rebuild_visible(anchor, self.active);
        } else {
            self.request_paint();
        }
        true
    }

    /// 当前单选身份。
    pub fn selected(&self) -> Option<TreeGridRowId> {
        self.selected
    }

    /// 当前导航所记住的行；表格失去键盘焦点后仍保留此身份。
    pub fn focused_row(&self) -> Option<TreeGridRowId> {
        self.active
    }

    /// 静默选中可见行，并滚动至该行。未知或被折叠隐藏的行无效，None 清除选择。
    pub fn set_selected(&mut self, id: Option<TreeGridRowId>) -> bool {
        if let Some(id) = id {
            let Some(position) = self.rows.position(id) else {
                return false;
            };
            self.set_active(Some(id));
            self.reveal(position);
        }
        let changed = self.selected != id;
        self.selected = id;
        if changed {
            self.request_paint();
        }
        changed
    }

    /// 禁用后退出输入和焦点链，取消临时按压。行与选择仍用于展示。
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            self.last_cell_click = None;
            self.press = None;
            self.hover = None;
            self.hovered_divider = None;
            self.pointer_inside = false;
            self.focused = false;
            self.focus_visible = false;
            self.request_paint();
        }
    }

    /// 当前已展开行数，包含视口之外的行。
    pub fn visible_row_count(&self) -> usize {
        self.rows.visible.len()
    }

    /// 可见索引的重建代次。滚动和视口尺寸变化不改变代次。
    pub fn visible_index_revision(&self) -> u64 {
        self.visible_index_revision
    }

    /// 最近一次实际 TreeGrid 绘制的行工作量。
    pub fn paint_stats(&self) -> TreeGridPaintStats {
        self.paint_stats.get()
    }

    /// 固定表头区域。
    pub fn header_bounds(&self) -> Rect {
        let bottom = (self.bounds.min.y + self.style.header_height).min(self.bounds.max.y);
        Rect::from_min_max(self.bounds.min, Vec2::new(self.bounds.max.x, bottom))
    }

    pub(super) fn header_content_bounds(&self) -> Rect {
        let header = self.header_bounds();
        Rect::from_min_max(
            header.min,
            Vec2::new(self.row_viewport().max.x, header.max.y),
        )
    }

    /// 返回当前冻结在左侧的前导列数量。
    pub fn frozen_columns(&self) -> usize {
        self.frozen_columns.min(self.columns.len())
    }

    /// 设置冻结在左侧的前导列数量（自动钳制到 `0..=columns.len()`）。
    pub fn set_frozen_columns(&mut self, count: usize) {
        let clamped = count.min(self.columns.len());
        if self.frozen_columns != clamped {
            self.frozen_columns = clamped;
            self.cancel_row_drag();
            self.hover = None;
            self.hovered_divider = None;
            let max_h = self.max_horizontal_scroll_offset();
            if self.h_offset > max_h {
                self.h_offset = max_h;
            }
            self.request_paint();
        }
    }

    /// 全部列宽之和（逻辑像素）。
    pub fn total_column_width(&self) -> f32 {
        self.columns.iter().map(|c| c.width).sum()
    }

    /// 当前冻结前导列的总宽度（逻辑像素）。
    pub fn frozen_column_width(&self) -> f32 {
        self.columns
            .iter()
            .take(self.frozen_columns())
            .map(|c| c.width)
            .sum()
    }

    /// 当前横向逻辑像素偏移。
    pub fn horizontal_scroll_offset(&self) -> f32 {
        self.h_offset
    }

    /// 当前视口的最大横向逻辑像素偏移。
    pub fn max_horizontal_scroll_offset(&self) -> f32 {
        (self.total_column_width() - self.row_viewport().width()).max(0.0)
    }

    /// 静默横向滚动并钳制到视口范围；非有限偏移忽略。仅偏移变化时标记重绘。
    pub fn set_horizontal_scroll_offset(&mut self, offset: f32) -> bool {
        if !offset.is_finite() {
            return false;
        }
        let next = offset.clamp(0.0, self.max_horizontal_scroll_offset());
        if next == self.h_offset {
            return false;
        }
        self.cancel_row_drag();
        self.h_offset = next;
        self.hover = None;
        self.hovered_divider = None;
        self.request_paint();
        true
    }

    pub(super) fn column_rects(&self, row: Rect) -> Vec<(usize, Rect)> {
        let frozen = self.frozen_columns();
        let mut rects = Vec::with_capacity(self.columns.len());
        let mut frozen_right = row.min.x;
        for (index, column) in self.columns.iter().enumerate().take(frozen) {
            if frozen_right >= row.max.x {
                break;
            }
            let right = (frozen_right + column.width).min(row.max.x);
            rects.push((
                index,
                Rect::from_min_max(Vec2::new(frozen_right, row.min.y), Vec2::new(right, row.max.y)),
            ));
            frozen_right = right;
        }
        let mut left = frozen_right - self.h_offset;
        for (index, column) in self.columns.iter().enumerate().skip(frozen) {
            let right = left + column.width;
            if right > frozen_right && left < row.max.x {
                let clipped_left = left.max(frozen_right);
                let clipped_right = right.min(row.max.x);
                if clipped_right > clipped_left {
                    rects.push((
                        index,
                        Rect::from_min_max(
                            Vec2::new(clipped_left, row.min.y),
                            Vec2::new(clipped_right, row.max.y),
                        ),
                    ));
                }
            }
            left = right;
            if left >= row.max.x {
                break;
            }
        }
        rects
    }

    /// 表头下方的滚动体，含滚动条占用的区域。
    pub fn body_bounds(&self) -> Rect {
        let top = (self.bounds.min.y + self.style.header_height).min(self.bounds.max.y);
        Rect::from_min_max(Vec2::new(self.bounds.min.x, top), self.bounds.max)
    }

    /// 查询落在表格本地滚动视口内的行矩形。祖先裁剪由 Scene 处理。
    pub fn row_bounds(&self, id: TreeGridRowId) -> Option<Rect> {
        let position = self.rows.position(id)?;
        if let Some(editor) = &self.inline
            && editor.row == Some(id)
        {
            return intersect(editor.root.bounds(), self.row_viewport());
        }
        intersect(self.row_rect(position), self.row_viewport())
    }

    /// 当前纵向逻辑像素偏移。
    pub fn scroll_offset(&self) -> f32 {
        self.offset
    }

    /// 当前视口的最大纵向逻辑像素偏移。
    pub fn max_scroll_offset(&self) -> f32 {
        (self.content_height() - self.body_bounds().height()).max(0.0)
    }

    /// 静默滚动并钳制到视口范围；非数值偏移忽略。仅偏移变化时标记重绘。
    pub fn set_scroll_offset(&mut self, offset: f32) -> bool {
        self.set_scroll_offset_internal(offset, true)
    }

    pub(super) fn set_scroll_offset_internal(&mut self, offset: f32, arrange_inline: bool) -> bool {
        if offset.is_nan() {
            return false;
        }
        let offset = offset.clamp(0.0, self.max_scroll_offset());
        if offset == self.offset {
            return false;
        }
        self.cancel_row_drag();
        self.offset = offset;
        self.hover = None;
        if arrange_inline && self.inline.is_some() {
            self.arrange_inline();
        }
        self.request_paint();
        true
    }

    fn content_height(&self) -> f32 {
        self.visible_row_count() as f32 * self.style.row_height
            + self.inline_shift(self.visible_row_count())
    }

    /// 返回当前排序状态 `(column_index, order)`；未排序时返回 `None`。
    pub fn sort_state(&self) -> Option<(usize, TreeGridSortOrder)> {
        self.sort.filter(|(_, order)| *order != TreeGridSortOrder::None)
    }

    /// 按指定列与方向执行同级稳定排序（数值感知 + 大小写不敏感）。
    pub fn set_sort(&mut self, column: usize, order: TreeGridSortOrder) {
        let next = if order == TreeGridSortOrder::None || column >= self.columns.len() {
            None
        } else {
            Some((column, order))
        };
        if self.sort != next {
            self.sort = next;
            let anchor = self.scroll_anchor();
            let previous_active = self.active;
            self.rebuild_visible(anchor, previous_active);
        }
    }

    /// 在指定列上循环切换排序：`None -> Ascending -> Descending -> None`。
    pub fn toggle_sort(&mut self, column: usize) -> TreeGridSortOrder {
        let next = match self.sort {
            Some((col, TreeGridSortOrder::Ascending)) if col == column => {
                TreeGridSortOrder::Descending
            }
            Some((col, TreeGridSortOrder::Descending)) if col == column => {
                TreeGridSortOrder::None
            }
            _ => TreeGridSortOrder::Ascending,
        };
        self.set_sort(column, next);
        next
    }

    /// 返回当前筛选关键字。
    pub fn filter(&self) -> &str {
        &self.filter
    }

    /// 设置大小写不敏感跨列筛选关键字；命中子行时自动保留其祖先路径。
    pub fn set_filter(&mut self, query: impl Into<String>) {
        let query = query.into();
        if self.filter != query {
            self.filter = query;
            let previous_active = self.active;
            self.rebuild_visible(None, previous_active);
            self.set_scroll_offset(0.0);
        }
    }

    /// 清空筛选关键字并恢复正常展开态。
    pub fn clear_filter(&mut self) {
        self.set_filter("");
    }

    fn rebuild_visible(
        &mut self,
        anchor: Option<(TreeGridRowId, f32)>,
        previous_active: Option<TreeGridRowId>,
    ) {
        self.rows.rebuild_visible_filtered(self.sort, &self.filter);
        self.visible_index_revision = self.visible_index_revision.wrapping_add(1);
        self.selected = self.selected.and_then(|id| self.rows.visible_ancestor(id));
        self.active = self.active.and_then(|id| self.rows.visible_ancestor(id));
        let offset = anchor
            .and_then(|(previous, inset)| {
                let id = self.rows.visible_ancestor(previous)?;
                let position = self.rows.position(id)?;
                let inset = if previous == id { inset } else { 0.0 };
                Some(position as f32 * self.style.row_height + inset)
            })
            .unwrap_or(self.offset);
        self.set_scroll_offset(offset);
        if self.active.is_none() && self.focused {
            self.active = self.selected.or_else(|| self.first_viewport_row());
        }
        if self.active != previous_active
            && let Some(position) = self.active.and_then(|id| self.rows.position(id))
        {
            self.reveal(position);
        }
        self.hover = None;
        if self.inline.is_some() {
            self.layout_inline();
            self.invalidation = WidgetInvalidation::Layout;
        } else {
            self.request_paint();
        }
    }

    fn first_viewport_row(&self) -> Option<TreeGridRowId> {
        let position = (self.offset / self.style.row_height) as usize;
        self.rows
            .at(position.min(self.visible_row_count().saturating_sub(1)))
            .map(|row| row.data.id)
    }

    fn scroll_anchor(&self) -> Option<(TreeGridRowId, f32)> {
        let id = self.first_viewport_row()?;
        let position = self.rows.position(id)?;
        Some((id, self.offset - position as f32 * self.style.row_height))
    }

    fn row_viewport(&self) -> Rect {
        let mut body = self.body_bounds();
        if self.max_scroll_offset() > 0.0 {
            body.max.x -= SCROLLBAR_WIDTH.min(body.width() * 0.25);
        }
        body
    }

    fn row_rect(&self, position: usize) -> Rect {
        let viewport = self.row_viewport();
        let y = viewport.min.y
            + (position as f32 * self.style.row_height - self.offset)
            + self.inline_shift(position);
        Rect::from_min_max(
            Vec2::new(viewport.min.x, y),
            Vec2::new(viewport.max.x, y + self.style.row_height),
        )
    }

    fn visible_range(&self, clip: Rect) -> Range<usize> {
        let viewport = self.row_viewport();
        let Some(clip) = intersect(viewport, clip) else {
            return 0..0;
        };
        let index = |y| (y - viewport.min.y + self.offset) / self.style.row_height;
        let shift = self.inline.as_ref().map_or(0., |editor| editor.height);
        let start = (index(clip.min.y - shift).floor() as usize).min(self.visible_row_count());
        let end = (index(clip.max.y).ceil() as usize).min(self.visible_row_count());
        start..end
    }

    fn reveal(&mut self, position: usize) {
        let top = position as f32 * self.style.row_height;
        let height = self.body_bounds().height();
        let bottom = top + self.style.row_height;
        if top < self.offset || height <= self.style.row_height {
            self.set_scroll_offset(top);
        } else if bottom > self.offset + height {
            self.set_scroll_offset(bottom - height);
        }
    }

    fn set_active(&mut self, id: Option<TreeGridRowId>) {
        if self.active != id {
            self.active = id;
            self.request_paint();
        }
    }

    fn request_paint(&mut self) {
        self.invalidation = self.invalidation.max(WidgetInvalidation::Paint);
    }
}

fn intersect(a: Rect, b: Rect) -> Option<Rect> {
    let rect = Rect::from_min_max(
        Vec2::new(a.min.x.max(b.min.x), a.min.y.max(b.min.y)),
        Vec2::new(a.max.x.min(b.max.x), a.max.y.min(b.max.y)),
    );
    (rect.width() > 0.0 && rect.height() > 0.0).then_some(rect)
}

fn contains(rect: Rect, point: Vec2) -> bool {
    rect.min.x <= point.x && point.x < rect.max.x && rect.min.y <= point.y && point.y < rect.max.y
}

impl Widget for TreeGrid {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        let width = self.columns.iter().map(|col| col.width as f64).sum::<f64>();
        Vec2::new(
            (width + SCROLLBAR_WIDTH as f64).min(f32::MAX as f64) as f32,
            self.style.header_height + PREFERRED_ROWS * self.style.row_height,
        )
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let preferred = self.preferred_size();
        let extent = |max: f32, fallback: f32| {
            if max.is_finite() {
                max.max(0.0)
            } else {
                fallback
            }
        };
        let size = Vec2::new(
            extent(max_size.x, preferred.x),
            extent(max_size.y, preferred.y),
        );
        let bounds = Rect::from_min_max(origin, origin + size);
        if bounds != self.bounds {
            self.bounds = bounds;
            self.hover = None;
            self.hovered_divider = None;
            self.press = None;
            self.request_paint();
        }
        self.set_scroll_offset(self.offset);
        self.layout_inline();
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        self.paint(renderer);
        if let Some(editor) = &self.inline {
            renderer.push_clip(self.body_bounds());
            renderer.draw_rect(editor.root.bounds(), Some(self.style.background), None);
            renderer.render_widget(editor.root.as_ref());
            renderer.pop_clip();
        }
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if let Some(editor) = &self.inline {
            visitor(editor.root.as_ref());
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if let Some(editor) = &mut self.inline {
            visitor(editor.root.as_mut());
        }
    }

    fn invalidation(&self) -> WidgetInvalidation {
        self.invalidation
    }

    fn mark_clean(&mut self) {
        self.invalidation = WidgetInvalidation::Clean;
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.marker_mode != theme.mode {
            self.marker_mode = theme.mode;
            self.request_paint();
        }
        if self.theme_managed {
            let next = TreeGridStyle::from_theme(theme).normalized();
            if next == self.style {
                return;
            }
            let layout_changed = next.row_height != self.style.row_height
                || next.header_height != self.style.header_height
                || next.indent != self.style.indent
                || next.cell_padding != self.style.cell_padding
                || next.font_size != self.style.font_size
                || next.font_role != self.style.font_role
                || next.header_weight != self.style.header_weight;
            if layout_changed {
                let anchor = self.scroll_anchor();
                self.style = next;
                self.hover = None;
                self.hovered_divider = None;
                self.press = None;
                if let Some((id, inset)) = anchor
                    && let Some(position) = self.rows.position(id)
                {
                    let row_height = self.style.row_height;
                    self.offset = position as f32 * row_height + inset.min(row_height - 1.0);
                }
                self.set_scroll_offset(self.offset);
                self.invalidation = WidgetInvalidation::Layout;
            } else {
                self.style = next;
                self.request_paint();
            }
        }
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if !self.inline_event(ctx, event) {
            self.handle_grid_event(ctx, event);
        }
    }

    fn widget_policy(&self) -> WidgetPolicy {
        WidgetPolicy {
            enabled: self.enabled,
            focus_policy: FocusPolicy::Strong,
            escape_cancels_pointer_capture: true,
            layout_support: LayoutSupport::Slot,
            ..WidgetPolicy::DEFAULT
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn as_surface(&self) -> Option<&dyn WidgetSurface> {
        Some(self)
    }

    fn as_surface_mut(&mut self) -> Option<&mut dyn WidgetSurface> {
        Some(self)
    }

    fn as_overlay(&self) -> Option<&dyn super::OverlayWidget> {
        Some(self)
    }

    fn as_bounded_semantics(&self) -> Option<&dyn BoundedSemanticsWidget> {
        Some(self)
    }

    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn BoundedSemanticsWidget> {
        Some(self)
    }
}

impl WidgetSurface for TreeGrid {
    fn collect_icon_requests(&self, collector: &mut crate::IconRequestCollector) {
        let editing = self.inline_position();
        for position in self.visible_range(collector.clip()) {
            if Some(position) == editing {
                continue;
            }
            if let Some(row) = self.rows.at(position)
                && row.data.icons.is_some()
            {
                let icons = self.row_icons(row, self.row_rect(position));
                if let Some((icon, bounds)) = icons.leading {
                    collector.request(icon, bounds);
                }
                if let Some((icon, bounds)) = icons.action {
                    collector.request(icon, paint::action_icon_rect(bounds));
                }
            }
        }
    }

    fn surface_paint_bounds(&self, _font_scale: f32) -> Option<Rect> {
        Some(self.bounds)
    }

    fn accepts_wheel_input(&self) -> bool {
        self.inline.is_none()
            && self.enabled
            && (self.focused
                || self.max_scroll_offset() > 0.0
                || self.max_horizontal_scroll_offset() > 0.0)
    }

    fn handle_scroll(&mut self, delta: Vec2) -> bool {
        if self.inline.is_some() || !self.enabled {
            return false;
        }
        let v_scrolled = delta.y.is_finite() && self.set_scroll_offset(self.offset + delta.y);
        let h_scrolled =
            delta.x.is_finite() && self.set_horizontal_scroll_offset(self.h_offset + delta.x);
        v_scrolled || h_scrolled
    }
}
