//! `BlueprintTimelinePanel` 结构体定义、布局坐标换算、重命名与工具栏/菜单动作执行。

use super::*;

/// 底部面板中的 Blender 风格时间轴曲线编辑器控件。
pub struct BlueprintTimelinePanel {
    pub(super) id: WidgetId,
    pub(super) bounds: Rect,
    pub(super) state: Rc<RefCell<TimelinePanelState>>,
    pub(super) painted: Cell<u64>,
    pub(super) dirty: bool,
    pub(super) drag: Option<DragMode>,
    pub(super) drag_dirty: bool,
    pub(super) drag_source: Option<(BlueprintEditContext, NodeId)>,
    pub(super) hits: RefCell<Vec<HitRect>>,
    pub(super) menu_hits: RefCell<Vec<MenuHitRect>>,
    pub(super) menu_rects: RefCell<Vec<Rect>>,
    pub(super) context_menu: Option<ContextMenuState>,
    pub(super) last_canvas_click: Option<(Instant, Vec2)>,
    pub(super) last_track_click: Option<(usize, Instant)>,
    pub(super) renaming_track: Option<usize>,
    pub(super) rename_input: eui::TextInput,
}

impl BlueprintTimelinePanel {
    pub(super) fn new(state: Rc<RefCell<TimelinePanelState>>) -> Self {
        let id = WidgetId::new_v4();
        state.borrow_mut().widget_id = Some(id);
        let mut rename_input = eui::TextInput::new();
        rename_input.set_enabled(false);
        rename_input.style_mut().font_size = 12.0;
        rename_input.style_mut().padding = Vec2::new(4.0, 2.0);
        rename_input.style_mut().min_size = Vec2::new(40.0, 22.0);
        Self {
            id,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            state,
            painted: Cell::new(0),
            dirty: true,
            drag: None,
            drag_dirty: false,
            drag_source: None,
            hits: RefCell::new(Vec::new()),
            menu_hits: RefCell::new(Vec::new()),
            menu_rects: RefCell::new(Vec::new()),
            context_menu: None,
            last_canvas_click: None,
            last_track_click: None,
            renaming_track: None,
            rename_input,
        }
    }

    pub(super) fn toolbar_rect(&self) -> Rect {
        Rect::from_min_max(
            self.bounds.min,
            Vec2::new(
                self.bounds.max.x,
                (self.bounds.min.y + TOOLBAR_H).min(self.bounds.max.y),
            ),
        )
    }

    pub(super) fn subbar_rect(&self) -> Rect {
        let y0 = (self.bounds.min.y + TOOLBAR_H).min(self.bounds.max.y);
        let y1 = (y0 + SUBBAR_H).min(self.bounds.max.y);
        Rect::from_min_max(
            Vec2::new(self.bounds.min.x, y0),
            Vec2::new(self.bounds.max.x, y1),
        )
    }

    pub(super) fn body_rect(&self) -> Rect {
        let y0 = (self.bounds.min.y + TOOLBAR_H + SUBBAR_H).min(self.bounds.max.y);
        Rect::from_min_max(Vec2::new(self.bounds.min.x, y0), self.bounds.max)
    }

    pub(super) fn track_list_rect(&self) -> Rect {
        let body = self.body_rect();
        let right = (body.min.x + TRACK_LIST_W).min(body.max.x);
        Rect::from_min_max(body.min, Vec2::new(right, body.max.y))
    }

    pub(super) fn canvas_outer_rect(&self) -> Rect {
        let body = self.body_rect();
        let left = (body.min.x + TRACK_LIST_W).min(body.max.x);
        Rect::from_min_max(Vec2::new(left, body.min.y), body.max)
    }

    pub(super) fn ruler_rect(&self) -> Rect {
        let outer = self.canvas_outer_rect();
        Rect::from_min_max(
            outer.min,
            Vec2::new(outer.max.x, (outer.min.y + RULER_H).min(outer.max.y)),
        )
    }

