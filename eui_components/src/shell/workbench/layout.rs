use eui::{PointerEvent, PointerEventKind, WidgetUpdate};

use web_time::{Duration, Instant};

use super::*;

const SPLITTER_DOUBLE_CLICK_WINDOW: Duration = Duration::from_millis(400);

impl Workbench {
    pub(super) fn normalize_layout_state(&mut self) {
        self.layout_state.primary_side_bar_size = self
            .layout_state
            .primary_side_bar_size
            .clamp(self.style.primary_min_size, self.style.primary_max_size);
        self.layout_state.secondary_side_bar_size = self
            .layout_state
            .secondary_side_bar_size
            .clamp(self.style.secondary_min_size, self.style.secondary_max_size);
        self.layout_state.panel_size = self
            .layout_state
            .panel_size
            .clamp(self.style.panel_min_size, self.style.panel_max_size);
        self.layout_state.centered_editor_width = self
            .layout_state
            .centered_editor_width
            .max(self.style.editor_min_width);
    }

    pub(super) fn compute_side_sizes(&self, content_width: f32) -> (f32, f32, f32) {
        let activity_width =
            if self.layout_state.activity_bar_visible && self.activity_bar.is_some() {
                self.style.activity_bar_width
            } else {
                0.0
            };
        let mut primary = if self.layout_state.primary_side_bar_visible {
            self.layout_state.primary_side_bar_size
        } else {
            0.0
        };
        let mut secondary = if self.layout_state.secondary_side_bar_visible {
            self.layout_state.secondary_side_bar_size
        } else {
            0.0
        };
        let splitter_count =
            usize::from(primary > 0.0 || activity_width > 0.0) + usize::from(secondary > 0.0);
        let max_sides = (content_width
            - activity_width
            - self.style.editor_min_width
            - self.style.splitter_size * splitter_count as f32)
            .max(0.0);
        let overflow = (primary + secondary - max_sides).max(0.0);
        if overflow > 0.0 {
            let secondary_floor = if secondary > 0.0 {
                self.style.secondary_min_size.min(max_sides)
            } else {
                0.0
            };
            let secondary_reduction = overflow.min((secondary - secondary_floor).max(0.0));
            secondary -= secondary_reduction;
            let remaining = overflow - secondary_reduction;
            let primary_floor = if primary > 0.0 {
                self.style
                    .primary_min_size
                    .min((max_sides - secondary).max(0.0))
            } else {
                0.0
            };
            primary -= remaining.min((primary - primary_floor).max(0.0));
        }
        if primary + secondary > max_sides {
            let scale = if primary + secondary > 0.0 {
                max_sides / (primary + secondary)
            } else {
                0.0
            };
            primary *= scale;
            secondary *= scale;
        }
        (activity_width, primary.max(0.0), secondary.max(0.0))
    }

    pub(super) fn arrange_content(&mut self, content: Rect) {
        let mut geometry = self.geometry;
        let mut splitters = std::mem::take(&mut self.splitters);
        splitters.clear();
        self.content_layout(content, &mut geometry, |splitter| splitters.push(splitter));
        self.geometry = geometry;
        self.splitters = splitters;
    }

    /// Ordinary size updates leave the chrome and the Workbench's assigned bounds
    /// unchanged. Use the same layout math to predict where its sash captures hits.
    pub(super) fn pending_splitter_hit(&self, kind: SplitterKind) -> Option<Rect> {
        let inset = self
            .style
            .content_horizontal_inset
            .max(0.0)
            .min(self.bounds.width() * 0.5);
        let content = Rect::from_min_max(
            Vec2::new(self.bounds.min.x + inset, self.geometry.title_bar.max.y),
            Vec2::new(self.bounds.max.x - inset, self.geometry.status_bar.min.y),
        );
        let mut geometry = self.geometry;
        let mut hit = None;
        self.content_layout(content, &mut geometry, |splitter| {
            if splitter.kind == kind {
                hit = Some(splitter.hit);
            }
        });
        hit
    }

