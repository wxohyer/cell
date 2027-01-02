use super::layout::{
    SplitDrag, SplitterGrab, ViewDrag, ViewDragCandidate, ViewDragOutcome, ViewDropTarget,
    ViewDropVisual, drop_bounds, rect_contains, set_split_ratio,
};
use super::model::{ViewDropDirection, ViewSplitAxis, ViewTransferKind, ViewTransferRequest};
use super::state::ViewGridGestureState;
use super::WorkbenchViewGrid;
use eui::{
    CursorIcon, EventContext, FocusOrigin, PointerButton, PointerEventKind, TabId, TabPage,
    UiActionKind, UiActionValue, UiDockRegion, UiEvent, UiEventKind, UiEventPhase,
    UiFocusEventKind, UiKey, UiSelectionKey,
};
use math::Vec2;

impl WorkbenchViewGrid {
    pub(super) fn emit_group_activation(&mut self, index: usize, ctx: &mut EventContext<'_>) {
        let group = &self.model.groups[index];
        if self.model.active_group.as_deref() == Some(group.key.as_str()) {
            return;
        }
        let selection = group.tabs.active_key().map(str::to_owned);
        let selected_index = group
            .tabs
            .pages()
            .iter()
            .position(|page| Some(page.id()) == group.tabs.active())
            .unwrap_or(0);
        self.model.active_group = Some(group.key.clone());
        self.dirty = true;
        ctx.request_paint();
        if let Some(key) = selection {
            ctx.emit_action_value(
                UiActionKind::SelectionChanged,
                UiActionValue::Selection {
                    index: selected_index,
                    key: Some(UiSelectionKey::Text(key)),
                },
            );
        }
    }

    pub(super) fn sync_dragged_tab_visuals(&mut self) {
        let active_drag = self
            .gesture
            .active_view_drag()
            .map(|drag| (drag.group.clone(), drag.tab));
        for group in &mut self.model.groups {
            let tab = active_drag
                .as_ref()
                .filter(|(group_key, _)| *group_key == group.key)
                .map(|(_, tab)| *tab);
            group.tabs.set_dragged_tab(tab);
        }
    }

    pub(super) fn cancel_interactions(&mut self) {
        self.gesture = ViewGridGestureState::Idle;
        self.geometry.drop_target = None;
        self.hovered_splitter = None;
        self.sync_dragged_tab_visuals();
        self.dirty = true;
    }

    pub(super) fn update_splitter_drag(
        &mut self,
        position: Vec2,
        kind: PointerEventKind,
    ) -> Option<(UiDockRegion, f32)> {
        let hovered = self
            .geometry
            .splitters
            .iter()
            .find(|splitter| {
                !matches!(kind, PointerEventKind::Leave | PointerEventKind::Cancel)
                    && rect_contains(splitter.hit, position)
            })
            .copied();
        let hovered_id = hovered.map(|splitter| splitter.split_id);
        if self.hovered_splitter != hovered_id {
            self.hovered_splitter = hovered_id;
            self.dirty = true;
        }
        let drag = match kind {
            PointerEventKind::Down => {
                self.gesture = match hovered {
                    Some(splitter) => ViewGridGestureState::DraggingSplitter(SplitDrag {
                        split_id: splitter.split_id,
                        axis: splitter.axis,
                        grab: SplitterGrab {
                            pointer_start: splitter.axis.coord(position),
                            ratio_start: splitter.ratio,
                        },
                    }),
                    None => ViewGridGestureState::Idle,
                };
                self.dirty = true;
                return None;
            }
            PointerEventKind::Move => self.gesture.active_split_drag()?,
            PointerEventKind::Up => {
                self.dirty = true;
                self.gesture.take_split_drag()?
            }
            PointerEventKind::Cancel => {
                if self.gesture.is_dragging_splitter() {
                    self.gesture = ViewGridGestureState::Idle;
                }
                self.dirty = true;
                return None;
            }
            PointerEventKind::Enter | PointerEventKind::Leave => return None,
        };
        let splitter = self
            .geometry
            .splitters
            .iter()
            .find(|splitter| splitter.split_id == drag.split_id)?;
        let (ratio, size) = drag.axis.dragged_geometry(
            splitter.outer,
            splitter.visual,
            position,
            drag.grab,
            self.style.min_group_size,
        );
        if drag.axis.hit_after_resize(
            splitter.hit,
            position,
            size - drag.axis.coord(splitter.visual.min),
        ) {
            self.hovered_splitter = Some(drag.split_id);
        } else if self.hovered_splitter == Some(drag.split_id) {
            self.hovered_splitter = None;
        }
        if !set_split_ratio(self.model.root.as_mut()?, drag.split_id, ratio) {
            return None;
        }
        let region = match drag.axis {
            ViewSplitAxis::Horizontal => UiDockRegion::Left,
            ViewSplitAxis::Vertical => UiDockRegion::Top,
        };
        self.invalidate_layout();
        Some((region, size))
    }

