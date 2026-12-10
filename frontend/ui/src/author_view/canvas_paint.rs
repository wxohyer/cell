//! `AuthorView` 的帧更新、标尺/网格、选中框与交互覆盖层绘制逻辑。

use super::*;

impl AuthorView {
    pub(super) fn update_frame(&mut self, delta_seconds: f32, _: eui::MotionTheme) -> eui::WidgetUpdate {
        let stale_transient = {
            let state = self.state.borrow();
            self.drag.is_none()
                && self.transient.is_some()
                && (self.transient_revision != Some(state.revision)
                    || !state.inspector.pending_canvas())
        };
        if stale_transient {
            self.clear_transient();
            self.local_dirty = true;
        }
        if self
            .drag
            .as_ref()
            .is_some_and(|drag| !Self::valid_drag(&self.state.borrow(), drag))
        {
            self.state.borrow_mut().set_inspector_draft(&[]);
            self.drag = None;
            self.clear_transient();
            self.local_dirty = true;
        }
        if self
            .reorder_drag
            .as_ref()
            .is_some_and(|drag| !Self::valid_reorder_drag(&self.state.borrow(), drag))
        {
            self.reorder_drag = None;
            self.local_dirty = true;
        }
        if self
            .inline_text_edit
            .as_ref()
            .is_some_and(|edit| !Self::valid_inline_edit(&self.state.borrow(), edit))
        {
            self.inline_text_edit = None;
            self.local_dirty = true;
        }
        if self.needs_frame() {
            let mut s = self.state.borrow_mut();
            let viewport = s.viewport;
            let pointer = s.preview_pointer;
            let modifiers = s.preview_modifiers;
            if let Some(p) = &mut s.preview
                && let Ok(frame) = p.update(
                    viewport,
                    eui::UiInput {
                        pointer,
                        modifiers,
                        delta_seconds,
                        ..Default::default()
                    },
                )
            {
                s.collect_platform(frame);
            }
        }
        eui::WidgetUpdate::default()
    }
    pub(super) fn process_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.current_target() != self.id {
            return;
        }
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        let shared = self.state.clone();
        let mut s = shared.borrow_mut();
        if s.surface != UiAuthorSurface::Layout {
            ctx.release_pointer();
            return;
        }
        let preview_event = matches!(self.kind, Kind::Canvas) && s.mode == UiAuthorMode::Preview;
        if preview_event {
            self.layout_hover_point = None;
            self.hovered_resize_handle = None;
            self.hovered_align_op = None;
            self.hovered_zoom_button = None;
            self.space_pan_held = false;
            self.pan_drag = None;
            self.reorder_drag = None;
            self.alt_measure_held = false;
            self.context_menu = None;
            self.inline_text_edit = None;
            self.last_primary_click = None;
            s.canvas_origin = self.bounds.min;
            if let UiEventKind::Focus(f) = &event.kind {
                s.preview_focused = f.kind == UiFocusEventKind::In;
            }
            let mut input = eui::UiInput::default();
            let keyboard_or_command = matches!(
                event.kind,
                UiEventKind::Key(_)
                    | UiEventKind::Text(_)
                    | UiEventKind::Ime(_)
                    | UiEventKind::Command(_)
            );
            let positive_canvas = self.bounds.width() > 0.0 && self.bounds.height() > 0.0;
            if !positive_canvas {
                ctx.stop_propagation();
                return;
            }
            if keyboard_or_command {
                let active = s.preview_host_window_focused && ctx.is_focused();
                s.preview_focused = active;
                input.window_focused = Some(active);
                if !active {
                    // 保留的逻辑焦点不等于系统窗口激活；失焦时停用，
                    // 不转发任何编辑或剪贴板命令。
                    let viewport = s.viewport;
                    if let Some(preview) = &mut s.preview
                        && let Ok(frame) = preview.update(viewport, input)
                    {
                        s.collect_platform(frame);
                    }
                    ctx.stop_propagation();
                    return;
                }
            }
            if let Some(pointer) = editor_input::pointer(event) {
                let point = self.point(pointer.position, &s);
                input.pointer = Some(eui::PointerState {
                    position: point,
                    pressed: pointer.pressed,
                    released: pointer.phase == editor_input::PointerPhase::End,
                });
                input.pointer_pressed = pointer.phase == editor_input::PointerPhase::Begin;
                input.modifiers = pointer.modifiers;
                if input.pointer_pressed {
                    s.preview_focused = true;
                    input.window_focused = Some(true);
                    ctx.request_focus();
                    ctx.capture_pointer();
                }
                if matches!(
                    pointer.phase,
                    editor_input::PointerPhase::End | editor_input::PointerPhase::Cancel
                ) {
                    ctx.release_pointer();
                }
                if pointer.phase == editor_input::PointerPhase::Cancel {
                    input.window_focused = Some(false);
                }
            } else if let Some(wheel) = editor_input::wheel(event) {
                input.pointer = Some(eui::PointerState {
                    position: self.point(wheel.position, &s),
                    pressed: false,
                    released: false,
                });
                input.scroll_delta = wheel.delta / s.zoom;
            } else if editor_input::is_key_event(event) {
                if let Some(modifiers) = editor_input::key_modifiers(event) {
                    input.modifiers = modifiers;
                }
                input.cancel = editor_input::key(event) == Some(editor_input::KeyIntent::Cancel);
                input.activate = matches!(
                    editor_input::key(event),
                    Some(editor_input::KeyIntent::Confirm | editor_input::KeyIntent::Activate)
                );
            } else if matches!(&event.kind, UiEventKind::Focus(f) if f.kind == UiFocusEventKind::In)
            {
                input.window_focused = Some(true);
            } else if editor_input::is_focus_out(event) {
                input.window_focused = Some(false);
            }
            if editor_input::pointer(event).is_some() || editor_input::wheel(event).is_some() {
                s.preview_pointer = input.pointer.map(|mut p| {
                    p.released = false;
                    p
                });
            } else {
                input.pointer = s.preview_pointer;
            }
            if editor_input::is_key_event(event) || editor_input::pointer(event).is_some() {
                s.preview_modifiers = input.modifiers;
            } else {
                input.modifiers = s.preview_modifiers;
            }
            if input.window_focused == Some(false) {
                s.preview_focused = false;
                s.preview_pointer = None;
                input.pointer = None;
            }
            let viewport = s.viewport;
            if let Some(p) = &mut s.preview {
                let result = if matches!(
                    event.kind,
                    UiEventKind::Key(_)
                        | UiEventKind::Text(_)
                        | UiEventKind::Ime(_)
                        | UiEventKind::Command(_)
                ) {
                    p.update_event(viewport, input, event.kind.clone())
                } else {
                    p.update(viewport, input)
                };
                if let Ok(frame) = result {
                    s.collect_platform(frame);
                }
            }

            ctx.stop_propagation();
            return;
        }