    fn content_layout(
        &self,
        content: Rect,
        geometry: &mut WorkbenchGeometry,
        mut push_splitter: impl FnMut(WorkbenchSplitter),
    ) {
        if self.editor_maximized {
            geometry.activity_bar = zero_at(content.min);
            geometry.primary_side_bar = zero_at(content.min);
            geometry.secondary_side_bar = zero_at(content.min);
            geometry.panel = zero_at(content.min);
            geometry.editor = content;
            return;
        }
        if self.layout_state.panel_maximized && self.layout_state.panel_visible {
            let hidden = zero_at(content.min);
            geometry.activity_bar = hidden;
            geometry.primary_side_bar = hidden;
            geometry.editor = hidden;
            geometry.secondary_side_bar = hidden;
            geometry.panel = content;
            return;
        }
        if self.layout_state.secondary_side_bar_maximized
            && self.layout_state.secondary_side_bar_visible
        {
            let hidden = zero_at(content.min);
            geometry.activity_bar = hidden;
            geometry.primary_side_bar = hidden;
            geometry.editor = hidden;
            geometry.panel = hidden;
            geometry.secondary_side_bar = content;
            return;
        }

        let (activity_width, primary_width, secondary_width) =
            self.compute_side_sizes(content.width());
        let splitter = self.style.splitter_size;
        let primary_side = self.layout_state.primary_side;
        let secondary_side = primary_side.opposite();
        let mut main = content;

        let (activity_rect, primary_rect, primary_splitter) = if primary_side == WorkbenchSide::Left
        {
            let activity = rect_xywh(
                content.min.x,
                content.min.y,
                activity_width,
                content.height(),
            );
            let primary = rect_xywh(
                activity.max.x,
                content.min.y,
                primary_width,
                content.height(),
            );
            let sash = if primary_width > 0.0 {
                vertical_splitter(primary.max.x, content, splitter)
            } else if activity_width > 0.0 {
                vertical_splitter(activity.max.x, content, splitter)
            } else {
                zero_rect()
            };
            main.min.x = if primary_width > 0.0 || activity_width > 0.0 {
                sash.max.x
            } else {
                primary.max.x
            };
            (activity, primary, sash)
        } else {
            let activity = rect_xywh(
                content.max.x - activity_width,
                content.min.y,
                activity_width,
                content.height(),
            );
            let primary = rect_xywh(
                activity.min.x - primary_width,
                content.min.y,
                primary_width,
                content.height(),
            );
            let sash = if primary_width > 0.0 {
                vertical_splitter(primary.min.x - splitter, content, splitter)
            } else if activity_width > 0.0 {
                vertical_splitter(activity.min.x - splitter, content, splitter)
            } else {
                zero_rect()
            };
            main.max.x = if primary_width > 0.0 || activity_width > 0.0 {
                sash.min.x
            } else {
                primary.min.x
            };
            (activity, primary, sash)
        };

        let (secondary_rect, secondary_splitter) = if secondary_side == WorkbenchSide::Left {
            let secondary = rect_xywh(main.min.x, content.min.y, secondary_width, content.height());
            let sash = if secondary_width > 0.0 {
                vertical_splitter(secondary.max.x, content, splitter)
            } else {
                zero_rect()
            };
            if secondary_width > 0.0 {
                main.min.x = sash.max.x;
            }
            (secondary, sash)
        } else {
            let secondary = rect_xywh(
                main.max.x - secondary_width,
                content.min.y,
                secondary_width,
                content.height(),
            );
            let sash = if secondary_width > 0.0 {
                vertical_splitter(secondary.min.x - splitter, content, splitter)
            } else {
                zero_rect()
            };
            if secondary_width > 0.0 {
                main.max.x = sash.min.x;
            }
            (secondary, sash)
        };

        geometry.activity_bar = activity_rect;
        geometry.primary_side_bar = primary_rect;
        geometry.secondary_side_bar = secondary_rect;
        if primary_width > 0.0 || activity_width > 0.0 {
            push_splitter(self.make_splitter(
                SplitterKind::Primary,
                primary_splitter,
                CursorIcon::EwResize,
                primary_width <= 0.0,
            ));
        }
        if secondary_width > 0.0 {
            push_splitter(self.make_splitter(
                SplitterKind::Secondary,
                secondary_splitter,
                CursorIcon::EwResize,
                false,
            ));
        }

        self.arrange_editor_and_panel(main, geometry, push_splitter);
    }