    pub(super) fn plot_rect(&self, has_color_bar: bool) -> Rect {
        let outer = self.canvas_outer_rect();
        let top_pad = RULER_H
            + if has_color_bar {
                COLOR_BAR_H + 4.0
            } else {
                4.0
            };
        Rect::from_min_max(
            Vec2::new(outer.min.x + 42.0, (outer.min.y + top_pad).min(outer.max.y)),
            Vec2::new(
                (outer.max.x - 10.0).max(outer.min.x + 42.0),
                (outer.max.y - 10.0).max(outer.min.y + top_pad),
            ),
        )
    }

    pub(super) fn color_bar_rect(&self) -> Rect {
        let outer = self.canvas_outer_rect();
        let y0 = (outer.min.y + RULER_H + 2.0).min(outer.max.y);
        Rect::from_min_max(
            Vec2::new(outer.min.x + 42.0, y0),
            Vec2::new(
                (outer.max.x - 10.0).max(outer.min.x + 42.0),
                (y0 + COLOR_BAR_H).min(outer.max.y),
            ),
        )
    }

    pub(super) fn time_to_x(s: &TimelinePanelState, plot: Rect, t: f64) -> f32 {
        let span = (s.time_max - s.time_min).max(1e-6);
        plot.min.x + ((t - s.time_min) / span) as f32 * plot.width()
    }

    pub(super) fn x_to_time(s: &TimelinePanelState, plot: Rect, x: f32) -> f64 {
        let span = (s.time_max - s.time_min).max(1e-6);
        let ratio = ((x - plot.min.x) / plot.width().max(1.0)) as f64;
        s.time_min + ratio * span
    }

    pub(super) fn val_to_y(s: &TimelinePanelState, plot: Rect, v: f64) -> f32 {
        let span = (s.val_max - s.val_min).max(1e-6);
        plot.max.y - ((v - s.val_min) / span) as f32 * plot.height()
    }

    pub(super) fn y_to_val(s: &TimelinePanelState, plot: Rect, y: f32) -> f64 {
        let span = (s.val_max - s.val_min).max(1e-6);
        let ratio = ((plot.max.y - y) / plot.height().max(1.0)) as f64;
        s.val_min + ratio * span
    }

    pub(super) fn track_row_top_y(&self, track_index: usize) -> f32 {
        let s = self.state.borrow();
        let list = self.track_list_rect();
        let mut y = list.min.y + 4.0;
        for (i, track) in s.definition.tracks.iter().enumerate() {
            if i == track_index {
                return y;
            }
            y += TRACK_ROW_H;
            if s.is_track_expanded(track) {
                y += channel_count(&track.kind) as f32 * CHANNEL_ROW_H;
            }
        }
        y
    }

    pub(super) fn begin_rename(&mut self, index: usize, ctx: &mut EventContext<'_>) {
        let s = self.state.borrow();
        if s.read_only {
            return;
        }
        let Some(track) = s.definition.tracks.get(index) else {
            return;
        };
        let name = track.name.clone();
        drop(s);
        self.renaming_track = Some(index);
        self.rename_input.set_text(name);
        self.rename_input.select_all();
        self.rename_input.set_enabled(true);
        self.arrange_rename_input();
        self.dirty = true;
        ctx.request_layout();
        ctx.request_focus_for(self.rename_input.id());
    }

    pub(super) fn finish_rename(&mut self, commit: bool) {
        if let Some(index) = self.renaming_track.take() {
            if commit {
                let text = self.rename_input.text().to_owned();
                self.state.borrow_mut().rename_track(index, &text);
            }
            self.rename_input.set_enabled(false);
            self.rename_input.set_text("");
            self.rename_input.layout(self.bounds.min, Vec2::ZERO);
            self.dirty = true;
        }
    }

    pub(super) fn arrange_rename_input(&mut self) {
        if let Some(index) = self.renaming_track {
            let list = self.track_list_rect();
            let y = self.track_row_top_y(index);
            let rect = Rect::from_min_max(
                Vec2::new(list.min.x + 38.0, y + 3.0),
                Vec2::new(
                    (list.max.x - 56.0).max(list.min.x + 76.0),
                    y + TRACK_ROW_H - 3.0,
                ),
            );
            self.rename_input.style_mut().min_size = rect.size();
            self.rename_input.layout(rect.min, rect.size());
        } else {
            self.rename_input.layout(self.bounds.min, Vec2::ZERO);
        }
    }