    pub(super) fn update_view_drag(
        &mut self,
        target: eui::WidgetId,
        kind: PointerEventKind,
        position: Vec2,
        copy: bool,
    ) -> ViewDragOutcome {
        match kind {
            PointerEventKind::Down => {
                let Some(group_index) = self.group_index_by_tabs(target) else {
                    return ViewDragOutcome::None;
                };
                if self.model.groups[group_index]
                    .tabs
                    .close_button_at(position)
                    .is_some()
                {
                    return ViewDragOutcome::None;
                }
                let Some((_, tab)) = self.model.groups[group_index].tabs.tab_at(position) else {
                    return ViewDragOutcome::None;
                };
                let tab_bounds = self.model.groups[group_index].tabs.tab_bounds(tab);
                let tab_size = tab_bounds
                    .map(|rect| rect.size())
                    .filter(|size| size.x > 1.0 && size.y > 1.0)
                    .unwrap_or(Vec2::new(140.0, self.style.tabs.tab_bar_height));
                let grab_offset = tab_bounds
                    .map(|rect| {
                        Vec2::new(
                            (position.x - rect.min.x).clamp(0.0, tab_size.x),
                            (position.y - rect.min.y).clamp(0.0, tab_size.y),
                        )
                    })
                    .unwrap_or(Vec2::new(tab_size.x * 0.5, tab_size.y * 0.5));
                self.gesture = ViewGridGestureState::PendingViewDrag(ViewDragCandidate {
                    group: self.model.groups[group_index].key.clone(),
                    tab,
                    origin: position,
                    grab_offset,
                    tab_size,
                });
                ViewDragOutcome::None
            }
            PointerEventKind::Move => {
                if !self.gesture.is_dragging_view()
                    && let Some(candidate) = self.gesture.view_drag_candidate()
                    && (position - candidate.origin).length_squared()
                        >= self.style.drag_threshold * self.style.drag_threshold
                {
                    self.gesture = ViewGridGestureState::DraggingView(ViewDrag {
                        group: candidate.group.clone(),
                        tab: candidate.tab,
                        position,
                        grab_offset: candidate.grab_offset,
                        tab_size: candidate.tab_size,
                        copy,
                    });
                    self.sync_dragged_tab_visuals();
                }
                if let Some(drag) = self.gesture.active_view_drag_mut() {
                    drag.position = position;
                    drag.copy = copy;
                    self.geometry.drop_target = self.drop_target_at(position, copy);
                    self.dirty = true;
                }
                ViewDragOutcome::None
            }
            PointerEventKind::Up => {
                if !self.gesture.is_dragging_view()
                    && let Some(candidate) = self.gesture.view_drag_candidate()
                    && (position - candidate.origin).length_squared()
                        >= self.style.drag_threshold * self.style.drag_threshold
                {
                    self.gesture = ViewGridGestureState::DraggingView(ViewDrag {
                        group: candidate.group.clone(),
                        tab: candidate.tab,
                        position,
                        grab_offset: candidate.grab_offset,
                        tab_size: candidate.tab_size,
                        copy,
                    });
                    self.geometry.drop_target = self.drop_target_at(position, copy);
                }
                let drag = self.gesture.take_view_drag();
                let target = self.geometry.drop_target.take();
                self.sync_dragged_tab_visuals();
                let outcome = match (drag, target) {
                    (Some(drag), Some(target)) if copy => {
                        if let Some(view) = self.view_key_for_tab(&drag.group, drag.tab) {
                            self.model.pending_transfer = Some(ViewTransferRequest {
                                kind: ViewTransferKind::Copy,
                                view,
                                source_group: drag.group,
                                target_group: Some(target.group),
                                direction: target.direction,
                                index: target.index,
                            });
                            ViewDragOutcome::TransferRequested
                        } else {
                            ViewDragOutcome::None
                        }
                    }
                    (Some(drag), Some(target)) => {
                        if self.perform_drop(drag, target) {
                            ViewDragOutcome::Moved
                        } else {
                            ViewDragOutcome::None
                        }
                    }
                    (Some(drag), None) if !rect_contains(self.geometry.bounds, position) => {
                        if let Some(view) = self.view_key_for_tab(&drag.group, drag.tab) {
                            self.model.pending_transfer = Some(ViewTransferRequest {
                                kind: ViewTransferKind::Float,
                                view,
                                source_group: drag.group,
                                target_group: None,
                                direction: ViewDropDirection::Center,
                                index: 0,
                            });
                            ViewDragOutcome::TransferRequested
                        } else {
                            ViewDragOutcome::None
                        }
                    }
                    _ => ViewDragOutcome::None,
                };
                self.gesture = ViewGridGestureState::Idle;
                self.dirty = true;
                outcome
            }
            PointerEventKind::Cancel => {
                self.gesture = ViewGridGestureState::Idle;
                self.geometry.drop_target = None;
                self.sync_dragged_tab_visuals();
                self.dirty = true;
                ViewDragOutcome::None
            }
            PointerEventKind::Enter | PointerEventKind::Leave => ViewDragOutcome::None,
        }
    }