    fn arrange_editor_and_panel(
        &self,
        main: Rect,
        geometry: &mut WorkbenchGeometry,
        mut push_splitter: impl FnMut(WorkbenchSplitter),
    ) {
        if !self.layout_state.panel_visible {
            geometry.panel = zero_at(main.max);
            geometry.editor = self.centered_editor_rect(main);
            return;
        }
        let splitter = self.style.splitter_size;
        match self.layout_state.panel_position {
            WorkbenchPanelPosition::Bottom => {
                let max_panel = (main.height() - self.style.editor_min_height - splitter).max(0.0);
                let panel_size = self
                    .layout_state
                    .panel_size
                    .min(self.style.panel_max_size)
                    .min(max_panel)
                    .max(0.0);
                let panel = rect_xywh(
                    main.min.x,
                    main.max.y - panel_size,
                    main.width(),
                    panel_size,
                );
                let sash = horizontal_splitter(panel.min.y - splitter, main, splitter);
                let editor = Rect::from_min_max(main.min, Vec2::new(main.max.x, sash.min.y));
                geometry.panel = panel;
                geometry.editor = self.centered_editor_rect(editor);
                push_splitter(self.make_splitter(
                    SplitterKind::Panel,
                    sash,
                    CursorIcon::NsResize,
                    false,
                ));
            }
            WorkbenchPanelPosition::Left => {
                let max_panel = (main.width() - self.style.editor_min_width - splitter).max(0.0);
                let panel_size = self
                    .layout_state
                    .panel_size
                    .min(self.style.panel_max_size)
                    .min(max_panel)
                    .max(0.0);
                let panel = rect_xywh(main.min.x, main.min.y, panel_size, main.height());
                let sash = vertical_splitter(panel.max.x, main, splitter);
                let editor = Rect::from_min_max(Vec2::new(sash.max.x, main.min.y), main.max);
                geometry.panel = panel;
                geometry.editor = self.centered_editor_rect(editor);
                push_splitter(self.make_splitter(
                    SplitterKind::Panel,
                    sash,
                    CursorIcon::EwResize,
                    false,
                ));
            }
            WorkbenchPanelPosition::Right => {
                let max_panel = (main.width() - self.style.editor_min_width - splitter).max(0.0);
                let panel_size = self
                    .layout_state
                    .panel_size
                    .min(self.style.panel_max_size)
                    .min(max_panel)
                    .max(0.0);
                let panel = rect_xywh(
                    main.max.x - panel_size,
                    main.min.y,
                    panel_size,
                    main.height(),
                );
                let sash = vertical_splitter(panel.min.x - splitter, main, splitter);
                let editor = Rect::from_min_max(main.min, Vec2::new(sash.min.x, main.max.y));
                geometry.panel = panel;
                geometry.editor = self.centered_editor_rect(editor);
                push_splitter(self.make_splitter(
                    SplitterKind::Panel,
                    sash,
                    CursorIcon::EwResize,
                    false,
                ));
            }
        }
    }

    pub(super) fn centered_editor_rect(&self, editor: Rect) -> Rect {
        if !self.layout_state.centered_layout
            || editor.width() <= self.layout_state.centered_editor_width
        {
            return editor;
        }
        let width = self
            .layout_state
            .centered_editor_width
            .max(self.style.editor_min_width);
        let left = editor.min.x + (editor.width() - width) * 0.5;
        rect_xywh(left, editor.min.y, width, editor.height())
    }

    fn make_splitter(
        &self,
        kind: SplitterKind,
        visual: Rect,
        cursor: CursorIcon,
        collapsed: bool,
    ) -> WorkbenchSplitter {
        let extension = self.style.splitter_hit_extend.max(0.0);
        let hit = match cursor {
            CursorIcon::EwResize => Rect::from_min_max(
                Vec2::new(visual.min.x - extension, visual.min.y),
                Vec2::new(visual.max.x + extension, visual.max.y),
            ),
            CursorIcon::NsResize => Rect::from_min_max(
                Vec2::new(visual.min.x, visual.min.y - extension),
                Vec2::new(visual.max.x, visual.max.y + extension),
            ),
            _ => visual,
        };
        WorkbenchSplitter {
            kind,
            visual,
            hit,
            cursor,
            collapsed,
        }
    }