        if self.drag.as_ref().is_some_and(|d| !Self::valid_drag(&s, d)) {
            s.set_inspector_draft(&[]);
            self.drag = None;
            self.clear_transient();
        }
        if self
            .reorder_drag
            .as_ref()
            .is_some_and(|d| !Self::valid_reorder_drag(&s, d))
        {
            self.reorder_drag = None;
            self.local_dirty = true;
        }
        if self
            .inline_text_edit
            .as_ref()
            .is_some_and(|edit| !Self::valid_inline_edit(&s, edit))
        {
            self.inline_text_edit = None;
            self.local_dirty = true;
        }
        if matches!(self.kind, Kind::Canvas) && self.inline_text_edit.is_some() {
            match &event.kind {
                UiEventKind::Focus(f) if f.kind == UiFocusEventKind::Out => {
                    self.commit_inline_text_edit(&mut s);
                    ctx.set_cursor_icon(eui::CursorIcon::Default);
                    ctx.release_pointer();
                    return;
                }
                UiEventKind::Key(k) => {
                    match k.key {
                        eui::UiKey::Enter => {
                            self.commit_inline_text_edit(&mut s);
                            ctx.set_cursor_icon(eui::CursorIcon::Default);
                        }
                        eui::UiKey::Escape => {
                            self.inline_text_edit = None;
                            self.local_dirty = true;
                            ctx.set_cursor_icon(eui::CursorIcon::Default);
                        }
                        eui::UiKey::Backspace => {
                            if let Some(edit) = &mut self.inline_text_edit {
                                edit.backspace();
                            }
                        }
                        eui::UiKey::Delete => {
                            if let Some(edit) = &mut self.inline_text_edit {
                                edit.delete();
                            }
                        }
                        eui::UiKey::ArrowLeft => {
                            if let Some(edit) = &mut self.inline_text_edit {
                                edit.move_left();
                            }
                        }
                        eui::UiKey::ArrowRight => {
                            if let Some(edit) = &mut self.inline_text_edit {
                                edit.move_right();
                            }
                        }
                        eui::UiKey::Home => {
                            if let Some(edit) = &mut self.inline_text_edit {
                                edit.move_home();
                            }
                        }
                        eui::UiKey::End => {
                            if let Some(edit) = &mut self.inline_text_edit {
                                edit.move_end();
                            }
                        }
                        _ => {}
                    }
                    ctx.stop_propagation();
                    return;
                }
                UiEventKind::KeyState { .. } => {
                    ctx.stop_propagation();
                    return;
                }
                UiEventKind::Text(t) => {
                    if let Some(edit) = &mut self.inline_text_edit {
                        edit.preedit = None;
                        edit.insert_text(&t.text);
                    }
                    ctx.stop_propagation();
                    return;
                }
                UiEventKind::Ime(ime) => {
                    if let Some(edit) = &mut self.inline_text_edit {
                        edit.preedit = (!ime.preedit.is_empty()).then(|| ime.preedit.clone());
                    }
                    ctx.stop_propagation();
                    return;
                }
                UiEventKind::Command(cmd) => {
                    if let Some(edit) = &mut self.inline_text_edit {
                        match cmd.command {
                            eui::UiCommand::SelectAll => {
                                edit.select_all = !edit.draft.is_empty();
                                edit.cursor = edit.draft.len();
                            }
                            eui::UiCommand::Paste => {
                                if let Some(text) = &cmd.text {
                                    edit.preedit = None;
                                    edit.insert_text(text);
                                }
                            }
                            eui::UiCommand::Cut => {
                                if edit.select_all {
                                    edit.draft.clear();
                                    edit.cursor = 0;
                                    edit.select_all = false;
                                }
                            }
                            eui::UiCommand::Copy => {}
                        }
                    }
                    ctx.stop_propagation();
                    return;
                }
                _ => {}
            }
            if let Some(pointer) = editor_input::pointer(event) {
                let inside = self
                    .inline_text_edit
                    .as_ref()
                    .and_then(|edit| self.inline_edit_screen_rect(&s, edit))
                    .is_some_and(|rect| {
                        pointer.position.x >= rect.min.x
                            && pointer.position.x <= rect.max.x
                            && pointer.position.y >= rect.min.y
                            && pointer.position.y <= rect.max.y
                    });
                match pointer.phase {
                    editor_input::PointerPhase::Begin => {
                        if inside {
                            if let Some(edit) = &mut self.inline_text_edit {
                                edit.select_all = false;
                                edit.cursor = edit.draft.len();
                            }
                            ctx.set_cursor_icon(eui::CursorIcon::Text);
                        } else {
                            self.commit_inline_text_edit(&mut s);
                            ctx.set_cursor_icon(eui::CursorIcon::Default);
                        }
                        ctx.stop_propagation();
                        return;
                    }
                    editor_input::PointerPhase::Update | editor_input::PointerPhase::Enter => {
                        ctx.set_cursor_icon(if inside {
                            eui::CursorIcon::Text
                        } else {
                            eui::CursorIcon::Default
                        });
                        ctx.stop_propagation();
                        return;
                    }
                    editor_input::PointerPhase::End
                    | editor_input::PointerPhase::Leave
                    | editor_input::PointerPhase::Cancel => {
                        ctx.stop_propagation();
                        return;
                    }
                }
            }
            if editor_input::wheel(event).is_some() {
                ctx.stop_propagation();
                return;
            }
        }
        let cancel = key_action(&s, event, UiAuthorKeyAction::Cancel);
        if cancel || matches!(&event.kind,UiEventKind::Focus(f) if f.kind==UiFocusEventKind::Out) {
            self.marquee = None;
            self.context_menu = None;
            self.space_pan_held = false;
            self.pan_drag = None;
            self.reorder_drag = None;
            self.alt_measure_held = false;
            self.last_primary_click = None;
            if self.drag.take().is_some() || (cancel && matches!(self.kind, Kind::Canvas)) {
                s.set_inspector_draft(&[]);
            }
            if !s.inspector.pending_canvas() {
                self.clear_transient();
            }
            ctx.set_cursor_icon(eui::CursorIcon::Default);
            ctx.release_pointer();

            return;
        }
        if matches!(self.kind, Kind::Canvas) && s.mode == UiAuthorMode::Design {
            if let UiEventKind::Modifiers(modifiers) = &event.kind {
                let next_alt = modifiers.alt
                    && self.drag.is_none()
                    && self.reorder_drag.is_none()
                    && self.pan_drag.is_none();
                if self.alt_measure_held != next_alt {
                    self.alt_measure_held = next_alt;
                    self.local_dirty = true;
                    ctx.request_paint();
                }
            }
            if self.drag.is_none()
                && self.reorder_drag.is_none()
                && let Some(pressed) = editor_input::space_key_state(event)
            {
                if self.space_pan_held != pressed {
                    self.space_pan_held = pressed;
                    if pressed {
                        self.alt_measure_held = false;
                        ctx.set_cursor_icon(eui::CursorIcon::Grabbing);
                    } else if self.pan_drag.is_none() {
                        ctx.set_cursor_icon(eui::CursorIcon::Default);
                    }
                }
                ctx.stop_propagation();
                return;
            }
            if self.drag.is_none()
                && self.reorder_drag.is_none()
                && let Some(shortcut) = editor_input::zoom_shortcut(event)
            {
                self.context_menu = None;
                self.marquee = None;
                let button = match shortcut {
                    editor_input::ZoomShortcut::ZoomIn => ZoomBarButton::ZoomIn,
                    editor_input::ZoomShortcut::ZoomOut => ZoomBarButton::ZoomOut,
                    editor_input::ZoomShortcut::FitCanvas => ZoomBarButton::FitCanvas,
                    editor_input::ZoomShortcut::ResetZoom => ZoomBarButton::ResetZoom,
                };
                execute_zoom_bar_button(&mut s, button);
                ctx.stop_propagation();
                return;
            }
        }
        if editor_input::is_key_event(event) {
            let key_modifiers = editor_input::key_modifiers(event).unwrap_or_default();
            if !matches!(self.kind, Kind::Canvas) {
                let count = match self.kind {
                    Kind::Hierarchy => self.rows(&s).len() + 3,
                    Kind::Palette => s.palette.len(),
                    Kind::Canvas => unreachable!(),
                };
                let current = if matches!(self.kind, Kind::Hierarchy)
                    && self.keyboard_row < count.saturating_sub(3)
                {
                    self.rows(&s)
                        .iter()
                        .position(|(_, node)| *node == s.selected)
                        .unwrap_or(self.keyboard_row)
                } else {
                    self.keyboard_row
                };
                let next = if key_action(&s, event, UiAuthorKeyAction::NavigateUp) {
                    Some(current.saturating_sub(1))
                } else if key_action(&s, event, UiAuthorKeyAction::NavigateDown) {
                    Some((current + 1).min(count.saturating_sub(1)))
                } else if key_action(&s, event, UiAuthorKeyAction::NavigateHome) {
                    Some(0)
                } else if key_action(&s, event, UiAuthorKeyAction::NavigateEnd) {
                    Some(count.saturating_sub(1))
                } else {
                    None
                };
                if let Some(row) = next.filter(|_| count > 0) {
                    self.keyboard_row = row;
                    self.keyboard_revision = Some(s.revision);
                    if matches!(self.kind, Kind::Hierarchy)
                        && let Some((_, node)) = self.rows(&s).get(row)
                    {
                        Self::select(&mut s, *node, key_modifiers);
                    }
                    self.reveal_row(row);
                    ctx.stop_propagation();
                    return;
                }
                if key_action(&s, event, UiAuthorKeyAction::Confirm)
                    && matches!(self.kind, Kind::Hierarchy)
                    && self.keyboard_revision == Some(s.revision)
                {
                    if let Some(index) = self.keyboard_row.checked_sub(self.rows(&s).len())
                        && let Some(action) = hierarchy_command(&s, index)
                    {
                        s.actions.push(action);
                    }
                    ctx.stop_propagation();
                    return;
                }
                if key_action(&s, event, UiAuthorKeyAction::Confirm)
                    && matches!(self.kind, Kind::Palette)
                    && self.keyboard_revision == Some(s.revision)
                {
                    if let Some(action) = palette_command(&s, self.keyboard_row) {
                        s.actions.push(action);
                    }
                    ctx.stop_propagation();
                    return;
                }
            }
            if matches!(self.kind, Kind::Canvas)
                && s.mode == UiAuthorMode::Design
                && !s.read_only
                && !s.busy
                && self.drag.is_none()
                && self.reorder_drag.is_none()
                && !key_modifiers.control
                && !key_modifiers.command
                && !key_modifiers.alt
                && let UiEventKind::Key(key_event) = &event.kind
            {
                let dir = match key_event.key {
                    eui::UiKey::ArrowLeft => Some(Vec2::new(-1.0, 0.0)),
                    eui::UiKey::ArrowRight => Some(Vec2::new(1.0, 0.0)),
                    eui::UiKey::ArrowUp => Some(Vec2::new(0.0, -1.0)),
                    eui::UiKey::ArrowDown => Some(Vec2::new(0.0, 1.0)),
                    _ => None,
                };
                if let Some(dir) = dir {
                    let step = if key_modifiers.shift { 10.0 } else { 1.0 };
                    let nudge = dir * step;
                    let group = selected_move_roots(&s);
                    if !group.is_empty()
                        && group.iter().all(|(_, slot)| {
                            matches!(slot, StoredSlot::Anchor { .. } | StoredSlot::Canvas { .. })
                        })
                    {
                        let edits: Vec<(UiNodeId, StoredSlot)> = group
                            .into_iter()
                            .map(|(id, slot)| (id, translated_slot(slot, nudge)))
                            .collect();
                        if edits.iter().all(|(_, slot)| slot.to_eui().is_ok()) {
                            let revision = s.revision;
                            let generation = s
                                .preview
                                .as_ref()
                                .and_then(|p| p.geometry())
                                .map(|g| g.generation);
                            if edits.len() == 1 {
                                let (node, slot) = edits[0];
                                s.actions.push(UiAuthorAction::SetSlot {
                                    node,
                                    revision,
                                    generation,
                                    slot,
                                });
                            } else {
                                s.actions.push(UiAuthorAction::SetSlots {
                                    edits,
                                    revision,
                                    generation,
                                });
                            }
                            ctx.stop_propagation();
                            return;
                        }
                    }
                }
            }
            if key_action(&s, event, UiAuthorKeyAction::Delete)
                && !s.input_actions.author_shortcuts_managed
                && !s.read_only
                && !s.busy
                && !s.selected_nodes.is_empty()
            {
                let revision = s.revision;
                let nodes = s.selected_nodes.clone();
                s.actions
                    .push(UiAuthorAction::DeleteMany { nodes, revision });
            }
        }
        if let Some(wheel) = editor_input::wheel(event) {
            match self.kind {
                Kind::Canvas if s.canvas_wheel_routed => {}
                Kind::Canvas => {
                    // 编辑画布采用直接操纵：视图跟随手势运动，
                    // 而归一化滚轮增量描述的是滚动方向。
                    s.pan -= wheel.delta;
                    s.pan_inertia.push(-wheel.delta, 1. / 60.);
                    self.marquee = None;
                    self.context_menu = None;
                    self.reorder_drag = None;
                    if self.drag.take().is_some() {
                        s.set_inspector_draft(&[]);
                    }
                    self.clear_transient();
                }
                _ => {
                    self.scroll = (self.scroll - wheel.delta.y).max(0.);
                }
            }

            ctx.stop_propagation();
        }
        let Some(pointer) = editor_input::pointer(event) else {
            return;
        };
        if matches!(self.kind, Kind::Canvas) {
            use editor_input::PointerPhase::{Begin, Cancel, End, Enter, Leave, Update};
            let point = match pointer.phase {
                Enter | End => Some(pointer.position),
                Update if !pointer.pressed => Some(pointer.position),
                Begin | Cancel | Leave | Update => None,
            };
            let next_alt = pointer.modifiers.alt
                && s.mode == UiAuthorMode::Design
                && self.drag.is_none()
                && self.reorder_drag.is_none()
                && self.pan_drag.is_none()
                && !self.space_pan_held;
            if self.alt_measure_held != next_alt {
                self.alt_measure_held = next_alt;
                self.local_dirty = true;
                ctx.request_paint();
            }
            let previous = std::mem::replace(&mut self.layout_hover_point, point);
            if previous != point {
                if self.alt_measure_held {
                    self.local_dirty = true;
                    ctx.request_paint();
                }
                if !s.show_layout_bounds
                    && let Some(preview) = &s.preview
                    && let Some(g) = preview.geometry()
                    && self.hovered_layout_container(&s, preview, g, previous)
                        != self.hovered_layout_container(&s, preview, g, point)
                {
                    self.local_dirty = true;
                    ctx.request_paint();
                }
            }
            if self.space_pan_held || self.pan_drag.is_some() {
                ctx.set_cursor_icon(eui::CursorIcon::Grabbing);
            } else if self.context_menu.is_some() {
                self.hovered_zoom_button = None;
                let next_hover = point.and_then(|pos| self.hit_context_menu(pos));
                let mut pointer_cursor = false;
                if let Some(menu) = &mut self.context_menu {
                    if menu.hovered_index != next_hover {
                        menu.hovered_index = next_hover;
                        self.local_dirty = true;
                        ctx.request_paint();
                    }
                    pointer_cursor = next_hover
                        .and_then(|idx| menu.items.get(idx))
                        .is_some_and(|item| item.enabled);
                }
                ctx.set_cursor_icon(if pointer_cursor {
                    eui::CursorIcon::Pointer
                } else {
                    eui::CursorIcon::Default
                });
            } else if self.drag.is_none() && self.reorder_drag.is_none() {
                let next_align = point.and_then(|pos| self.hit_alignment_bar(&s, pos));
                if self.hovered_align_op != next_align {
                    self.hovered_align_op = next_align;
                    self.local_dirty = true;
                    ctx.request_paint();
                }
                let next_zoom = if next_align.is_some() {
                    None
                } else {
                    point.and_then(|pos| self.hit_zoom_bar(&s, pos))
                };
                if self.hovered_zoom_button != next_zoom {
                    self.hovered_zoom_button = next_zoom;
                    self.local_dirty = true;
                    ctx.request_paint();
                }
                let next_handle = if next_align.is_some() || next_zoom.is_some() {
                    None
                } else {
                    point
                        .and_then(|pos| self.hit_selected_resize_handle(&s, pos))
                        .map(|(_, _, _, _, handle)| handle)
                };
                if self.hovered_resize_handle != next_handle {
                    self.hovered_resize_handle = next_handle;
                    self.local_dirty = true;
                    ctx.request_paint();
                }
                ctx.set_cursor_icon(if next_align.is_some() || next_zoom.is_some() {
                    eui::CursorIcon::Pointer
                } else {
                    next_handle.map_or(eui::CursorIcon::Default, ResizeHandle::cursor_icon)
                });
            }
        }
        if pointer.phase == editor_input::PointerPhase::Cancel {
            self.marquee = None;
            self.context_menu = None;
            self.space_pan_held = false;
            self.pan_drag = None;
            self.reorder_drag = None;
            self.alt_measure_held = false;
            self.last_primary_click = None;
            if self.drag.take().is_some() {
                s.set_inspector_draft(&[]);
            }
            self.hovered_resize_handle = None;
            self.hovered_align_op = None;
            self.hovered_zoom_button = None;
            self.clear_transient();
            ctx.set_cursor_icon(eui::CursorIcon::Default);
            ctx.release_pointer();
            return;
        }
        if pointer.phase == editor_input::PointerPhase::Begin {
            if matches!(self.kind, Kind::Canvas)
                && s.mode == UiAuthorMode::Design
                && !canvas_content_contains(self.bounds, pointer.position)
            {
                ctx.stop_propagation();
                return;
            }
            ctx.request_focus();
            let local = pointer.position - self.bounds.min;
            let row = ((local.y - 42. + self.scroll) / 26.).floor() as isize;
            match self.kind {
                Kind::Hierarchy => {
                    if row >= 0 {
                        let rows = self.rows(&s);
                        self.keyboard_row = row as usize;
                        self.keyboard_revision = Some(s.revision);
                        if let Some((_, id)) = rows.get(row as usize) {
                            Self::select(&mut s, *id, pointer.modifiers);
                        } else if !s.read_only && !s.busy {
                            let index = row as usize;
                            if index < rows.len() + 3
                                && let Some(action) = hierarchy_command(&s, index - rows.len())
                            {
                                s.actions.push(action);
                            }
                        }
                    }
                }
                Kind::Palette => {
                    if row >= 0 {
                        self.keyboard_row = row as usize;
                        self.keyboard_revision = Some(s.revision);
                        if let Some(action) = palette_command(&s, row as usize) {
                            s.actions.push(action);
                        }
                    }
                }
                Kind::Canvas => {
                    if s.mode == UiAuthorMode::Design {
                        if pointer.button == eui::PointerButton::Secondary {
                            self.marquee = None;
                            self.reorder_drag = None;
                            self.last_primary_click = None;
                            if self.drag.take().is_some() {
                                s.set_inspector_draft(&[]);
                                self.clear_transient();
                            }
                            let point = self.point(pointer.position, &s);
                            let hit = s.preview.as_ref().and_then(|p| p.geometry()).and_then(|g| {
                                let doc = s.document.as_ref()?;
                                Self::hit_preview(doc, g, doc.root, point).map(|n| n.node)
                            });
                            if let Some(hit_node) = hit
                                && s.document.as_ref().is_some_and(|d| hit_node != d.root)
                                && !s.selected_nodes.contains(&hit_node)
                            {
                                Self::select(&mut s, Some(hit_node), Default::default());
                            }
                            self.open_context_menu(&s, pointer.position);
                            ctx.stop_propagation();
                            return;
                        }
                        if self.context_menu.is_some() {
                            if let Some(index) = self.hit_context_menu(pointer.position) {
                                let chosen = self
                                    .context_menu
                                    .as_ref()
                                    .and_then(|m| m.items.get(index))
                                    .filter(|item| item.enabled)
                                    .map(|item| item.action);
                                self.context_menu = None;
                                if let Some(action) = chosen {
                                    execute_canvas_context_action(&mut s, action);
                                }
                            } else {
                                self.context_menu = None;
                            }
                            ctx.stop_propagation();
                            return;
                        }
                        if pointer.button != eui::PointerButton::Primary {
                            ctx.stop_propagation();
                            return;
                        }
                        if self.space_pan_held {
                            self.marquee = None;
                            self.context_menu = None;
                            self.reorder_drag = None;
                            self.last_primary_click = None;
                            self.pan_drag = Some(pointer.position);
                            s.pan_inertia.cancel();
                            ctx.set_cursor_icon(eui::CursorIcon::Grabbing);
                            ctx.capture_pointer();
                            ctx.stop_propagation();
                            return;
                        }
                        if let Some(op) = self.hit_alignment_bar(&s, pointer.position) {
                            apply_align_selection(&mut s, op);
                            ctx.stop_propagation();
                            return;
                        }
                        if let Some(button) = self.hit_zoom_bar(&s, pointer.position) {
                            execute_zoom_bar_button(&mut s, button);
                            ctx.stop_propagation();
                            return;
                        }
                        if self.zoom_bar_contains(&s, pointer.position) {
                            ctx.stop_propagation();
                            return;
                        }
                        let point = self.point(pointer.position, &s);
                        let no_modifiers = !pointer.modifiers.shift
                            && !pointer.modifiers.control
                            && !pointer.modifiers.command;
                        if no_modifiers
                            && !s.inspector.pending_canvas()
                            && let Some((node, bounds, generation, slot, handle)) =
                                self.hit_selected_resize_handle(&s, pointer.position)
                        {
                            self.last_primary_click = None;
                            let group = vec![(node, slot)];
                            self.hovered_resize_handle = Some(handle);
                            self.drag = Some(Drag {
                                node,
                                revision: s.revision,
                                generation,
                                view_pan: s.pan,
                                view_bounds: s.canvas_bounds,
                                view_zoom: s.zoom,
                                view_size_mode: s.canvas_size_mode,
                                view_interaction_generation: s.canvas_interaction_generation,
                                start: point,
                                bounds,
                                slot,
                                current: slot,
                                resize: true,
                                resize_handle: Some(handle),
                                group_current: group.clone(),
                                group,
                                selection: s.selected_nodes.clone(),
                            });
                            ctx.set_cursor_icon(handle.cursor_icon());
                            ctx.capture_pointer();
                        } else {
                            let initial_selection = s.selected_nodes.clone();
                            let root_id = s.document.as_ref().map(|d| d.root);
                            let hit = s.preview.as_ref().and_then(|p| p.geometry()).and_then(|g| {
                                let doc = s.document.as_ref()?;
                                let n = Self::hit_preview(doc, g, doc.root, point)?;
                                Some((n.node, n.actual_bounds, g.generation))
                            });
                            let hit_is_empty_or_root = hit.is_none() || hit.map(|h| h.0) == root_id;
                            let double_click_text_node = if no_modifiers
                                && !pointer.modifiers.alt
                                && !s.read_only
                                && !s.busy
                                && !s.inspector.pending_canvas()
                                && let Some((node, _, _)) = hit
                                && Some(node) != root_id
                                && let Some(doc_node) =
                                    s.document.as_ref().and_then(|d| d.nodes.get(&node))
                                && is_inline_text_editable_tag(&doc_node.tag)
                            {
                                let now = std::time::Instant::now();
                                let is_double = self.last_primary_click.is_some_and(
                                    |(prev_node, prev_pos, prev_time)| {
                                        prev_node == node
                                            && (pointer.position - prev_pos).length() <= 6.0
                                            && now.saturating_duration_since(prev_time)
                                                <= std::time::Duration::from_millis(400)
                                    },
                                );
                                if is_double {
                                    self.last_primary_click = None;
                                    Some((node, doc_node.text.clone()))
                                } else {
                                    self.last_primary_click = Some((node, pointer.position, now));
                                    None
                                }
                            } else {
                                self.last_primary_click = None;
                                None
                            };
                            Self::select(&mut s, hit.map(|h| h.0), pointer.modifiers);
                            if let Some((node, text)) = double_click_text_node {
                                self.marquee = None;
                                self.drag = None;
                                self.reorder_drag = None;
                                self.context_menu = None;
                                self.alt_measure_held = false;
                                self.inline_text_edit =
                                    Some(InlineTextEdit::new(node, s.revision, text));
                                self.local_dirty = true;
                                ctx.set_cursor_icon(eui::CursorIcon::Text);
                                ctx.request_focus();
                                ctx.stop_propagation();
                                return;
                            }
                            if hit_is_empty_or_root
                                && !pointer.modifiers.control
                                && !pointer.modifiers.command
                            {
                                self.marquee = Some(MarqueeSelect {
                                    start_world: point,
                                    current_world: point,
                                    additive: pointer.modifiers.shift,
                                    initial_selection,
                                    active: false,
                                });
                                ctx.capture_pointer();
                            }
                            if let Some((node, bounds, generation)) = hit
                                && !s.read_only
                                && !s.busy
                                && !s.inspector.pending_canvas()
                                && let Some(slot) = incoming(&s)
                            {
                                let resize = s.selected_nodes.len() == 1
                                    && !ResizeHandle::for_slot(slot).is_empty()
                                    && (point - bounds.max).length() < 12.;
                                let resize_handle = resize.then_some(ResizeHandle::BottomRight);
                                let group = selected_move_roots(&s);
                                if no_modifiers
                                    && !group.is_empty()
                                    && (group.iter().all(|(_, slot)| {
                                        matches!(
                                            slot,
                                            StoredSlot::Anchor { .. } | StoredSlot::Canvas { .. }
                                        )
                                    }) || resize)
                                {
                                    self.hovered_resize_handle = resize_handle;
                                    self.drag = Some(Drag {
                                        node,
                                        revision: s.revision,
                                        generation,
                                        view_pan: s.pan,
                                        view_bounds: s.canvas_bounds,
                                        view_zoom: s.zoom,
                                        view_size_mode: s.canvas_size_mode,
                                        view_interaction_generation: s
                                            .canvas_interaction_generation,
                                        start: point,
                                        bounds,
                                        slot,
                                        current: slot,
                                        resize,
                                        resize_handle,
                                        group_current: group.clone(),
                                        group,
                                        selection: s.selected_nodes.clone(),
                                    });
                                    ctx.set_cursor_icon(resize_handle.map_or(
                                        eui::CursorIcon::Grabbing,
                                        ResizeHandle::cursor_icon,
                                    ));
                                    ctx.capture_pointer();
                                } else if no_modifiers
                                    && s.selected_nodes.len() == 1
                                    && !resize
                                    && let Some(doc) = s.document.as_ref()
                                    && let Some(parent) = doc.parent_of(node)
                                    && let Some(axis) = Self::linear_reorder_axis(&s, parent)
                                    && let Some(parent_node) = doc.nodes.get(&parent)
                                    && parent_node.children.len() >= 2
                                    && let Some(original_index) = parent_node
                                        .children
                                        .iter()
                                        .position(|link| link.child == node)
                                {
                                    let parent_bounds = s
                                        .preview
                                        .as_ref()
                                        .and_then(|p| p.geometry())
                                        .and_then(|g| g.nodes.get(&parent))
                                        .map(|n| n.actual_bounds)
                                        .unwrap_or(bounds);
                                    self.reorder_drag = Some(LinearReorderDrag {
                                        node,
                                        parent,
                                        axis,
                                        original_index,
                                        target_index: original_index,
                                        revision: s.revision,
                                        generation,
                                        view_pan: s.pan,
                                        view_bounds: s.canvas_bounds,
                                        view_zoom: s.zoom,
                                        view_size_mode: s.canvas_size_mode,
                                        view_interaction_generation: s
                                            .canvas_interaction_generation,
                                        start: point,
                                        current: point,
                                        bounds,
                                        parent_bounds,
                                        indicator_line: None,
                                        can_drop: false,
                                        active: false,
                                    });
                                    ctx.capture_pointer();
                                }
                            }
                        }
                    } else {
                        let point = self.point(pointer.position, &s);
                        let viewport = s.viewport;
                        if let Some(preview) = &mut s.preview {
                            let _ = preview.update(
                                viewport,
                                eui::UiInput {
                                    pointer: Some(eui::PointerState {
                                        position: point,
                                        pressed: true,
                                        released: false,
                                    }),
                                    pointer_pressed: true,
                                    ..Default::default()
                                },
                            );
                        }
                    }
                }
            }

            ctx.stop_propagation();
        }
        if pointer.phase == editor_input::PointerPhase::Update {
            if let Some(last) = self.pan_drag.as_mut() {
                let delta = pointer.position - *last;
                *last = pointer.position;
                s.pan += delta;
                s.pan_inertia.cancel();
                ctx.set_cursor_icon(eui::CursorIcon::Grabbing);
                return;
            }
            let point = self.point(pointer.position, &s);
            if let Some(marquee) = &mut self.marquee {
                marquee.current_world = point;
                if !marquee.active
                    && (marquee.current_world - marquee.start_world).length() * s.zoom >= 4.0
                {
                    marquee.active = true;
                    self.last_primary_click = None;
                }
            } else if let Some(d) = &mut self.drag {
                let raw_delta = point - d.start;
                if raw_delta.length() > 0.0 {
                    self.last_primary_click = None;
                }
                let delta = if d.resize {
                    self.guides.clear();
                    if pointer.modifiers.alt {
                        raw_delta
                    } else {
                        Vec2::new(raw_delta.x.round(), raw_delta.y.round())
                    }
                } else {
                    let (snapped, guides) = snap_drag_delta(&s, d, raw_delta, pointer.modifiers);
                    self.guides = guides;
                    snapped
                };
                d.current = d.slot;
                if d.resize {
                    let handle = d.resize_handle.unwrap_or(ResizeHandle::BottomRight);
                    handle.apply_resize(&mut d.current, d.bounds, delta);
                    ctx.set_cursor_icon(handle.cursor_icon());
                } else if let StoredSlot::Anchor { x, y, .. } = &mut d.current {
                    fn shift(a: &mut StoredAnchorAxis, v: f32) {
                        match a {
                            StoredAnchorAxis::Point { offset, .. } => *offset += v,
                            StoredAnchorAxis::Stretch {
                                start_inset,
                                end_inset,
                                ..
                            } => {
                                *start_inset += v;
                                *end_inset -= v;
                            }
                        }
                    }
                    shift(x, delta.x);
                    shift(y, delta.y);
                } else if let StoredSlot::Canvas { x, y, .. } = &mut d.current {
                    *x += delta.x;
                    *y += delta.y;
                }
                if let Some(doc) = &s.document {
                    let mut draft = (**doc).clone();
                    d.group_current = if d.resize {
                        vec![(d.node, d.current)]
                    } else {
                        d.group
                            .iter()
                            .map(|(id, slot)| (*id, translated_slot(*slot, delta)))
                            .collect()
                    };
                    if draft
                        .set_layouts(
                            d.group_current.clone(),
                            &s.registry,
                            LayoutBudget::default(),
                        )
                        .is_err()
                    {
                        s.set_inspector_draft(&[]);
                        self.clear_transient();
                        return;
                    }
                    if let Some(preview) = &mut self.transient
                        && preview
                            .apply_layout_slots(&d.group_current, s.viewport)
                            .is_err()
                    {
                        self.transient = None;
                        self.transient_revision = None;
                    }
                    if self.transient.is_none() {
                        self.transient = LayoutPreview::build_with_shared_resources_and_theme(
                            &draft,
                            s.revision,
                            &s.registry,
                            LayoutBudget::default(),
                            s.font.clone(),
                            s.images.clone(),
                            s.theme,
                        )
                        .ok()
                        .and_then(|mut p| p.arrange(s.viewport).ok().map(|_| p));
                        if self.transient.is_some() {
                            self.transient_revision = Some(s.revision);
                        }
                    }
                    if self.transient.is_some() {
                        s.set_inspector_draft(&d.group_current);
                    } else {
                        s.set_inspector_draft(&[]);
                    }
                }
            } else if let Some(d) = &mut self.reorder_drag {
                d.current = point;
                if !d.active && (point - d.start).length() * s.zoom >= 4.0 {
                    d.active = true;
                    self.last_primary_click = None;
                }
                if d.active {
                    if let (Some(doc), Some(geometry)) = (
                        s.document.as_ref(),
                        s.preview.as_ref().and_then(|p| p.geometry()),
                    ) && let Some((target_index, indicator_line, can_drop)) =
                        Self::compute_linear_reorder_target(
                            doc, geometry, d.parent, d.node, d.axis, d.original_index, point,
                        )
                    {
                        d.target_index = target_index;
                        d.indicator_line = indicator_line;
                        d.can_drop = can_drop;
                    }
                    ctx.set_cursor_icon(eui::CursorIcon::Grabbing);
                }
            }
        }
        if pointer.phase == editor_input::PointerPhase::End {
            self.guides.clear();
            if self.pan_drag.take().is_some() {
                ctx.set_cursor_icon(if self.space_pan_held {
                    eui::CursorIcon::Grabbing
                } else {
                    eui::CursorIcon::Default
                });
                ctx.release_pointer();
                return;
            }
            if let Some(marquee) = self.marquee.take() {
                if marquee.active
                    && let (Some(doc), Some(geometry)) = (
                        s.document.as_ref(),
                        s.preview.as_ref().and_then(|p| p.geometry()),
                    )
                {
                    let mut nodes = marquee_intersecting_nodes(doc, geometry, marquee.world_rect());
                    if marquee.additive {
                        nodes.extend(marquee.initial_selection);
                        nodes.sort();
                        nodes.dedup();
                    }
                    let primary = nodes.first().copied();
                    if s.selected != primary || s.selected_nodes != nodes {
                        s.author_target_generation = s.author_target_generation.wrapping_add(1);
                        s.set_inspector_draft(&[]);
                        s.inspector.structure();
                    }
                    s.selected = primary;
                    s.selected_nodes = nodes.clone();
                    s.actions.push(UiAuthorAction::SelectMany { primary, nodes });
                }
                ctx.release_pointer();
            } else if let Some(d) = self.drag.take() {
                if d.group != d.group_current {
                    self.last_primary_click = None;
                }
                if Self::valid_drag(&s, &d)
                    && d.group != d.group_current
                    && d.group_current
                        .iter()
                        .all(|(_, slot)| slot.to_eui().is_ok())
                {
                    s.inspector.hand_off_canvas();
                    if d.selection.len() == 1 {
                        let (node, slot) = d.group_current[0];
                        s.actions.push(UiAuthorAction::SetSlot {
                            node,
                            revision: d.revision,
                            generation: Some(d.generation),
                            slot,
                        });
                    } else {
                        s.actions.push(UiAuthorAction::SetSlots {
                            edits: d.group_current,
                            revision: d.revision,
                            generation: Some(d.generation),
                        });
                    }
                } else {
                    s.set_inspector_draft(&[]);
                }
                self.hovered_resize_handle = self
                    .hit_selected_resize_handle(&s, pointer.position)
                    .map(|(_, _, _, _, handle)| handle);
                ctx.set_cursor_icon(
                    self.hovered_resize_handle
                        .map_or(eui::CursorIcon::Default, ResizeHandle::cursor_icon),
                );
                ctx.release_pointer();
            } else if let Some(d) = self.reorder_drag.take() {
                if d.active {
                    self.last_primary_click = None;
                }
                if d.active
                    && d.can_drop
                    && Self::valid_reorder_drag(&s, &d)
                    && d.target_index != d.original_index
                {
                    s.actions.push(UiAuthorAction::Reorder {
                        node: d.node,
                        index: d.target_index,
                        revision: d.revision,
                    });
                }
                self.hovered_resize_handle = self
                    .hit_selected_resize_handle(&s, pointer.position)
                    .map(|(_, _, _, _, handle)| handle);
                ctx.set_cursor_icon(
                    self.hovered_resize_handle
                        .map_or(eui::CursorIcon::Default, ResizeHandle::cursor_icon),
                );
                ctx.release_pointer();
            } else if matches!(self.kind, Kind::Canvas) && s.mode == UiAuthorMode::Preview {
                let point = self.point(pointer.position, &s);
                let viewport = s.viewport;
                if let Some(preview) = &mut s.preview {
                    let _ = preview.update(
                        viewport,
                        eui::UiInput {
                            pointer: Some(eui::PointerState {
                                position: point,
                                pressed: false,
                                released: true,
                            }),
                            ..Default::default()
                        },
                    );
                }
            }
        }
    }
}
