use super::*;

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
        let splitter_count = usize::from(primary > 0.0) + usize::from(secondary > 0.0);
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
        if self.editor_maximized {
            self.geometry.activity_bar = zero_at(content.min);
            self.geometry.primary_side_bar = zero_at(content.min);
            self.geometry.secondary_side_bar = zero_at(content.min);
            self.geometry.panel = zero_at(content.min);
            self.geometry.editor = content;
            self.splitters.clear();
            return;
        }
        self.splitters.clear();
        if self.layout_state.panel_maximized && self.layout_state.panel_visible {
            let hidden = zero_at(content.min);
            self.geometry.activity_bar = hidden;
            self.geometry.primary_side_bar = hidden;
            self.geometry.editor = hidden;
            self.geometry.secondary_side_bar = hidden;
            self.geometry.panel = content;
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
                vertical_splitter(activity.max.x - splitter * 0.5, content, splitter)
            } else {
                zero_rect()
            };
            main.min.x = if primary_width > 0.0 {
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
                vertical_splitter(activity.min.x - splitter * 0.5, content, splitter)
            } else {
                zero_rect()
            };
            main.max.x = if primary_width > 0.0 {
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

        self.geometry.activity_bar = activity_rect;
        self.geometry.primary_side_bar = primary_rect;
        self.geometry.secondary_side_bar = secondary_rect;
        if primary_width > 0.0 || activity_width > 0.0 {
            self.push_splitter(
                SplitterKind::Primary,
                primary_splitter,
                CursorIcon::EwResize,
                primary_width <= 0.0,
            );
        }
        if secondary_width > 0.0 {
            self.push_splitter(
                SplitterKind::Secondary,
                secondary_splitter,
                CursorIcon::EwResize,
                false,
            );
        }

        self.arrange_editor_and_panel(main);
    }

    pub(super) fn arrange_editor_and_panel(&mut self, main: Rect) {
        if !self.layout_state.panel_visible {
            self.geometry.panel = zero_at(main.max);
            self.geometry.editor = self.centered_editor_rect(main);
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
                self.geometry.panel = panel;
                self.geometry.editor = self.centered_editor_rect(editor);
                self.push_splitter(SplitterKind::Panel, sash, CursorIcon::NsResize, false);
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
                self.geometry.panel = panel;
                self.geometry.editor = self.centered_editor_rect(editor);
                self.push_splitter(SplitterKind::Panel, sash, CursorIcon::EwResize, false);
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
                self.geometry.panel = panel;
                self.geometry.editor = self.centered_editor_rect(editor);
                self.push_splitter(SplitterKind::Panel, sash, CursorIcon::EwResize, false);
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

    pub(super) fn push_splitter(
        &mut self,
        kind: SplitterKind,
        visual: Rect,
        cursor: CursorIcon,
        collapsed: bool,
    ) {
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
        self.splitters.push(WorkbenchSplitter {
            kind,
            visual,
            hit,
            cursor,
            collapsed,
        });
    }

    pub(super) fn update_splitters(&mut self, interaction: EventState) -> WidgetUpdate {
        let Some(pointer) = interaction.pointer else {
            let changed =
                self.hovered_splitter.take().is_some() || self.dragging_splitter.take().is_some();
            if changed {
                self.dirty = true;
                self.layout_dirty = true;
            }
            return WidgetUpdate::default();
        };
        let hovered_splitter = self
            .splitters
            .iter()
            .find(|splitter| rect_contains(splitter.hit, pointer.position))
            .copied();
        let hovered = hovered_splitter.map(|splitter| splitter.kind);
        if self.hovered_splitter != hovered {
            self.hovered_splitter = hovered;
            self.dirty = true;
            self.layout_dirty = true;
        }
        if pointer.pressed
            && self.dragging_splitter.is_none()
            && let Some(kind) = hovered
        {
            self.dragging_splitter = Some(SplitterDrag {
                kind,
                pointer_start: pointer.position,
                size_start: if hovered_splitter.is_some_and(|splitter| splitter.collapsed) {
                    0.0
                } else {
                    self.size_for_splitter(kind)
                },
                previous_size: self.size_for_splitter(kind),
                was_collapsed: hovered_splitter.is_some_and(|splitter| splitter.collapsed),
            });
            self.dirty = true;
            self.layout_dirty = true;
        }

        let mut output = WidgetUpdate::default();
        if let Some(drag) = self.dragging_splitter
            && pointer.pressed
        {
            let delta = pointer.position - drag.pointer_start;
            let next = self.dragged_size(drag, delta);
            if drag.was_collapsed {
                let collapsing = next <= 0.0;
                let (visibility_changed, size_changed) = if collapsing {
                    (self.collapse_splitter(drag.kind), false)
                } else {
                    self.reopen_splitter(drag.kind, next)
                };
                if visibility_changed || size_changed {
                    output.layout_requested = true;
                    if visibility_changed {
                        output.actions.push(
                            UiAction::new(self.id, UiActionKind::ViewChanged).with_value(
                                UiActionValue::Text(format!(
                                    "{}:{}",
                                    self.splitter_region_key(drag.kind),
                                    !collapsing
                                )),
                            ),
                        );
                    }
                    output
                        .actions
                        .push(UiAction::new(self.id, UiActionKind::Resized).with_value(
                            UiActionValue::DockSize {
                                region: self.ui_region_for_splitter(drag.kind),
                                size: next.max(0.0),
                            },
                        ));
                }
            } else if next <= self.style.splitter_collapse_threshold.max(0.0)
                && self.collapse_splitter(drag.kind)
            {
                self.dragging_splitter = None;
                self.hovered_splitter = None;
                output.layout_requested = true;
                output.actions.push(
                    UiAction::new(self.id, UiActionKind::ViewChanged).with_value(
                        UiActionValue::Text(format!(
                            "{}:false",
                            self.splitter_region_key(drag.kind)
                        )),
                    ),
                );
                output
                    .actions
                    .push(UiAction::new(self.id, UiActionKind::Resized).with_value(
                        UiActionValue::DockSize {
                            region: self.ui_region_for_splitter(drag.kind),
                            size: 0.0,
                        },
                    ));
            } else if self.set_splitter_size(drag.kind, next) {
                output.layout_requested = true;
                output
                    .actions
                    .push(UiAction::new(self.id, UiActionKind::Resized).with_value(
                        UiActionValue::DockSize {
                            region: self.ui_region_for_splitter(drag.kind),
                            size: next,
                        },
                    ));
            }
        }
        if pointer.released
            && let Some(drag) = self.dragging_splitter.take()
        {
            if drag.was_collapsed && self.splitter_region_visible(drag.kind) {
                let size = self.size_for_splitter(drag.kind);
                if size <= self.style.splitter_collapse_threshold.max(0.0) {
                    if self.collapse_splitter(drag.kind) {
                        output.layout_requested = true;
                    }
                } else if self.set_splitter_size(drag.kind, size) {
                    output.layout_requested = true;
                }
            } else if drag.was_collapsed && self.set_splitter_size(drag.kind, drag.previous_size) {
                output.layout_requested = true;
            }
            self.dirty = true;
            self.layout_dirty = true;
        }
        if let Some(splitter) = self.splitters.iter().find(|splitter| {
            Some(splitter.kind) == self.hovered_splitter
                || self
                    .dragging_splitter
                    .is_some_and(|drag| drag.kind == splitter.kind)
        }) {
            output.cursor_icon = Some(splitter.cursor);
        }
        output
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

    pub(super) fn collapse_splitter(&mut self, kind: SplitterKind) -> bool {
        let (region, visible) = match kind {
            SplitterKind::Primary => (
                WorkbenchRegion::PrimarySideBar,
                self.layout_state.primary_side_bar_visible,
            ),
            SplitterKind::Secondary => (
                WorkbenchRegion::SecondarySideBar,
                self.layout_state.secondary_side_bar_visible,
            ),
            SplitterKind::Panel => (WorkbenchRegion::Panel, self.layout_state.panel_visible),
        };
        if visible {
            self.set_region_visible(region, false);
        }
        visible
    }

    pub(super) fn reopen_splitter(&mut self, kind: SplitterKind, size: f32) -> (bool, bool) {
        debug_assert!(size > 0.0);
        let visibility_changed = !self.splitter_region_visible(kind);
        if visibility_changed {
            match kind {
                SplitterKind::Primary => {
                    self.set_region_visible(WorkbenchRegion::PrimarySideBar, true)
                }
                SplitterKind::Secondary => {
                    self.set_region_visible(WorkbenchRegion::SecondarySideBar, true)
                }
                SplitterKind::Panel => self.set_region_visible(WorkbenchRegion::Panel, true),
            }
        }
        let (target, max) = match kind {
            SplitterKind::Primary => (
                &mut self.layout_state.primary_side_bar_size,
                self.style.primary_max_size,
            ),
            SplitterKind::Secondary => (
                &mut self.layout_state.secondary_side_bar_size,
                self.style.secondary_max_size,
            ),
            SplitterKind::Panel => (&mut self.layout_state.panel_size, self.style.panel_max_size),
        };
        let next = size.clamp(1.0, max);
        let size_changed = (*target - next).abs() > f32::EPSILON;
        if size_changed {
            *target = next;
            self.dirty = true;
            self.layout_dirty = true;
        }
        (visibility_changed, size_changed)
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