    fn splitter_at(&self, position: Vec2) -> Option<WorkbenchSplitter> {
        self.splitters
            .iter()
            .find(|splitter| rect_contains(splitter.hit, position))
            .copied()
    }

    pub(super) fn refresh_splitter_hover(&mut self) {
        let now = Instant::now();
        let hovered = self
            .splitter_pointer
            .and_then(|position| self.splitter_at(position))
            .map(|splitter| splitter.kind);
        if self.hovered_splitter != hovered {
            self.hovered_splitter = hovered;
            match hovered {
                Some(kind) if self.splitter_hover_delay.is_zero() => {
                    self.splitter_hover_started = None;
                    self.splitter_hover_highlighted = Some(kind);
                }
                Some(kind) => {
                    self.splitter_hover_started = Some((kind, now));
                    self.splitter_hover_highlighted = None;
                }
                None => {
                    self.splitter_hover_started = None;
                    self.splitter_hover_highlighted = None;
                }
            }
            self.dirty = true;
        } else if hovered.is_some() {
            self.advance_splitter_hover(now);
        }
    }

    /// Returns the instant at which a pending hovered splitter should highlight.
    pub fn pending_splitter_hover_deadline(&self) -> Option<Instant> {
        self.splitter_hover_started
            .map(|(_, started)| started + self.splitter_hover_delay)
    }

    /// Promotes a pending hovered splitter to highlighted once `splitter_hover_delay` elapses.
    pub fn advance_splitter_hover(&mut self, now: Instant) -> bool {
        let Some((kind, started)) = self.splitter_hover_started else {
            return false;
        };
        if now.duration_since(started) >= self.splitter_hover_delay {
            self.splitter_hover_started = None;
            self.splitter_hover_highlighted = Some(kind);
            self.dirty = true;
            return true;
        }
        false
    }

    /// Resets a splitter's region to its default size from `WorkbenchLayoutState::default()`.
    pub(super) fn reset_splitter_size(&mut self, kind: SplitterKind) -> bool {
        let defaults = WorkbenchLayoutState::default();
        let target = match kind {
            SplitterKind::Primary => defaults.primary_side_bar_size,
            SplitterKind::Secondary => defaults.secondary_side_bar_size,
            SplitterKind::Panel => defaults.panel_size,
        };
        self.set_splitter_size(kind, target)
    }

    pub(super) fn clear_splitter_hover(&mut self) {
        self.splitter_pointer = None;
        self.refresh_splitter_hover();
    }

    pub(super) fn cancel_splitter(&mut self) {
        self.clear_splitter_hover();
        self.dirty |= self.dragging_splitter.take().is_some();
    }