    pub(super) fn drop_target_at(&self, position: Vec2, copy: bool) -> Option<ViewDropTarget> {
        let group = self
            .model
            .groups
            .iter()
            .find(|group| rect_contains(group.bounds, position))?;
        let active_drag = self.gesture.active_view_drag();
        let drag_source = active_drag.and_then(|drag| {
            let group_index = self.group_index(&drag.group)?;
            let pages = self.model.groups[group_index].tabs.pages();
            let pos = pages.iter().position(|page| page.id() == drag.tab)?;
            Some((drag.group.as_str(), pos, pages[pos].is_pinned()))
        });
        let bar = group.tabs.tab_bar_bounds();
        if rect_contains(bar, position) {
            let pages = group.tabs.pages();
            // VS Code-aligned midpoint insertion: before tab i if pointer is left of its center.
            let mut raw_index = pages.len();
            for (index, page) in pages.iter().enumerate() {
                if let Some(tab_rect) = group.tabs.tab_bounds(page.id()) {
                    let mid_x = (tab_rect.min.x + tab_rect.max.x) * 0.5;
                    if position.x < mid_x {
                        raw_index = index;
                        break;
                    }
                }
            }
            // Respect pinned-tab boundary so non-pinned tabs stay right of pinned tabs.
            let pinned_count = pages.iter().take_while(|page| page.is_pinned()).count();
            let dragged_is_pinned = drag_source.is_some_and(|(_, _, pinned)| pinned);
            let index = if dragged_is_pinned {
                raw_index.min(pinned_count)
            } else {
                raw_index.max(pinned_count)
            };
            // Suppress no-op insertion line when dropping at the dragged tab's current slot.
            if !copy
                && let Some((src_group, src_index, _)) = drag_source
                && src_group == group.key
                && (index == src_index || index == src_index + 1)
            {
                return None;
            }
            let raw_x = if pages.is_empty() {
                bar.min.x + 2.0
            } else if index == 0 {
                group
                    .tabs
                    .tab_bounds(pages[0].id())
                    .map(|rect| rect.min.x)
                    .unwrap_or(bar.min.x + 2.0)
            } else if index >= pages.len() {
                group
                    .tabs
                    .tab_bounds(pages[pages.len() - 1].id())
                    .map(|rect| rect.max.x)
                    .unwrap_or(bar.max.x - 2.0)
            } else {
                let prev_max = group
                    .tabs
                    .tab_bounds(pages[index - 1].id())
                    .map(|rect| rect.max.x);
                let next_min = group
                    .tabs
                    .tab_bounds(pages[index].id())
                    .map(|rect| rect.min.x);
                match (prev_max, next_min) {
                    (Some(a), Some(b)) => (a + b) * 0.5,
                    (Some(a), None) => a,
                    (None, Some(b)) => b,
                    (None, None) => bar.min.x + 2.0,
                }
            };
            let x = raw_x.clamp(bar.min.x + 1.5, (bar.max.x - 1.5).max(bar.min.x + 1.5));
            let y_min = bar.min.y + self.style.tabs.tab_vertical_inset.max(1.0);
            let y_max = (bar.max.y - 1.0).max(y_min + 4.0);
            return Some(ViewDropTarget {
                group: group.key.clone(),
                direction: ViewDropDirection::Center,
                index,
                visual: ViewDropVisual::TabInsertion { x, y_min, y_max },
            });
        }
        let bounds = group.tabs.content_bounds();
        if !rect_contains(bounds, position) {
            return None;
        }
        let nx = ((position.x - bounds.min.x) / bounds.width().max(1.0)).clamp(0.0, 1.0);
        let ny = ((position.y - bounds.min.y) / bounds.height().max(1.0)).clamp(0.0, 1.0);
        let candidates = [
            (nx, ViewDropDirection::Left),
            (1.0 - nx, ViewDropDirection::Right),
            (ny, ViewDropDirection::Top),
            (1.0 - ny, ViewDropDirection::Bottom),
        ];
        let (distance, direction) = candidates
            .into_iter()
            .min_by(|left, right| left.0.total_cmp(&right.0))?;
        let direction = if distance <= 0.25 {
            direction
        } else {
            ViewDropDirection::Center
        };
        if !copy
            && let Some((src_group, _, _)) = drag_source
            && src_group == group.key
            && (direction == ViewDropDirection::Center || group.tabs.len() <= 1)
        {
            return None;
        }
        let drop_rect = drop_bounds(bounds, direction);
        Some(ViewDropTarget {
            group: group.key.clone(),
            direction,
            index: group.tabs.len(),
            visual: ViewDropVisual::SplitRegion(drop_rect),
        })
    }

