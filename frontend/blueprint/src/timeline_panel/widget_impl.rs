//! `BlueprintTimelinePanel` 的 `eui::Widget` 生命周期与交互事件分发。

use super::*;

impl Widget for BlueprintTimelinePanel {
    fn apply_theme(&mut self, theme: &eui::Theme) {
        let colors = crate::blueprint_theme::CanvasColors::from_theme(theme);
        self.dirty |= self.colors != colors;
        self.colors = colors;
        crate::blueprint_theme::theme_input(&mut self.rename_input, theme);
    }
    fn id(&self) -> WidgetId {
        self.id
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(640.0, 260.0)
    }

    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + size);
        self.arrange_rename_input();
        self.dirty = true;
    }

    fn invalidation(&self) -> eui::WidgetInvalidation {
        if self.dirty || self.painted.get() != self.state.borrow().epoch {
            if self.renaming_track.is_some() {
                eui::WidgetInvalidation::Layout
            } else {
                eui::WidgetInvalidation::Paint
            }
        } else {
            eui::WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if self.renaming_track.is_some() {
            visitor(&self.rename_input);
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if self.renaming_track.is_some() {
            visitor(&mut self.rename_input);
        }
    }

    fn render(&self, r: &mut Renderer) {
        self.render_panel(r);
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.current_target() != self.id {
            return;
        }
        // 重命名输入框事件
        if ctx.target() == self.rename_input.id() {
            if ctx.phase() == UiEventPhase::Bubble
                && matches!(&event.kind, UiEventKind::Focus(f) if f.kind == eui::UiFocusEventKind::Out)
            {
                self.finish_rename(true);
                ctx.request_layout();
                return;
            }
            if ctx.phase() == UiEventPhase::Capture
                && let UiEventKind::Key(k) = &event.kind
            {
                if k.key == UiKey::Enter {
                    self.finish_rename(true);
                    ctx.request_layout();
                    ctx.request_focus();
                    ctx.stop_propagation();
                    return;
                }
                if k.key == UiKey::Escape {
                    self.finish_rename(false);
                    ctx.request_layout();
                    ctx.request_focus();
                    ctx.stop_propagation();
                    return;
                }
            }
            return;
        }
        if ctx.phase() != UiEventPhase::Target {
            return;
        }

        // 复制 / 粘贴命令（⌘C / ⌘V）
        if let UiEventKind::Command(cmd) = &event.kind {
            match cmd.command {
                UiCommand::Copy => {
                    if self.state.borrow_mut().copy_selected_key() {
                        self.dirty = true;
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                    return;
                }
                UiCommand::Paste => {
                    let t = self.state.borrow().cursor_time;
                    if self.state.borrow_mut().paste_key_at(t, false) {
                        self.dirty = true;
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                    return;
                }
                _ => {}
            }
        }

        // 键盘功能键：Escape / Delete / Backspace
        if let UiEventKind::Key(k) = &event.kind {
            if k.key == UiKey::Escape {
                if self.finish_drag(false) {
                    ctx.release_pointer();
                    ctx.request_paint();
                    ctx.stop_propagation();
                    return;
                }

                if self.context_menu.take().is_some() {
                    self.dirty = true;
                    ctx.request_paint();
                    ctx.stop_propagation();
                    return;
                }
                if self.renaming_track.is_some() {
                    self.finish_rename(false);
                    ctx.request_layout();
                    ctx.stop_propagation();
                    return;
                }
            }
            if matches!(k.key, UiKey::Delete | UiKey::Backspace) {
                self.context_menu = None;
                if self.state.borrow_mut().delete_selected_key() {
                    self.dirty = true;
                    ctx.request_paint();
                }
                ctx.stop_propagation();
                return;
            }
        }

        // Blender 风格单键快捷键（非重命名状态）：V=手柄类型、T=插值模式、E=缓动类型、I=插入关键帧、D=复制关键帧、X=删除关键帧
        if let UiEventKind::Text(t) = &event.kind {
            if self.renaming_track.is_none() && t.text.len() == 1 {
                match t.text.as_bytes()[0].to_ascii_lowercase() {
                    b'v' => {
                        if self.state.borrow().selected_float_key().is_some() {
                            let anchor = self.selected_key_screen_anchor();
                            self.open_context_menu_at(anchor, ContextSubmenu::HandleType);
                            ctx.request_paint();
                            ctx.stop_propagation();
                            return;
                        }
                    }
                    b't' => {
                        if self.state.borrow().selected_float_key().is_some() {
                            let anchor = self.selected_key_screen_anchor();
                            self.open_context_menu_at(anchor, ContextSubmenu::Interpolation);
                            ctx.request_paint();
                            ctx.stop_propagation();
                            return;
                        }
                    }
                    b'e' => {
                        if self.state.borrow().selected_float_key().is_some() {
                            let anchor = self.selected_key_screen_anchor();
                            self.open_context_menu_at(anchor, ContextSubmenu::EasingType);
                            ctx.request_paint();
                            ctx.stop_propagation();
                            return;
                        }
                    }
                    b'i' => {
                        let (ct, val) = {
                            let s = self.state.borrow();
                            let v = s
                                .definition
                                .tracks
                                .get(s.selected_track)
                                .and_then(|tr| float_keys(&tr.kind, s.selected_channel))
                                .map_or(0.0, |ks| sample_float_keys(ks, s.cursor_time));
                            (s.cursor_time, v)
                        };
                        if self.state.borrow_mut().insert_key(ct, val) {
                            self.context_menu = None;
                            self.dirty = true;
                            ctx.request_paint();
                            ctx.stop_propagation();
                            return;
                        }
                    }
                    b'd' => {
                        if self.state.borrow_mut().duplicate_selected_key() {
                            self.context_menu = None;
                            self.dirty = true;
                            ctx.request_paint();
                            ctx.stop_propagation();
                            return;
                        }
                    }
                    b'x' => {
                        if self.state.borrow_mut().delete_selected_key() {
                            self.context_menu = None;
                            self.dirty = true;
                            ctx.request_paint();
                            ctx.stop_propagation();
                            return;
                        }
                    }
                    _ => {}
                }
            }
        }

        // 触控板捏合（Pinch）缩放时间轴
        if let UiEventKind::Zoom { position, factor } = &event.kind {
            let outer = self.canvas_outer_rect();
            if contains(outer, *position) && factor.is_finite() && *factor > 0.0 {
                self.context_menu = None;
                let mut s = self.state.borrow_mut();
                let is_color = s
                    .definition
                    .tracks
                    .get(s.selected_track)
                    .is_some_and(|t| matches!(t.kind, TimelineTrackKind::Color { .. }));
                let plot = self.plot_rect(is_color);
                let anchor = Self::x_to_time(&s, plot, position.x);
                let span = ((s.time_max - s.time_min) / *factor).clamp(0.1, 100_000.0);
                let ratio = ((position.x - plot.min.x) / plot.width().max(1.0)) as f64;
                s.time_min = anchor - ratio * span;
                s.time_max = s.time_min + span;
                s.bump();
                drop(s);
                self.dirty = true;
                ctx.request_paint();
                ctx.stop_propagation();
                return;
            }
        }

        // 双指滑动平移画布
        if let Some(wheel) = editor_input::wheel(event) {
            let outer = self.canvas_outer_rect();
            if contains(outer, wheel.position) {
                self.context_menu = None;
                let mut s = self.state.borrow_mut();
                let is_color = s
                    .definition
                    .tracks
                    .get(s.selected_track)
                    .is_some_and(|t| matches!(t.kind, TimelineTrackKind::Color { .. }));
                let plot = self.plot_rect(is_color);
                pan_plot(&mut s, plot, -wheel.delta);
                drop(s);
                self.dirty = true;
                ctx.request_paint();
                ctx.stop_propagation();
                return;
            }
        }

        let Some(pointer) = editor_input::pointer(event) else {
            return;
        };

        // 当右键菜单打开时，优先处理菜单悬停与点击
        if self.context_menu.is_some() {
            match pointer.phase {
                editor_input::PointerPhase::Update => {
                    let hit = self
                        .menu_hits
                        .borrow()
                        .iter()
                        .rev()
                        .find(|hit| contains(hit.rect, pointer.position))
                        .map(|hit| (hit.main_row_index, hit.is_submenu_trigger, hit.action));
                    if let Some(menu) = &mut self.context_menu {
                        let previous = (menu.hovered_main, menu.hovered_item, menu.submenu);
                        menu.hovered_item =
                            hit.and_then(|(row, _, action)| row.is_none().then_some(action));
                        if let Some((Some(row), submenu, _)) = hit {
                            menu.hovered_main = Some(row);
                            menu.submenu = submenu.unwrap_or(ContextSubmenu::None);
                        } else if menu.submenu == ContextSubmenu::None {
                            menu.hovered_main = None;
                        }
                        if previous != (menu.hovered_main, menu.hovered_item, menu.submenu) {
                            self.dirty = true;
                            ctx.request_paint();
                        }
                    }
                    ctx.stop_propagation();
                    return;
                }
                editor_input::PointerPhase::Leave => {
                    if let Some(menu) = &mut self.context_menu {
                        menu.hovered_item = None;
                        menu.hovered_main = None;
                    }
                    self.dirty = true;
                    ctx.request_paint();
                    return;
                }
                editor_input::PointerPhase::Begin => {
                    let hit_menu = self
                        .menu_hits
                        .borrow()
                        .iter()
                        .rev()
                        .find(|h| contains(h.rect, pointer.position))
                        .map(|h| h.action);
                    if let Some(action) = hit_menu
                        && pointer.button == eui::PointerButton::Primary
                    {
                        self.execute_menu_action(action, ctx);
                        ctx.request_focus();
                        ctx.stop_propagation();
                        return;
                    }
                    let inside_panel = self
                        .menu_rects
                        .borrow()
                        .iter()
                        .any(|r| contains(*r, pointer.position));
                    if inside_panel {
                        ctx.stop_propagation();
                        return;
                    }
                    // 点击菜单外部关闭菜单（如果是右键，则允许在下方重新打开新位置菜单）
                    self.context_menu = None;
                    self.dirty = true;
                    ctx.request_paint();
                    if pointer.button == eui::PointerButton::Primary {
                        ctx.stop_propagation();
                        return;
                    }
                }
                _ => {}
            }
        }

        match pointer.phase {
            editor_input::PointerPhase::Begin => {
                if self.renaming_track.is_some() {
                    self.finish_rename(true);
                    ctx.request_layout();
                }

                // 工具栏 / 左侧树列表命中
                if pointer.button == eui::PointerButton::Primary {
                    let hit_action = self
                        .hits
                        .borrow()
                        .iter()
                        .rev()
                        .find(|h| contains(h.rect, pointer.position))
                        .map(|h| h.action);
                    if let Some(action) = hit_action {
                        if action == ToolbarAction::LengthScrub {
                            let state = self.state.borrow();
                            let start_length = state.definition.length;
                            let source = state.context.zip(state.node);
                            drop(state);
                            self.drag = Some(DragMode::ScrubLength {
                                start_x: pointer.position.x,
                                start_length,
                            });
                            self.drag_dirty = false;
                            self.drag_source = source;
                            ctx.capture_pointer();
                            ctx.request_focus();
                            ctx.stop_propagation();
                            return;
                        }
                        self.execute_action(action, ctx);
                        ctx.request_focus();
                        ctx.stop_propagation();
                        return;
                    }
                }

                let outer = self.canvas_outer_rect();
                if !contains(outer, pointer.position) {
                    return;
                }

                let ruler = self.ruler_rect();
                let is_color = self
                    .state
                    .borrow()
                    .definition
                    .tracks
                    .get(self.state.borrow().selected_track)
                    .is_some_and(|t| matches!(t.kind, TimelineTrackKind::Color { .. }));
                let plot = self.plot_rect(is_color);

                // 右键打开 Blender F-Curve 上下文菜单（若命中关键帧则先选中它）
                if pointer.button == eui::PointerButton::Secondary {
                    if contains(plot, pointer.position) {
                        let hit_key = {
                            let s = self.state.borrow();
                            hit_test_key(&s, plot, pointer.position)
                        };
                        if let Some(sel) = hit_key {
                            let mut s = self.state.borrow_mut();
                            s.selected_track = sel.track_index;
                            s.selected_channel = sel.channel;
                            s.selected_key = Some(sel);
                            s.bump();
                        }
                        self.open_context_menu_at(pointer.position, ContextSubmenu::None);
                        ctx.request_focus();
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                    return;
                }

                // 点击标尺拖动游标
                if contains(ruler, pointer.position) {
                    let mut s = self.state.borrow_mut();
                    s.cursor_time = Self::x_to_time(&s, plot, pointer.position.x).max(0.0);
                    s.bump();
                    self.drag = Some(DragMode::Cursor);
                    self.dirty = true;
                    ctx.capture_pointer();
                    ctx.request_focus();
                    ctx.request_paint();
                    ctx.stop_propagation();
                    return;
                }

                if contains(plot, pointer.position) {
                    // 1. 优先命中当前选中贝塞尔关键帧的左右控制柄
                    let hit_handle = {
                        let s = self.state.borrow();
                        hit_test_handle(&s, plot, pointer.position)
                    };
                    if let Some((sel, is_right)) = hit_handle {
                        let s = self.state.borrow();
                        if !s.read_only {
                            let source = s.context.zip(s.node);
                            drop(s);
                            self.drag = Some(DragMode::Handle {
                                track_index: sel.track_index,
                                channel: sel.channel,
                                key_index: sel.key_index,
                                is_right,
                            });
                            self.drag_dirty = false;
                            self.drag_source = source;
                            ctx.capture_pointer();
                            ctx.request_focus();
                            ctx.request_paint();
                            ctx.stop_propagation();
                            return;
                        }
                    }

                    // 2. 命中关键帧（支持当前曲线及其他可见分量曲线）
                    let hit_key = {
                        let s = self.state.borrow();
                        hit_test_key(&s, plot, pointer.position)
                    };
                    if let Some(sel) = hit_key {
                        let mut s = self.state.borrow_mut();
                        s.selected_track = sel.track_index;
                        s.selected_channel = sel.channel;
                        s.selected_key = Some(sel);
                        s.bump();
                        if !s.read_only {
                            self.drag = Some(DragMode::Key {
                                track_index: sel.track_index,
                                channel: sel.channel,
                                key_index: sel.key_index,
                            });
                            self.drag_dirty = false;
                            self.drag_source = s.context.zip(s.node);
                            ctx.capture_pointer();
                        }
                        self.dirty = true;
                        ctx.request_focus();
                        ctx.request_paint();
                        ctx.stop_propagation();
                        return;
                    }

                    // 3. 双击或 Shift+单击插入关键帧
                    let now = Instant::now();
                    let is_double = self.last_canvas_click.is_some_and(|(at, pos)| {
                        now.duration_since(at).as_millis() <= 400
                            && pos.distance(pointer.position) <= 8.0
                    });
                    self.last_canvas_click = Some((now, pointer.position));
                    if is_double || pointer.modifiers.shift {
                        let mut s = self.state.borrow_mut();
                        let t = Self::x_to_time(&s, plot, pointer.position.x).max(0.0);
                        let v = Self::y_to_val(&s, plot, pointer.position.y);
                        if s.insert_key(t, v) {
                            self.dirty = true;
                            ctx.request_paint();
                        }
                        ctx.request_focus();
                        ctx.stop_propagation();
                        return;
                    }

                    // 4. 空白处单击取消关键帧选中并定位游标
                    let mut s = self.state.borrow_mut();
                    s.selected_key = None;
                    s.cursor_time = Self::x_to_time(&s, plot, pointer.position.x).max(0.0);
                    s.bump();
                    self.dirty = true;
                    ctx.request_focus();
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
            }
            editor_input::PointerPhase::Update => {
                if self.drag_source.is_some() && {
                    let state = self.state.borrow();
                    state.read_only || state.context.zip(state.node) != self.drag_source
                } {
                    self.finish_drag(false);
                    ctx.release_pointer();
                    ctx.request_paint();
                    ctx.stop_propagation();
                    return;
                }
                let Some(mode) = self.drag else {
                    return;
                };
                let is_color = self
                    .state
                    .borrow()
                    .definition
                    .tracks
                    .get(self.state.borrow().selected_track)
                    .is_some_and(|t| matches!(t.kind, TimelineTrackKind::Color { .. }));
                let plot = self.plot_rect(is_color);
                match mode {
                    DragMode::Cursor => {
                        let mut s = self.state.borrow_mut();
                        s.cursor_time = Self::x_to_time(&s, plot, pointer.position.x).max(0.0);
                        s.bump();
                    }
                    DragMode::Key {
                        track_index,
                        channel,
                        key_index,
                    } => {
                        let mut s = self.state.borrow_mut();
                        let t = Self::x_to_time(&s, plot, pointer.position.x);
                        let v = Self::y_to_val(&s, plot, pointer.position.y);
                        if s.update_key_position(track_index, channel, key_index, t, v) {
                            self.drag_dirty = true;
                        }
                    }
                    DragMode::Handle {
                        track_index,
                        channel,
                        key_index,
                        is_right,
                    } => {
                        let mut s = self.state.borrow_mut();
                        let t = Self::x_to_time(&s, plot, pointer.position.x);
                        let v = Self::y_to_val(&s, plot, pointer.position.y);
                        if s.update_handle_position(track_index, channel, key_index, is_right, t, v)
                        {
                            self.drag_dirty = true;
                        }
                    }
                    DragMode::ScrubLength {
                        start_x,
                        start_length,
                    } => {
                        let dx = (pointer.position.x - start_x) as f64;
                        let next = (start_length + dx * 0.05).clamp(0.1, 10_000.0);
                        let rounded = (next * 100.0).round() / 100.0;
                        let mut s = self.state.borrow_mut();
                        if !s.read_only && (s.definition.length - rounded).abs() >= 1e-4 {
                            s.definition.length = rounded;
                            s.bump();
                            self.drag_dirty = true;
                        }
                    }
                }
                self.dirty = true;
                ctx.request_paint();
                ctx.stop_propagation();
            }
            editor_input::PointerPhase::End
            | editor_input::PointerPhase::Cancel
            | editor_input::PointerPhase::Leave => {
                if self.finish_drag(pointer.phase == editor_input::PointerPhase::End) {
                    ctx.release_pointer();
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
            }
            editor_input::PointerPhase::Enter => {}
        }
    }

    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            focus_policy: eui::FocusPolicy::Strong,
            layout_support: eui::layout::LayoutSupport::Slot,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
}