    pub(super) fn update_splitters(&mut self, pointer: PointerEvent) -> WidgetUpdate {
        use PointerEventKind::{Cancel, Down, Enter, Leave, Move, Up};
        let mut output = WidgetUpdate::default();
        match pointer.kind {
            Cancel => self.cancel_splitter(),
            // UiScene sends hit-path Leave before routing Move to the capture owner.
            Leave => self.clear_splitter_hover(),
            Down => {
                if let Some(splitter) = self.splitter_at(pointer.position) {
                    let kind = splitter.kind;
                    let now = Instant::now();
                    if self
                        .last_splitter_click
                        .is_some_and(|(prev, at)| {
                            prev == kind
                                && now.duration_since(at) <= SPLITTER_DOUBLE_CLICK_WINDOW
                        })
                    {
                        self.last_splitter_click = None;
                        self.dragging_splitter = None;
                        self.reset_splitter_size(kind);
                        self.layout_dirty = true;
                        self.dirty = true;
                        output.layout_requested = true;
                        let key = match kind {
                            SplitterKind::Primary => "primary-side-bar",
                            SplitterKind::Secondary => "secondary-side-bar",
                            SplitterKind::Panel => "panel",
                        };
                        output.actions.push(
                            UiAction::new(self.id, UiActionKind::Resized)
                                .with_value(UiActionValue::Text(format!("{key}:reset"))),
                        );
                        return output;
                    }
                    self.last_splitter_click = Some((kind, now));
                    let effective = match kind {
                        SplitterKind::Primary => self.geometry.primary_side_bar.width(),
                        SplitterKind::Secondary => self.geometry.secondary_side_bar.width(),
                        SplitterKind::Panel
                            if self.layout_state.panel_position
                                == WorkbenchPanelPosition::Bottom =>
                        {
                            self.geometry.panel.height()
                        }
                        SplitterKind::Panel => self.geometry.panel.width(),
                    };
                    self.dragging_splitter = Some(SplitterDrag {
                        kind,
                        pointer_start: pointer.position,
                        size_start: if splitter.collapsed { 0.0 } else { effective },
                        previous_size: self.size_for_splitter(kind),
                        was_collapsed: splitter.collapsed,
                    });
                    self.clear_splitter_hover();
                    self.dirty = true;
                }
            }
            Move | Up if self.dragging_splitter.is_some() => {
                if pointer.kind == Move && !pointer.pressed {
                    self.cancel_splitter();
                } else if let Some(drag) = self.dragging_splitter {
                    let released = pointer.kind == Up;
                    let next = self.dragged_size(drag, pointer.position - drag.pointer_start);
                    if pointer.position != drag.pointer_start {
                        self.last_splitter_click = None;
                    }
                    if pointer.position != drag.pointer_start
                        || drag.was_collapsed
                        || !self.splitter_region_visible(drag.kind)
                        || self.size_for_splitter(drag.kind) != drag.previous_size
                    {
                        self.resize_from_pointer(drag, next, released, &mut output);
                    }
                    if drag.was_collapsed
                        && drag.kind == SplitterKind::Primary
                        && next >= self.style.primary_min_size
                        && !released
                    {
                        // Once pulled fully open, reversing this gesture uses the normal
                        // inward collapse point, just like a fresh drag of the open sash.
                        self.dragging_splitter = Some(SplitterDrag {
                            pointer_start: pointer.position,
                            size_start: next,
                            was_collapsed: false,
                            ..drag
                        });
                    }
                    if released {
                        self.dragging_splitter = None;
                        self.splitter_pointer = Some(pointer.position);
                        self.refresh_splitter_hover();
                        self.dirty = true;
                    }
                }
            }
            Enter | Move | Up => {
                self.splitter_pointer = (!pointer.pressed).then_some(pointer.position);
                self.refresh_splitter_hover();
            }
        }
        if let Some(drag) = self.dragging_splitter {
            output.cursor_icon = Some(
                if drag.kind == SplitterKind::Panel
                    && self.layout_state.panel_position == WorkbenchPanelPosition::Bottom
                {
                    CursorIcon::NsResize
                } else {
                    CursorIcon::EwResize
                },
            );
        } else if let Some(splitter) = self
            .splitters
            .iter()
            .find(|splitter| Some(splitter.kind) == self.hovered_splitter)
        {
            output.cursor_icon = Some(splitter.cursor);
        }
        output
    }

    fn resize_from_pointer(
        &mut self,
        drag: SplitterDrag,
        next: f32,
        released: bool,
        output: &mut WidgetUpdate,
    ) {
        let kind = drag.kind;
        let visible = self.splitter_region_visible(kind);
        let threshold = self.style.splitter_collapse_threshold.max(0.0);
        let collapsed = if kind == SplitterKind::Primary && !drag.was_collapsed {
            // A narrow window may already have allocated less than the normal minimum.
            next < self.style.primary_min_size.min(drag.size_start) || next <= 0.0
        } else if drag.was_collapsed && !released {
            next <= 0.0
        } else {
            next <= threshold
        };
        let visibility_changed = visible == collapsed;
        if visibility_changed {
            self.set_region_visible(
                match kind {
                    SplitterKind::Primary => WorkbenchRegion::PrimarySideBar,
                    SplitterKind::Secondary => WorkbenchRegion::SecondarySideBar,
                    SplitterKind::Panel => WorkbenchRegion::Panel,
                },
                !collapsed,
            );
        }
        // Keep the pre-drag preference for the next independent reopen.
        let size_changed =
            self.set_splitter_size(kind, if collapsed { drag.previous_size } else { next });
        if visibility_changed {
            output.actions.push(
                UiAction::new(self.id, UiActionKind::ViewChanged).with_value(UiActionValue::Text(
                    format!("{}:{}", self.splitter_region_key(kind), !collapsed),
                )),
            );
        }
        if visibility_changed || size_changed {
            output.layout_requested = true;
            output
                .actions
                .push(UiAction::new(self.id, UiActionKind::Resized).with_value(
                    UiActionValue::DockSize {
                        region: self.ui_region_for_splitter(kind),
                        size: if collapsed {
                            0.0
                        } else {
                            self.size_for_splitter(kind)
                        },
                    },
                ));
        }
    }