    pub(super) fn perform_drop(&mut self, drag: ViewDrag, target: ViewDropTarget) -> bool {
        let Some(source_index) = self.group_index(&drag.group) else {
            return false;
        };
        let view_key = self.model.groups[source_index]
            .tabs
            .pages()
            .iter()
            .find(|page| page.id() == drag.tab)
            .and_then(TabPage::key)
            .map(str::to_owned);
        let Some(view_key) = view_key else {
            return false;
        };
        if target.direction == ViewDropDirection::Center {
            return self.move_view(&view_key, &target.group, target.index);
        }
        if drag.group == target.group && self.model.groups[source_index].tabs.len() <= 1 {
            return false;
        }
        let Some(page) = self.model.groups[source_index].tabs.take_page(drag.tab) else {
            return false;
        };
        let source_empty = self.model.groups[source_index].tabs.is_empty();
        if source_empty && drag.group != target.group {
            self.remove_empty_group(&drag.group);
        }
        let new_group = self.allocate_group_key();
        if !self.split_group(&target.group, &new_group, target.direction, 0.5) {
            if let Some(index) = self.group_index(&drag.group) {
                self.model.groups[index].tabs.push_page(page);
            }
            return false;
        }
        let index = self.group_index(&new_group).unwrap();
        self.model.groups[index].tabs.push_page(page);
        self.model.active_group = Some(new_group);
        self.invalidate_layout();
        true
    }

