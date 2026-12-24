//! 树表键盘导航、指针确认与滚动条交互。

use math::{Rect, Vec2};

use crate::{
    CursorIcon, EventContext, FocusOrigin, PointerButton, PointerEvent, PointerEventKind, UiAction,
    UiActionKind, UiActionValue, UiEvent, UiEventKind, UiEventPhase, UiFocusEventKind, UiKey,
    UiKeyEvent, WidgetSurface,
};

use super::{RowState, TreeGrid, TreeGridRowId, contains};

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) struct RowHit {
    pub(super) id: TreeGridRowId,
    pub(super) part: RowPart,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum RowPart {
    Body,
    Disclosure,
    Action,
}

pub(super) enum Press {
    Row {
        hit: RowHit,
        cell: Option<(usize, Vec2)>,
        drag: Option<RowDrag>,
    },
    Scrollbar {
        grab_offset: f32,
    },
    ColumnResize {
        left: usize,
        right: usize,
        start_x: f32,
        start_left_width: f32,
        start_right_width: f32,
        was_customized: bool,
    },
}

const DIVIDER_HIT_HALF_WIDTH: f32 = 4.5;
const DOUBLE_CLICK_INTERVAL: std::time::Duration = std::time::Duration::from_millis(450);
const DRAG_THRESHOLD: f32 = 4.0;

fn within_click_distance(a: Vec2, b: Vec2) -> bool {
    let delta = a - b;
    delta.x * delta.x + delta.y * delta.y <= DRAG_THRESHOLD * DRAG_THRESHOLD
}

pub(super) struct RowDrag {
    start: Vec2,
    position: Option<Vec2>,
    preview: Rect,
    pub(super) label: String,
}

impl RowDrag {
    pub(super) fn preview_bounds(&self) -> Option<Rect> {
        let pointer = self.position?;
        Some(Rect::from_min_max(
            pointer + self.preview.min,
            pointer + self.preview.max,
        ))
    }

    fn follow(&mut self, scene_position: Vec2, position: Vec2) -> bool {
        if self.position.is_none() && within_click_distance(scene_position, self.start) {
            return false;
        }
        self.position = Some(position);
        true
    }
}

#[derive(Clone, Copy)]
pub(super) struct Scrollbar {
    pub(super) track: Rect,
    pub(super) thumb: Rect,
}

impl TreeGrid {
    pub(super) fn handle_grid_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if !self.enabled || ctx.phase() != UiEventPhase::Target {
            return;
        }
        match &event.kind {
            UiEventKind::Focus(focus) => {
                self.focused = focus.kind == UiFocusEventKind::In;
                self.focus_visible = self.focused && ctx.is_focus_visible();
                if self.focused {
                    let id = self
                        .active
                        .or(self.selected)
                        .or_else(|| self.first_viewport_row());
                    self.set_active(id);
                    if focus.origin != FocusOrigin::Pointer
                        && let Some(position) = id.and_then(|id| self.rows.position(id))
                    {
                        self.reveal(position);
                    }
                } else {
                    self.press = None;
                    self.last_cell_click = None;
                }
                ctx.request_paint();
            }
            UiEventKind::Pointer(pointer) => self.handle_pointer(ctx, *pointer),
            UiEventKind::Key(key) if ctx.is_focused() => {
                self.last_cell_click = None;
                self.handle_key(ctx, *key);
            }
            UiEventKind::Wheel(wheel) if ctx.is_focused() && wheel.delta.y != 0.0 => {
                self.last_cell_click = None;
                self.handle_scroll(wheel.delta);
                ctx.stop_propagation();
            }
            _ => {}
        }
    }

    fn handle_key(&mut self, ctx: &mut EventContext<'_>, key: UiKeyEvent) {
        if !matches!(
            key.key,
            UiKey::ArrowUp
                | UiKey::ArrowDown
                | UiKey::Home
                | UiKey::End
                | UiKey::PageUp
                | UiKey::PageDown
                | UiKey::ArrowLeft
                | UiKey::ArrowRight
                | UiKey::Enter
        ) {
            return;
        }
        ctx.stop_propagation();
        if !self.focus_visible {
            self.focus_visible = true;
            self.request_paint();
        }
        let Some(position) = self
            .active
            .or_else(|| self.first_viewport_row())
            .and_then(|id| self.rows.position(id))
        else {
            return;
        };
        let row = self
            .rows
            .at(position)
            .expect("active row has a visible position");
        let id = row.data.id;
        let last = self.visible_row_count() - 1;
        let page = (self.body_bounds().height() / self.style.row_height)
            .floor()
            .max(1.0) as usize;
        let destination = match key.key {
            UiKey::ArrowUp => position.saturating_sub(1),
            UiKey::ArrowDown => (position + 1).min(last),
            UiKey::Home => 0,
            UiKey::End => last,
            UiKey::PageUp => position.saturating_sub(page),
            UiKey::PageDown => position.saturating_add(page).min(last),
            UiKey::ArrowLeft if row.is_branch() && row.data.expanded => {
                self.reveal(position);
                self.toggle(ctx, id, false);
                return;
            }
            UiKey::ArrowLeft => {
                let Some(parent) = row.data.parent.and_then(|id| self.rows.position(id)) else {
                    return;
                };
                parent
            }
            UiKey::ArrowRight if row.is_branch() && !row.data.expanded => {
                self.reveal(position);
                self.toggle(ctx, id, true);
                return;
            }
            UiKey::ArrowRight => {
                let Some(child) = row.children.first() else {
                    return;
                };
                self.rows.entries[*child]
                    .visible_position
                    .unwrap_or(position)
            }
            UiKey::Enter => {
                self.emit_selection(ctx, id);
                if key.repeat_count <= 1 {
                    ctx.emit_action_value(UiActionKind::Activated, self.row_action_value(id));
                }
                return;
            }
            _ => return,
        };
        if let Some(row) = self.rows.at(destination) {
            self.emit_selection(ctx, row.data.id);
        }
    }

    fn handle_pointer(&mut self, ctx: &mut EventContext<'_>, pointer: PointerEvent) {
        let point = pointer.position;
        let scene_point = ctx.scene_position(point);
        match pointer.kind {
            PointerEventKind::Enter | PointerEventKind::Move => {
                if let Some(Press::Row { cell, .. }) = &mut self.press
                    && cell.is_some_and(|(_, start)| !within_click_distance(start, scene_point))
                {
                    *cell = None;
                }
                if pointer.kind == PointerEventKind::Enter {
                    self.pointer_inside = true;
                }
                if let Some(Press::ColumnResize {
                    left,
                    right,
                    start_x,
                    start_left_width,
                    start_right_width,
                    ..
                }) = self.press
                {
                    self.resize_column_pair(
                        left,
                        right,
                        start_left_width,
                        start_right_width,
                        point.x - start_x,
                    );
                    ctx.set_cursor_icon(CursorIcon::EwResize);
                    ctx.stop_propagation();
                } else if let Some(Press::Scrollbar { grab_offset }) = self.press {
                    self.drag_scrollbar(point.y, grab_offset);
                    ctx.set_cursor_icon(CursorIcon::Grabbing);
                } else if let Some(Press::Row {
                    drag: Some(drag), ..
                }) = &mut self.press
                    && drag.follow(scene_point, point)
                {
                    self.set_hover(None);
                    self.set_hovered_divider(None);
                    self.request_paint();
                    ctx.set_cursor_icon(CursorIcon::Grabbing);
                    ctx.stop_propagation();
                } else if self.pointer_inside {
                    if let Some((left, _)) = self.divider_hit(point) {
                        self.set_hover(None);
                        self.set_hovered_divider(Some(left));
                        ctx.set_cursor_icon(CursorIcon::EwResize);
                    } else {
                        self.set_hovered_divider(None);
                        self.set_hover(self.row_hit(point));
                        if self.hover.is_some_and(|hit| hit.part != RowPart::Body)
                            || self
                                .scrollbar()
                                .is_some_and(|bar| contains(bar.track, point))
                        {
                            ctx.set_cursor_icon(CursorIcon::Pointer);
                        }
                    }
                }
            }
            PointerEventKind::Leave => {
                // 边界事件也反映祖先裁剪和覆盖层。捕获后的释放仍可送达，
                // 因而不能仅凭自身矩形确认。
                self.pointer_inside = false;
                self.last_cell_click = None;
                self.set_hover(None);
                if !matches!(self.press, Some(Press::ColumnResize { .. })) {
                    self.set_hovered_divider(None);
                }
            }
            PointerEventKind::Cancel => {
                self.last_cell_click = None;
                if let Some(Press::ColumnResize {
                    left,
                    right,
                    start_left_width,
                    start_right_width,
                    was_customized,
                    ..
                }) = self.press.take()
                {
                    if let Some(col) = self.columns.get_mut(left) {
                        col.width = start_left_width;
                    }
                    if let Some(col) = self.columns.get_mut(right) {
                        col.width = start_right_width;
                    }
                    self.column_widths_customized = was_customized;
                }
                self.set_hover(None);
                self.set_hovered_divider(None);
                ctx.release_pointer();
                self.request_paint();
            }
            PointerEventKind::Down if pointer.button == PointerButton::Primary => {
                self.pointer_inside = true;
                if let Some((left, right)) = self.divider_hit(point) {
                    self.press = Some(Press::ColumnResize {
                        left,
                        right,
                        start_x: point.x,
                        start_left_width: self.columns[left].width,
                        start_right_width: self.columns[right].width,
                        was_customized: self.column_widths_customized,
                    });
                    self.set_hover(None);
                    self.set_hovered_divider(Some(left));
                    ctx.set_cursor_icon(CursorIcon::EwResize);
                    ctx.capture_pointer();
                    self.request_paint();
                    ctx.stop_propagation();
                    return;
                } else if contains(self.header_bounds(), point) {
                    let clicked_column = self
                        .column_rects(self.row_viewport())
                        .find(|(_, rect)| point.x >= rect.min.x && point.x < rect.max.x)
                        .map(|(index, _)| index);
                    if let Some(column) = clicked_column {
                        self.last_cell_click = None;
                        self.toggle_sort(column);
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                    return;
                } else if let Some(bar) = self.scrollbar().filter(|bar| contains(bar.track, point))
                {
                    let grab_offset = if contains(bar.thumb, point) {
                        point.y - bar.thumb.min.y
                    } else {
                        bar.thumb.height() * 0.5
                    };
                    self.press = Some(Press::Scrollbar { grab_offset });
                    self.drag_scrollbar(point.y, grab_offset);
                    ctx.set_cursor_icon(CursorIcon::Grabbing);
                } else if let Some(hit) = self.row_hit(point) {
                    self.set_hover(Some(hit));
                    if hit.part == RowPart::Action {
                        self.last_cell_click = None;
                        ctx.stop_propagation();
                    }
                    let drag = self.row_drag_handler.as_ref().and_then(|handler| {
                        if hit.part != RowPart::Body {
                            return None;
                        }
                        let label = handler.drag_label(hit.id)?;
                        Some(RowDrag {
                            start: scene_point,
                            position: None,
                            preview: handler.drag_preview_rect(label, self.style.font_size),
                            label: label.to_owned(),
                        })
                    });
                    let cell = self
                        .activation_column(point)
                        .map(|index| (index, scene_point));
                    self.press = Some(Press::Row { hit, cell, drag });
                } else {
                    self.last_cell_click = None;
                    return;
                }
                ctx.capture_pointer();
                self.request_paint();
            }
            PointerEventKind::Up if pointer.button == PointerButton::Primary => {
                let press = self.press.take();
                let previous = self.last_cell_click.take();
                ctx.release_pointer();
                if press.is_some() {
                    self.request_paint();
                }
                match press {
                    Some(Press::ColumnResize {
                        left,
                        right,
                        start_x,
                        start_left_width,
                        start_right_width,
                        ..
                    }) => {
                        self.resize_column_pair(
                            left,
                            right,
                            start_left_width,
                            start_right_width,
                            point.x - start_x,
                        );
                        let hovered = self
                            .pointer_inside
                            .then(|| self.divider_hit(point).map(|(index, _)| index))
                            .flatten();
                        self.set_hovered_divider(hovered);
                        if hovered.is_some() {
                            ctx.set_cursor_icon(CursorIcon::EwResize);
                        }
                        ctx.stop_propagation();
                    }
                    Some(Press::Scrollbar { grab_offset }) => {
                        self.drag_scrollbar(point.y, grab_offset)
                    }
                    Some(Press::Row {
                        hit,
                        drag: Some(drag),
                        ..
                    }) if drag.position.is_some() => {
                        if let Some(handler) = &mut self.row_drag_handler {
                            handler.drop_row(hit.id, scene_point, pointer.modifiers);
                        }
                        ctx.stop_propagation();
                    }
                    Some(Press::Row { hit, cell, .. })
                        if self.pointer_inside && Some(hit) == self.row_hit(point) =>
                    {
                        if hit.part == RowPart::Action {
                            if let Some((key, _)) = self
                                .rows
                                .get(hit.id)
                                .and_then(|row| row.data.icons.as_ref()?.action.as_ref())
                            {
                                let value = self.keyed_row_action(hit.id, Some(key.clone()));
                                ctx.emit_action_value(UiActionKind::Activated, value);
                            }
                            ctx.stop_propagation();
                        } else if hit.part == RowPart::Disclosure {
                            if let Some(expanded) = self.is_expanded(hit.id) {
                                self.toggle(ctx, hit.id, !expanded);
                            }
                        } else {
                            self.emit_selection(ctx, hit.id);
                            if let Some((column, start)) = cell
                                && within_click_distance(start, scene_point)
                                && self.activation_column(point) == Some(column)
                            {
                                let now = web_time::Instant::now();
                                if previous.is_some_and(|(id, col, at, time)| {
                                    id == hit.id
                                        && col == column
                                        && within_click_distance(at, scene_point)
                                        && now.saturating_duration_since(time)
                                            <= DOUBLE_CLICK_INTERVAL
                                }) {
                                    let value = self.keyed_row_action(
                                        hit.id,
                                        self.columns[column].double_click_key.clone(),
                                    );
                                    ctx.emit_action_value(UiActionKind::Activated, value);
                                } else {
                                    self.last_cell_click = Some((hit.id, column, scene_point, now));
                                }
                            }
                        }
                        ctx.request_focus();
                    }
                    _ => {}
                }
            }
            PointerEventKind::Down => self.last_cell_click = None,
            _ => {}
        }
    }

    fn activation_column(&self, point: Vec2) -> Option<usize> {
        self.column_rects(self.row_viewport())
            .find_map(|(index, bounds)| {
                (self.columns[index].double_click_key.is_some() && contains(bounds, point))
                    .then_some(index)
            })
    }

    fn set_hover(&mut self, hover: Option<RowHit>) {
        if self.hover != hover {
            self.hover = hover;
            self.request_paint();
        }
    }

    fn set_hovered_divider(&mut self, divider: Option<usize>) {
        if self.hovered_divider != divider {
            self.hovered_divider = divider;
            self.request_paint();
        }
    }

    fn divider_hit(&self, point: Vec2) -> Option<(usize, usize)> {
        let content = self.header_content_bounds();
        if point.y < content.min.y || point.y >= content.max.y {
            return None;
        }
        let visible: Vec<(usize, Rect)> = self
            .column_rects(content)
            .filter(|(_, rect)| rect.width() > 0.0)
            .collect();
        let mut best: Option<(f32, usize, usize)> = None;
        for pair in visible.windows(2) {
            let (left, left_rect) = pair[0];
            let (right, _) = pair[1];
            let distance = (point.x - left_rect.max.x).abs();
            if distance <= DIVIDER_HIT_HALF_WIDTH
                && best.is_none_or(|(best_distance, _, _)| distance < best_distance)
            {
                best = Some((distance, left, right));
            }
        }
        best.map(|(_, left, right)| (left, right))
    }

    fn resize_column_pair(
        &mut self,
        left: usize,
        right: usize,
        start_left_width: f32,
        start_right_width: f32,
        delta: f32,
    ) {
        if !delta.is_finite() {
            return;
        }
        let total = start_left_width + start_right_width;
        let mut min_left = self.columns[left].min_width.min(start_left_width);
        let mut min_right = self.columns[right].min_width.min(start_right_width);
        if min_left + min_right > total {
            let scale = if total > 0.0 {
                total / (min_left + min_right)
            } else {
                0.0
            };
            min_left *= scale;
            min_right *= scale;
        }
        let max_left = (total - min_right).max(min_left);
        let new_left = (start_left_width + delta).clamp(min_left, max_left);
        let new_right = (total - new_left).max(0.0);
        if (self.columns[left].width - new_left).abs() > f32::EPSILON
            || (self.columns[right].width - new_right).abs() > f32::EPSILON
        {
            self.columns[left].width = new_left;
            self.columns[right].width = new_right;
            self.column_widths_customized = true;
            self.request_paint();
        }
    }

    fn row_hit(&self, point: Vec2) -> Option<RowHit> {
        let viewport = self.row_viewport();
        if !contains(viewport, point) {
            return None;
        }
        let position = ((point.y - viewport.min.y + self.offset) / self.style.row_height) as usize;
        let row = self.rows.at(position)?;
        let rect = self.row_rect(position);
        let part = if row.is_branch()
            && self
                .disclosure_bounds(row, rect)
                .is_some_and(|bounds| contains(bounds, point))
        {
            RowPart::Disclosure
        } else if self
            .action_bounds(row, rect)
            .is_some_and(|bounds| contains(bounds, point))
        {
            RowPart::Action
        } else {
            RowPart::Body
        };
        Some(RowHit {
            id: row.data.id,
            part,
        })
    }

    /// 命中和绘制共用首列右边界。窄列优先保留展开按钮，不让两个点击目标重叠。
    pub(super) fn action_bounds(&self, row: &RowState, rect: Rect) -> Option<Rect> {
        row.data.icons.as_ref()?.action.as_ref()?;
        let disclosure = self.disclosure_bounds(row, rect)?;
        let size = rect.height().min(22.);
        let right = rect.min.x + self.columns.first()?.width.min(rect.width()) - 3.;
        let top = (rect.min.y + rect.max.y - size) * 0.5;
        (right - size >= disclosure.max.x)
            .then(|| Rect::from_min_max(Vec2::new(right - size, top), Vec2::new(right, top + size)))
    }

    pub(super) fn disclosure_bounds(&self, row: &RowState, row_rect: Rect) -> Option<Rect> {
        let width = self.columns.first()?.width.min(row_rect.width());
        if width <= 0.0 {
            return None;
        }
        let size = self.style.row_height.min(16.0).min(width);
        let limit = (width - size - self.style.cell_padding).max(0.0);
        let indent = (row.depth as f32 * self.style.indent).min(limit * 0.5);
        let left = row_rect.min.x + indent + self.style.cell_padding.min(limit);
        Some(Rect::from_min_max(
            Vec2::new(left, row_rect.min.y),
            Vec2::new(left + size, row_rect.max.y),
        ))
    }

    pub(super) fn scrollbar(&self) -> Option<Scrollbar> {
        let body = self.body_bounds();
        let max = self.max_scroll_offset();
        if max <= 0.0 || body.height() <= 0.0 || body.width() <= 0.0 {
            return None;
        }
        let track = Rect::from_min_max(Vec2::new(self.row_viewport().max.x, body.min.y), body.max);
        let thumb_height = (track.height() * track.height() / self.content_height())
            .max((track.height() * 0.5).min(24.0));
        let y = track.min.y + (self.offset / max) * (track.height() - thumb_height);
        Some(Scrollbar {
            track,
            thumb: Rect::from_min_max(
                Vec2::new(track.min.x, y),
                Vec2::new(track.max.x, y + thumb_height),
            ),
        })
    }

    fn drag_scrollbar(&mut self, y: f32, grab_offset: f32) {
        if let Some(bar) = self.scrollbar() {
            let travel = bar.track.height() - bar.thumb.height();
            if travel > 0.0 {
                self.set_scroll_offset(
                    (y - bar.track.min.y - grab_offset) / travel * self.max_scroll_offset(),
                );
            }
        }
    }

    fn emit_selection(&mut self, ctx: &mut EventContext<'_>, id: TreeGridRowId) {
        if self.set_selected(Some(id)) {
            ctx.emit_action_value(UiActionKind::SelectionChanged, self.row_action_value(id));
        }
    }

    fn toggle(&mut self, ctx: &mut EventContext<'_>, id: TreeGridRowId, expanded: bool) {
        for action in self.expansion_actions(id, expanded) {
            ctx.emit_action_value(action.kind, action.value);
        }
    }

    pub(super) fn expansion_actions(&mut self, id: TreeGridRowId, expanded: bool) -> Vec<UiAction> {
        let selected = self.selected;
        if !self.set_expanded(id, expanded) {
            return Vec::new();
        }
        let kind = if expanded {
            UiActionKind::Expanded
        } else {
            UiActionKind::Collapsed
        };
        let mut actions = vec![UiAction::new(self.id, kind).with_value(self.row_action_value(id))];
        if self.selected != selected
            && let Some(id) = self.selected
        {
            actions.push(
                UiAction::new(self.id, UiActionKind::SelectionChanged)
                    .with_value(self.row_action_value(id)),
            );
        }
        actions
    }

    pub(super) fn row_action_value(&self, id: TreeGridRowId) -> UiActionValue {
        self.keyed_row_action(id, None)
    }

    fn keyed_row_action(&self, id: TreeGridRowId, key: Option<String>) -> UiActionValue {
        UiActionValue::Item {
            index: self
                .rows
                .position(id)
                .expect("only visible rows emit actions"),
            id,
            key,
        }
    }
}