    pub(super) fn open_context_menu_at(&mut self, anchor: Vec2, submenu: ContextSubmenu) {
        let (click_time, click_value) = {
            let s = self.state.borrow();
            let is_color = s
                .definition
                .tracks
                .get(s.selected_track)
                .is_some_and(|t| matches!(t.kind, TimelineTrackKind::Color { .. }));
            let plot = self.plot_rect(is_color);
            (
                Self::x_to_time(&s, plot, anchor.x).max(0.0),
                Self::y_to_val(&s, plot, anchor.y),
            )
        };
        self.context_menu = Some(ContextMenuState {
            anchor,
            click_time,
            click_value,
            submenu,
            hovered_main: None,
            hovered_item: None,
        });
        self.dirty = true;
    }

    pub(super) fn selected_key_screen_anchor(&self) -> Vec2 {
        let s = self.state.borrow();
        let is_color = s
            .definition
            .tracks
            .get(s.selected_track)
            .is_some_and(|t| matches!(t.kind, TimelineTrackKind::Color { .. }));
        let plot = self.plot_rect(is_color);
        if let Some(k) = s.selected_float_key() {
            return Vec2::new(
                Self::time_to_x(&s, plot, k.time) + 12.0,
                Self::val_to_y(&s, plot, k.value),
            );
        }
        (plot.min + plot.max) * 0.5
    }

    pub(super) fn finish_drag(&mut self, confirmed: bool) -> bool {
        if self.drag.take().is_none() {
            return false;
        }
        if self.drag_dirty {
            let mut state = self.state.borrow_mut();
            if confirmed && state.context.zip(state.node) == self.drag_source && !state.read_only {
                state.commit();
            } else {
                // 取消只恢复当前来源的权威值，已提交的修改仍由原路径交付。
                if let Ok(definition) = TimelineDefinition::parse(&state.last_synced_text) {
                    state.definition = definition;
                    state.clamp_selection();
                    state.bump();
                }
            }
        }
        self.drag_dirty = false;
        self.drag_source = None;
        self.dirty = true;
        true
    }

    pub(super) fn execute_menu_action(&mut self, action: MenuAction, ctx: &mut EventContext<'_>) {
        let menu_snapshot = self.context_menu;
        match action {
            MenuAction::OpenSubmenu(sub) => {
                if let Some(m) = &mut self.context_menu {
                    m.submenu = sub;
                    m.hovered_item = None;
                }
                self.dirty = true;
                ctx.request_paint();
                return;
            }
            MenuAction::CopyKey => {
                self.state.borrow_mut().copy_selected_key();
            }
            MenuAction::PasteKey => {
                let t =
                    menu_snapshot.map_or_else(|| self.state.borrow().cursor_time, |m| m.click_time);
                self.state.borrow_mut().paste_key_at(t, false);
            }
            MenuAction::PasteKeyFlipped => {
                let t =
                    menu_snapshot.map_or_else(|| self.state.borrow().cursor_time, |m| m.click_time);
                self.state.borrow_mut().paste_key_at(t, true);
            }
            MenuAction::SetHandleType(ht) => {
                self.state.borrow_mut().set_selected_key_handle_type(ht);
            }
            MenuAction::SetInterpMode(mode) => {
                self.state.borrow_mut().set_selected_key_interp(mode);
            }
            MenuAction::SetEasingType(easing) => {
                self.state.borrow_mut().set_selected_key_easing(easing);
            }
            MenuAction::InsertKeyAtClick => {
                if let Some(m) = menu_snapshot {
                    self.state
                        .borrow_mut()
                        .insert_key(m.click_time, m.click_value);
                }
            }
            MenuAction::DuplicateKey => {
                self.state.borrow_mut().duplicate_selected_key();
            }
            MenuAction::DeleteKey => {
                self.state.borrow_mut().delete_selected_key();
            }
        }
        self.context_menu = None;
        self.dirty = true;
        ctx.request_paint();
    }