    pub(super) fn size_for_splitter(&self, kind: SplitterKind) -> f32 {
        match kind {
            SplitterKind::Primary => self.layout_state.primary_side_bar_size,
            SplitterKind::Secondary => self.layout_state.secondary_side_bar_size,
            SplitterKind::Panel => self.layout_state.panel_size,
        }
    }

    pub(super) fn dragged_size(&self, drag: SplitterDrag, delta: Vec2) -> f32 {
        match drag.kind {
            SplitterKind::Primary => match self.layout_state.primary_side {
                WorkbenchSide::Left => drag.size_start + delta.x,
                WorkbenchSide::Right => drag.size_start - delta.x,
            },
            SplitterKind::Secondary => match self.layout_state.primary_side.opposite() {
                WorkbenchSide::Left => drag.size_start + delta.x,
                WorkbenchSide::Right => drag.size_start - delta.x,
            },
            SplitterKind::Panel => match self.layout_state.panel_position {
                WorkbenchPanelPosition::Bottom => drag.size_start - delta.y,
                WorkbenchPanelPosition::Left => drag.size_start + delta.x,
                WorkbenchPanelPosition::Right => drag.size_start - delta.x,
            },
        }
    }

    pub(super) fn set_splitter_size(&mut self, kind: SplitterKind, size: f32) -> bool {
        let (target, min, max) = match kind {
            SplitterKind::Primary => (
                &mut self.layout_state.primary_side_bar_size,
                self.style.primary_min_size,
                self.style.primary_max_size,
            ),
            SplitterKind::Secondary => (
                &mut self.layout_state.secondary_side_bar_size,
                self.style.secondary_min_size,
                self.style.secondary_max_size,
            ),
            SplitterKind::Panel => (
                &mut self.layout_state.panel_size,
                self.style.panel_min_size,
                self.style.panel_max_size,
            ),
        };
        let next = size.clamp(min, max);
        if (*target - next).abs() <= f32::EPSILON {
            return false;
        }
        *target = next;
        self.dirty = true;
        self.layout_dirty = true;
        true
    }

    pub(super) fn splitter_region_visible(&self, kind: SplitterKind) -> bool {
        match kind {
            SplitterKind::Primary => self.layout_state.primary_side_bar_visible,
            SplitterKind::Secondary => self.layout_state.secondary_side_bar_visible,
            SplitterKind::Panel => self.layout_state.panel_visible,
        }
    }

    pub(super) fn splitter_region_key(&self, kind: SplitterKind) -> &'static str {
        match kind {
            SplitterKind::Primary => "primary-side-bar",
            SplitterKind::Secondary => "secondary-side-bar",
            SplitterKind::Panel => "panel",
        }
    }

    pub(super) fn ui_region_for_splitter(&self, kind: SplitterKind) -> UiDockRegion {
        let side = match kind {
            SplitterKind::Primary => self.layout_state.primary_side,
            SplitterKind::Secondary => self.layout_state.primary_side.opposite(),
            SplitterKind::Panel => {
                return match self.layout_state.panel_position {
                    WorkbenchPanelPosition::Bottom => UiDockRegion::Bottom,
                    WorkbenchPanelPosition::Left => UiDockRegion::Left,
                    WorkbenchPanelPosition::Right => UiDockRegion::Right,
                };
            }
        };
        match side {
            WorkbenchSide::Left => UiDockRegion::Left,
            WorkbenchSide::Right => UiDockRegion::Right,
        }
    }
}