    pub(super) fn handle_grid_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if matches!(ctx.phase(), UiEventPhase::Capture | UiEventPhase::Target)
            && self.gesture.has_view_drag_or_candidate()
            && let UiEventKind::Wheel(wheel) = &event.kind
            && self.model.groups.iter().any(|group| {
                group.bounds.width() > 0.0
                    && group.bounds.height() > 0.0
                    && rect_contains(group.tabs.tab_bar_bounds(), wheel.position)
            })
        {
            // Keep the drag's tab geometry and cached insertion target together.
            ctx.stop_propagation();
            return;
        }
        if ctx.phase() == UiEventPhase::Capture
            && let UiEventKind::Focus(focus) = &event.kind
            && focus.kind == UiFocusEventKind::In
        {
            // UiScene announces pointer focus before PointerDown. The pointer
            // path below handles group activation and inactive-tab selection,
            // so this focus hop must not activate the old selected tab first.
            if focus.origin != FocusOrigin::Pointer
                && let Some(index) = self.model.groups.iter().position(|group| {
                    group.tabs.id() == ctx.target() || ctx.path().contains(&group.tabs.id())
                })
            {
                self.emit_group_activation(index, ctx);
            }
            return;
        }
        if matches!(
            &event.kind,
            UiEventKind::Key(key) if key.key == UiKey::Escape
        ) || matches!(
            &event.kind,
            UiEventKind::Focus(focus) if focus.kind == UiFocusEventKind::Out
        ) {
            self.cancel_interactions();
            ctx.request_paint();
            return;
        }
        let UiEventKind::Pointer(pointer) = &event.kind else {
            return;
        };
        if pointer.button != PointerButton::Primary {
            return;
        }
        // Group activation is a semantic selection even when its selected tab
        // does not change. Capture catches clicks consumed by content controls.
        // An inactive tab already emits its own SelectionChanged on release.
        if matches!(ctx.phase(), UiEventPhase::Capture | UiEventPhase::Target)
            && pointer.kind == PointerEventKind::Down
            && !self
                .geometry
                .splitters
                .iter()
                .any(|splitter| rect_contains(splitter.hit, pointer.position))
            && let Some(index) = self.model.groups.iter().position(|group| {
                group.bounds.width() > 0.0
                    && group.bounds.height() > 0.0
                    && rect_contains(group.bounds, pointer.position)
            })
            && self.model.active_group.as_deref() != Some(self.model.groups[index].key.as_str())
        {
            let group = &self.model.groups[index];
            let tab_will_select = group
                .tabs
                .tab_at(pointer.position)
                .is_some_and(|(_, tab)| group.tabs.active() != Some(tab));
            if !tab_will_select && group.tabs.close_button_at(pointer.position).is_none() {
                self.emit_group_activation(index, ctx);
            }
        }
        if ctx.phase() == UiEventPhase::Bubble
            && pointer.kind == PointerEventKind::Up
            && !self.gesture.is_dragging_view()
            && let Some(index) = self.group_index_by_tabs(ctx.target())
            && self.model.groups[index]
                .tabs
                .close_button_at(pointer.position)
                .is_none()
            && self.model.groups[index]
                .tabs
                .tab_at(pointer.position)
                .is_some_and(|(_, tab)| self.model.groups[index].tabs.active() == Some(tab))
            && self.model.active_group.as_deref() != Some(self.model.groups[index].key.as_str())
        {
            // The tab's selection action already names this view; only mirror
            // its group here, without producing a second selection action.
            self.model.active_group = Some(self.model.groups[index].key.clone());
            self.dirty = true;
            ctx.request_paint();
        }
        let view_drag_owns_pointer = self.gesture.is_dragging_view()
            || (self.gesture.view_drag_candidate().is_some()
                && matches!(
                    pointer.kind,
                    PointerEventKind::Move | PointerEventKind::Cancel
                ))
            || (ctx.phase() == UiEventPhase::Target
                && self.gesture.view_drag_candidate().is_some()
                && pointer.kind == PointerEventKind::Up);
        if view_drag_owns_pointer
            && matches!(ctx.phase(), UiEventPhase::Capture | UiEventPhase::Target)
        {
            self.hovered_splitter = None;
            self.dirty = true;
            match self.update_view_drag(
                ctx.target(),
                pointer.kind,
                pointer.position,
                pointer.modifiers.alt,
            ) {
                ViewDragOutcome::Moved => {
                    ctx.release_pointer();
                    ctx.request_layout();
                    let value = self
                        .model
                        .active_group
                        .clone()
                        .unwrap_or_else(|| "unknown".to_owned());
                    ctx.emit_action_value(UiActionKind::Moved, UiActionValue::Text(value));
                }
                ViewDragOutcome::TransferRequested => {
                    ctx.release_pointer();
                    ctx.request_paint();
                    ctx.emit_action_value(
                        UiActionKind::Custom,
                        UiActionValue::Text("view-transfer-requested".to_owned()),
                    );
                }
                ViewDragOutcome::None => {
                    if self.gesture.is_dragging_view() {
                        ctx.capture_pointer();
                    } else if matches!(
                        pointer.kind,
                        PointerEventKind::Up | PointerEventKind::Cancel
                    ) {
                        ctx.release_pointer();
                    }
                    ctx.request_paint();
                }
            }
            ctx.set_cursor_icon(if self.gesture.is_dragging_view() {
                CursorIcon::Grabbing
            } else {
                CursorIcon::Default
            });
            ctx.stop_propagation();
            return;
        }
        if ctx.phase() == UiEventPhase::Bubble
            && !self.gesture.is_dragging_splitter()
            && self.hovered_splitter.is_some()
            && matches!(
                pointer.kind,
                PointerEventKind::Move | PointerEventKind::Leave | PointerEventKind::Cancel
            )
        {
            let previous = self.hovered_splitter;
            self.hovered_splitter = if pointer.kind == PointerEventKind::Move {
                self.geometry
                    .splitters
                    .iter()
                    .find(|splitter| rect_contains(splitter.hit, pointer.position))
                    .map(|splitter| splitter.split_id)
            } else {
                None
            };
            if self.hovered_splitter != previous {
                self.dirty = true;
                ctx.request_paint();
            }
        }
        if ctx.phase() == UiEventPhase::Target
            && (self.gesture.is_dragging_splitter()
                || self
                    .geometry
                    .splitters
                    .iter()
                    .any(|splitter| rect_contains(splitter.hit, pointer.position)))
        {
            match pointer.kind {
                PointerEventKind::Down => ctx.capture_pointer(),
                PointerEventKind::Up | PointerEventKind::Cancel => ctx.release_pointer(),
                PointerEventKind::Enter | PointerEventKind::Move | PointerEventKind::Leave => {}
            }
            if let Some((region, size)) = self.update_splitter_drag(pointer.position, pointer.kind)
            {
                ctx.request_layout();
                ctx.emit_action_value(
                    UiActionKind::Resized,
                    UiActionValue::DockSize { region, size },
                );
            } else {
                ctx.request_paint();
            }
            ctx.set_cursor_icon(
                match self.gesture.active_split_drag().map(|drag| drag.axis).or_else(|| {
                    self.geometry
                        .splitters
                        .iter()
                        .find(|splitter| Some(splitter.split_id) == self.hovered_splitter)
                        .map(|splitter| splitter.axis)
                }) {
                    Some(ViewSplitAxis::Horizontal) => CursorIcon::EwResize,
                    Some(ViewSplitAxis::Vertical) => CursorIcon::NsResize,
                    None => CursorIcon::Default,
                },
            );
        } else if ctx.phase() == UiEventPhase::Bubble {
            match self.update_view_drag(
                ctx.target(),
                pointer.kind,
                pointer.position,
                pointer.modifiers.alt,
            ) {
                ViewDragOutcome::Moved => {
                    ctx.request_layout();
                    let value = self
                        .model
                        .active_group
                        .clone()
                        .unwrap_or_else(|| "unknown".to_owned());
                    ctx.emit_action_value(UiActionKind::Moved, UiActionValue::Text(value));
                }
                ViewDragOutcome::TransferRequested => {
                    ctx.request_paint();
                    ctx.emit_action_value(
                        UiActionKind::Custom,
                        UiActionValue::Text("view-transfer-requested".to_owned()),
                    );
                }
                ViewDragOutcome::None if self.gesture.has_view_drag_or_candidate() => {
                    ctx.request_paint();
                }
                ViewDragOutcome::None => {}
            }
        }
    }

    pub(super) fn captures_pointer_before_children_grid(&self, position: Vec2) -> bool {
        self.gesture.is_dragging_splitter()
            || self
                .geometry
                .splitters
                .iter()
                .any(|splitter| rect_contains(splitter.hit, position))
    }

    pub(super) fn view_key_for_tab(&self, group: &str, tab: TabId) -> Option<String> {
        let index = self.group_index(group)?;
        self.model.groups[index]
            .tabs
            .pages()
            .iter()
            .find(|page| page.id() == tab)
            .and_then(TabPage::key)
            .map(str::to_owned)
    }
}