    pub(super) fn execute_action(&mut self, action: ToolbarAction, ctx: &mut EventContext<'_>) {
        self.context_menu = None;
        match action {
            ToolbarAction::OpenInterpMenu => {
                let anchor = self.selected_key_screen_anchor();
                self.open_context_menu_at(anchor, ContextSubmenu::Interpolation);
                ctx.request_paint();
                return;
            }
            ToolbarAction::OpenHandleMenu => {
                let anchor = self.selected_key_screen_anchor();
                self.open_context_menu_at(anchor, ContextSubmenu::HandleType);
                ctx.request_paint();
                return;
            }
            ToolbarAction::OpenEasingMenu => {
                let anchor = self.selected_key_screen_anchor();
                self.open_context_menu_at(anchor, ContextSubmenu::EasingType);
                ctx.request_paint();
                return;
            }
            _ => {}
        }

        let mut s = self.state.borrow_mut();
        match action {
            ToolbarAction::AddFloat => {
                s.add_track('F');
            }
            ToolbarAction::AddVector => {
                s.add_track('V');
            }
            ToolbarAction::AddColor => {
                s.add_track('C');
            }
            ToolbarAction::AddEvent => {
                s.add_track('E');
            }
            ToolbarAction::LengthMinus => {
                let next = (s.definition.length - 0.5).max(0.1);
                s.set_length(next);
            }
            ToolbarAction::LengthPlus => {
                let next = s.definition.length + 0.5;
                s.set_length(next);
            }
            ToolbarAction::LengthScrub => {}
            ToolbarAction::ToggleUseLastKey => {
                if !s.read_only {
                    s.definition.use_last_keyframe = !s.definition.use_last_keyframe;
                    s.commit();
                }
            }
            ToolbarAction::ToggleAutoPlay => {
                if !s.read_only {
                    s.definition.auto_play = !s.definition.auto_play;
                    s.commit();
                }
            }
            ToolbarAction::ToggleLooping => {
                if !s.read_only {
                    s.definition.looping = !s.definition.looping;
                    s.commit();
                }
            }
            ToolbarAction::ToggleIgnoreDilation => {
                if !s.read_only {
                    s.definition.ignore_time_dilation = !s.definition.ignore_time_dilation;
                    s.commit();
                }
            }
            ToolbarAction::FitHorizontal => {
                s.fit_horizontal();
            }
            ToolbarAction::FitVertical => {
                s.fit_vertical();
            }
            ToolbarAction::Close => {
                s.close_requested = true;
                s.bump();
            }
            ToolbarAction::KeyTimeMinus => {
                s.nudge_selected_key(-0.1, 0.0);
            }
            ToolbarAction::KeyTimePlus => {
                s.nudge_selected_key(0.1, 0.0);
            }
            ToolbarAction::KeyValueMinus => {
                s.nudge_selected_key(0.0, -0.1);
            }
            ToolbarAction::KeyValuePlus => {
                s.nudge_selected_key(0.0, 0.1);
            }
            ToolbarAction::DeleteKey => {
                s.delete_selected_key();
            }
            ToolbarAction::ToggleExpandTrack(index) => {
                s.toggle_track_expanded(index);
            }
            ToolbarAction::SelectTrackChannel(index, ch) => {
                s.select_track_channel(index, ch);
            }
            ToolbarAction::ToggleChannelVisible(index, ch) => {
                s.toggle_channel_visible(index, ch);
            }
            ToolbarAction::SelectTrack(index) => {
                let now = Instant::now();
                let is_double = self.last_track_click.is_some_and(|(last_idx, at)| {
                    last_idx == index && now.duration_since(at).as_millis() <= 400
                });
                self.last_track_click = Some((index, now));
                if s.selected_track != index {
                    s.selected_track = index;
                    s.selected_channel = 0;
                    s.selected_key = None;
                    s.fit_vertical();
                    s.bump();
                }
                if is_double {
                    drop(s);
                    self.begin_rename(index, ctx);
                    return;
                }
            }
            ToolbarAction::MoveTrackUp(index) => {
                s.move_track(index, -1);
            }
            ToolbarAction::MoveTrackDown(index) => {
                s.move_track(index, 1);
            }
            ToolbarAction::DeleteTrack(index) => {
                s.delete_track(index);
            }
            ToolbarAction::OpenInterpMenu
            | ToolbarAction::OpenHandleMenu
            | ToolbarAction::OpenEasingMenu => {}
        }
        drop(s);
        self.dirty = true;
        ctx.request_paint();
    }
}
