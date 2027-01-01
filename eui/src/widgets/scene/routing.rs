use super::*;

pub(super) use crate::geometry::rect_contains;

pub(super) fn blocks_host_pointer_at(root: &dyn Widget, position: Vec2) -> bool {
    match hit_result(root, position, Vec2::ZERO, true, false, None) {
        HitResult::Blocked => true,
        HitResult::Miss => false,
        HitResult::Target(path) => {
            host_pointer_interaction_on_path(root, &path, position, Vec2::ZERO)
        }
    }
}
pub(super) fn blocks_host_wheel_at(root: &dyn Widget, position: Vec2) -> bool {
    match hit_result(root, position, Vec2::ZERO, true, false, None) {
        HitResult::Blocked => true,
        HitResult::Miss => false,
        HitResult::Target(path) => wheel_input_on_path(root, &path, position, Vec2::ZERO),
    }
}
fn wheel_input_on_path(
    widget: &dyn Widget,
    path: &[WidgetId],
    position: Vec2,
    translation: Vec2,
) -> bool {
    if path.first().copied() != Some(widget.id()) {
        return false;
    }
    let translation = overlay_owner_translation(widget, translation);
    if widget.accepts_wheel_input_at(position - translation) {
        return true;
    }
    let Some(child) = path.get(1) else {
        return false;
    };
    let mut accepts = false;
    widget.visit_children(&mut |w| {
        if w.id() == *child {
            accepts = wheel_input_on_path(
                w,
                &path[1..],
                position,
                translation + widget.children_translation(),
            );
        }
    });
    accepts
}

fn host_pointer_interaction_on_path(
    widget: &dyn Widget,
    path: &[WidgetId],
    position: Vec2,
    translation: Vec2,
) -> bool {
    if path.first().copied() != Some(widget.id()) {
        return false;
    }
    if widget.is_focusable() || widget.captures_pointer_before_children(position - translation) {
        return true;
    }
    let Some(child) = path.get(1) else {
        return false;
    };
    let mut blocks = false;
    widget.visit_children(&mut |w| {
        if w.id() == *child {
            blocks = host_pointer_interaction_on_path(
                w,
                &path[1..],
                position,
                translation + widget.children_translation(),
            );
        }
    });
    blocks
}

pub(super) fn pointer_event_path(root: &dyn Widget, position: Vec2) -> Vec<WidgetId> {
    match hit_result(root, position, Vec2::ZERO, false, false, None) {
        HitResult::Target(path) => path,
        HitResult::Blocked => Vec::new(),
        HitResult::Miss if root.hit_test_behavior() == crate::HitTestBehavior::SelfAndChildren => {
            vec![root.id()]
        }
        HitResult::Miss => Vec::new(),
    }
}

pub(super) fn pointer_target_preserves_focus(
    widget: &dyn Widget,
    path: &[WidgetId],
    position: Vec2,
    translation: Vec2,
) -> bool {
    let Some((&id, descendants)) = path.split_first() else {
        return false;
    };
    if id != widget.id() {
        return false;
    }
    let translation = overlay_owner_translation(widget, translation);
    let Some(&child) = descendants.first() else {
        return widget.preserves_pointer_focus_at(position - translation);
    };
    with_all_child(widget, child, |child| {
        pointer_target_preserves_focus(
            child,
            descendants,
            position,
            translation + widget.children_translation(),
        )
    })
    .unwrap_or(false)
}

/// Check that the pending target's own priority surface wins. Its children
/// still have their old bounds, so a miss inside this branch cannot qualify.
pub(super) fn hits_pending_capture_surface(
    root: &dyn Widget,
    position: Vec2,
    surface: (WidgetId, Rect),
    capture: &[WidgetId],
) -> bool {
    matches!(
        hit_result(root, position, Vec2::ZERO, false, false, Some(surface)),
        HitResult::Target(path) if path == capture
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn dispatch_pointer_event_on_path(
    root: &mut dyn Widget,
    pointer: PointerState,
    button: PointerButton,
    kind: PointerEventKind,
    path: &[WidgetId],
    modifiers: UiModifiers,
    frame: &mut UiFrame,
    scratch: &mut FrameRoutingScratch,
) {
    crate::input_diagnostics::emit(
        "pointer_target",
        format_args!(
            "kind={kind:?} button={button:?} position={:?} target={:?} path_depth={}",
            pointer.position,
            path.last(),
            path.len()
        ),
    );
    let Some(&target) = path.last() else {
        // 选择加入局部图层的禁用表面阻断手势，
        // 不向摄像机祖先发送捕获/冒泡事件。
        return;
    };
    let event = UiEvent {
        kind: UiEventKind::Pointer(PointerEvent {
            kind,
            button,
            position: pointer.position,
            pressed: pointer.pressed,
            modifiers,
        }),
        target,
    };

    dispatch_event_along_path(root, path, &event, frame, scratch);
}

pub(super) fn dispatch_pointer_boundary_events(
    root: &mut dyn Widget,
    previous: &[WidgetId],
    current: &[WidgetId],
    pointer: PointerState,
    modifiers: UiModifiers,
    frame: &mut UiFrame,
    scratch: &mut FrameRoutingScratch,
) {
    let shared = previous
        .iter()
        .zip(current)
        .take_while(|(left, right)| left == right)
        .count();

    for depth in (shared..previous.len()).rev() {
        dispatch_pointer_event_on_path(
            root,
            pointer,
            PointerButton::Primary,
            PointerEventKind::Leave,
            &previous[..=depth],
            modifiers,
            frame,
            scratch,
        );
    }
    for depth in shared..current.len() {
        dispatch_pointer_event_on_path(
            root,
            pointer,
            PointerButton::Primary,
            PointerEventKind::Enter,
            &current[..=depth],
            modifiers,
            frame,
            scratch,
        );
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ScrollDispatchResult {
    /// 路径上没有容器消费本次滚轮增量。
    Unconsumed,
    /// 容器发生了实际逻辑滚动（或消耗了反向过冲回退）。
    Scrolled,
    /// 已抵达逻辑边界：视觉上触发了主题触边橡皮筋阻尼，但保持逻辑未消费语义。
    Overscrolled,
}

pub(super) fn scroll_along_path(
    root: &mut dyn Widget,
    path: &[WidgetId],
    delta: Vec2,
    touch_held: bool,
    momentum: bool,
    motion_theme: crate::MotionTheme,
) -> ScrollDispatchResult {
    let mut remaining = delta;
    let mut consumed = false;
    // Pass 1: unwind opposing overscroll (direct touch/wheel only), then try logical
    // scrolling on the innermost scrollable ancestor that still has room to move.
    for id in path.iter().rev().copied() {
        let result = visit_widget_mut(root, id, |widget| {
            let (next_remaining, unwound) = if momentum {
                (remaining, false)
            } else if let Some(sv) = widget
                .as_any_mut()
                .downcast_mut::<crate::widgets::ScrollView>()
            {
                sv.unwind_overscroll_delta(remaining, touch_held)
            } else if let Some(panel) = widget
                .as_any_mut()
                .downcast_mut::<crate::layout::panel::Panel>()
            {
                panel.unwind_overscroll_delta(remaining, touch_held)
            } else {
                (remaining, false)
            };
            let scrolled = if next_remaining.length_squared() <= f32::EPSILON {
                false
            } else if let Some(sv) = widget
                .as_any_mut()
                .downcast_mut::<crate::widgets::ScrollView>()
            {
                sv.scroll_logical_by(next_remaining)
            } else if let Some(panel) = widget
                .as_any_mut()
                .downcast_mut::<crate::layout::panel::Panel>()
            {
                panel.scroll_logical_by(next_remaining)
            } else {
                widget.handle_scroll(next_remaining)
            };
            (next_remaining, unwound, scrolled)
        });
        if let Some((next_remaining, unwound, scrolled)) = result {
            remaining = next_remaining;
            consumed |= unwound;
            if scrolled || (unwound && remaining.length_squared() <= f32::EPSILON) {
                return ScrollDispatchResult::Scrolled;
            }
        }
    }
    if consumed {
        return ScrollDispatchResult::Scrolled;
    }
    // Pass 2: every scrollable container along the path is at its boundary; apply
    // theme-aware rubber-band overscroll (or a single inertia bounce impulse for OS momentum).
    if motion_theme.scroll_bounce_spring().is_some() && remaining.length_squared() > f32::EPSILON {
        for id in path.iter().rev().copied() {
            let bounced = visit_widget_mut(root, id, |widget| {
                if let Some(sv) = widget
                    .as_any_mut()
                    .downcast_mut::<crate::widgets::ScrollView>()
                {
                    if momentum {
                        sv.apply_momentum_overscroll_delta(remaining, motion_theme)
                    } else {
                        sv.apply_overscroll_delta(remaining, touch_held, motion_theme)
                    }
                } else if let Some(panel) = widget
                    .as_any_mut()
                    .downcast_mut::<crate::layout::panel::Panel>()
                {
                    if momentum {
                        panel.apply_momentum_overscroll_delta(remaining, motion_theme)
                    } else {
                        panel.apply_overscroll_delta(remaining, touch_held, motion_theme)
                    }
                } else {
                    false
                }
            });
            if bounced == Some(true) {
                return ScrollDispatchResult::Overscrolled;
            }
        }
    }
    ScrollDispatchResult::Unconsumed
}

pub(super) fn dispatch_focus_transition(
    root: &mut dyn Widget,
    index: &WidgetTreeIndex,
    previous: Option<WidgetId>,
    current: Option<WidgetId>,
    origin: FocusOrigin,
    frame: &mut UiFrame,
    scratch: &mut FrameRoutingScratch,
) {
    if previous == current {
        return;
    }
    if let Some(previous) = previous
        && let Some(path) = index.all_path(previous)
    {
        let event = UiEvent {
            kind: UiEventKind::Focus(UiFocusEvent {
                kind: UiFocusEventKind::Out,
                origin,
            }),
            target: previous,
        };
        scratch.focus_invalidated = !index
            .active_state(previous)
            .is_some_and(|state| state.enabled && state.visibility.is_visible());
        dispatch_event_along_path(root, path, &event, frame, scratch);
        scratch.focus_invalidated = false;
    }
    if let Some(current) = current
        && let Some(path) = index.active_path(current)
    {
        let event = UiEvent {
            kind: UiEventKind::Focus(UiFocusEvent {
                kind: UiFocusEventKind::In,
                origin,
            }),
            target: current,
        };
        dispatch_event_along_path(root, path, &event, frame, scratch);
    }
}

pub(super) fn dispatch_semantic_input_events(
    root: &mut dyn Widget,
    index: &WidgetTreeIndex,
    focused: Option<WidgetId>,
    input: &UiInput,
    cancel: bool,
    frame: &mut UiFrame,
    scratch: &mut FrameRoutingScratch,
) {
    let target = focused.unwrap_or_else(|| root.id());
    let mut path = std::mem::take(&mut scratch.semantic_path_scratch);
    path.clear();
    if let Some(active) = index.active_path(target) {
        path.extend_from_slice(active);
    } else {
        path.push(root.id());
    }
    let mut events = std::mem::take(&mut scratch.semantic_events_scratch);
    events.clear();
    fill_semantic_input_events(
        input.activate,
        cancel,
        input.text_edit.as_ref(),
        input.modifiers,
        &mut events,
    );
    for kind in events.drain(..) {
        let event = UiEvent { kind, target };
        dispatch_event_along_path(root, &path, &event, frame, scratch);
    }
    path.clear();
    if path.capacity() > 64 {
        path.shrink_to(32);
    }
    if events.capacity() > 64 {
        events.shrink_to(32);
    }
    scratch.semantic_path_scratch = path;
    scratch.semantic_events_scratch = events;
}

fn fill_semantic_input_events(
    activate: bool,
    cancel: bool,
    text_edit: Option<&TextEditState>,
    modifiers: UiModifiers,
    events: &mut Vec<UiEventKind>,
) {
    let submit = text_edit.is_some_and(|edit| edit.submit);
    if submit {
        events.push(key_event(UiKey::Enter, 1, modifiers));
        events.push(UiEventKind::KeyState {
            key: input::UiInputKey::Enter,
            pressed: false,
            repeat: false,
            modifiers,
        });
    } else if activate {
        events.push(key_event(UiKey::Space, 1, modifiers));
        events.push(UiEventKind::KeyState {
            key: input::UiInputKey::Space,
            pressed: false,
            repeat: false,
            modifiers,
        });
    }
    if cancel {
        events.push(key_event(UiKey::Escape, 1, modifiers));
    }
    let Some(edit) = text_edit else {
        return;
    };
    for (key, repeat_count) in [
        (UiKey::Backspace, edit.backspace as u32),
        (UiKey::Delete, edit.delete as u32),
        (UiKey::ArrowLeft, edit.move_left as u32),
        (UiKey::ArrowRight, edit.move_right as u32),
        (UiKey::ArrowUp, edit.move_up as u32),
        (UiKey::ArrowDown, edit.move_down as u32),
        (UiKey::Home, u32::from(edit.move_to_start)),
        (UiKey::End, u32::from(edit.move_to_end)),
    ] {
        if repeat_count != 0 {
            events.push(key_event(key, repeat_count, modifiers));
        }
    }
    for (requested, command, text) in [
        (edit.select_all, UiCommand::SelectAll, None),
        (edit.copy, UiCommand::Copy, None),
        (edit.cut, UiCommand::Cut, None),
        (edit.paste.is_some(), UiCommand::Paste, edit.paste.clone()),
    ] {
        if requested {
            events.push(UiEventKind::Command(UiCommandEvent { command, text }));
        }
    }
    if let Some(text) = &edit.insert {
        events.push(UiEventKind::Text(UiTextEvent { text: text.clone() }));
    }
    if let Some(preedit) = &edit.preedit {
        events.push(UiEventKind::Ime(UiImeEvent {
            preedit: preedit.clone(),
            cursor: edit.preedit_cursor,
        }));
    }
}

pub(super) fn key_event(key: UiKey, repeat_count: u32, modifiers: UiModifiers) -> UiEventKind {
    UiEventKind::Key(UiKeyEvent {
        key,
        repeat_count,
        modifiers,
    })
}

pub(super) fn dispatch_event_along_path(
    root: &mut dyn Widget,
    path: &[WidgetId],
    event: &UiEvent,
    frame: &mut UiFrame,
    scratch: &mut FrameRoutingScratch,
) -> bool {
    if path.is_empty() {
        return false;
    }
    let min_depth = scratch
        .wheel_bubble_barrier
        .and_then(|barrier| path.iter().rposition(|&id| id == barrier))
        .unwrap_or(0);
    // 事件顺序固定为 Capture -> Target -> Bubble，与 Web UI 的传播模型一致。
    if dispatch_capture_phase(root, path, 0, min_depth, event, frame, scratch, Vec2::ZERO) {
        return true;
    }
    if dispatch_target_phase(root, path, 0, event, frame, scratch, Vec2::ZERO) {
        return true;
    }
    dispatch_bubble_phase(root, path, 0, min_depth, event, frame, scratch, Vec2::ZERO)
}

pub(super) fn accepts_routed_event(widget: &dyn Widget, event: &UiEvent) -> bool {
    (widget.visibility().is_visible() && widget.is_enabled())
        || matches!(&event.kind, UiEventKind::Pointer(pointer) if matches!(pointer.kind, PointerEventKind::Cancel | PointerEventKind::Leave))
        || matches!(&event.kind, UiEventKind::Focus(focus) if focus.kind == UiFocusEventKind::Out)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn dispatch_capture_phase(
    widget: &mut dyn Widget,
    path: &[WidgetId],
    depth: usize,
    min_depth: usize,
    event: &UiEvent,
    frame: &mut UiFrame,
    scratch: &mut FrameRoutingScratch,
    translation: Vec2,
) -> bool {
    if depth + 1 >= path.len() {
        return false;
    }

    if widget.id() != path[depth] {
        return false;
    }
    let translation = overlay_owner_translation(widget, translation);

    if depth >= min_depth {
        if !accepts_routed_event(widget, event) {
            return true;
        }
        let local_event = event_with_translation(event, translation);
        let mut ctx = EventContext::new_for_scene(
            UiEventPhase::Capture,
            event.target,
            widget.id(),
            path,
            scratch.focused_widget,
            scratch.focus_visible,
            scratch.motion_theme,
        );
        ctx.set_scene_translation(translation);
        ctx.set_window_focused(scratch.window_focused.unwrap_or(true));
        ctx.focus_invalidated = scratch.focus_invalidated;
        ctx.set_semantic_activation_target(scratch.semantic_activation_target);
        let semantic_activation = scratch.semantic_activation_target == Some(widget.id());
        ctx.set_activation_context(
            widget.activation_focus_policy() == crate::ActivationFocusPolicy::Preserve
                && (matches!(local_event.kind, UiEventKind::Pointer(_)) || semantic_activation),
            semantic_activation,
        );
        ctx.set_overlay_keyboard_target(scratch.overlay_keyboard_target == Some(widget.id()));
        widget.handle_event(&mut ctx, &local_event);
        let (propagation_stopped, output) = ctx.finish();
        merge_event_output(frame, scratch, output, widget.id(), event);
        frame.ui_events.push(UiEventRecord {
            widget: widget.id(),
            phase: UiEventPhase::Capture,
            event: local_event,
            propagation_stopped,
        });
        if propagation_stopped {
            return true;
        }
    }

    let child_translation = translation + widget.children_translation();
    if let Some(stopped) = with_semantics_event_child_mut(
        widget,
        path[depth + 1],
        event,
        bounded_edge(scratch, path[depth], path[depth + 1]),
        |child| {
            dispatch_capture_phase(
                child,
                path,
                depth + 1,
                min_depth,
                event,
                frame,
                scratch,
                child_translation,
            )
        },
    ) {
        return stopped;
    }

    false
}

pub(super) fn dispatch_target_phase(
    widget: &mut dyn Widget,
    path: &[WidgetId],
    depth: usize,
    event: &UiEvent,
    frame: &mut UiFrame,
    scratch: &mut FrameRoutingScratch,
    translation: Vec2,
) -> bool {
    if widget.id() != path[depth] {
        return false;
    }
    let translation = overlay_owner_translation(widget, translation);

    if depth + 1 < path.len() {
        let child_translation = translation + widget.children_translation();
        if let Some(halted) = with_semantics_event_child_mut(
            widget,
            path[depth + 1],
            event,
            bounded_edge(scratch, path[depth], path[depth + 1]),
            |child| {
                dispatch_target_phase(
                    child,
                    path,
                    depth + 1,
                    event,
                    frame,
                    scratch,
                    child_translation,
                )
            },
        ) && halted
        {
            return true;
        }
        return false;
    }

    if !accepts_routed_event(widget, event) {
        return true;
    }
    let local_event = event_with_translation(event, translation);
    let mut ctx = EventContext::new_for_scene(
        UiEventPhase::Target,
        event.target,
        widget.id(),
        path,
        scratch.focused_widget,
        scratch.focus_visible,
        scratch.motion_theme,
    );
    ctx.set_scene_translation(translation);
    ctx.set_window_focused(scratch.window_focused.unwrap_or(true));
    ctx.focus_invalidated = scratch.focus_invalidated;
    ctx.set_semantic_activation_target(scratch.semantic_activation_target);
    let semantic_activation = scratch.semantic_activation_target == Some(widget.id());
    ctx.set_activation_context(
        widget.activation_focus_policy() == crate::ActivationFocusPolicy::Preserve
            && (matches!(local_event.kind, UiEventKind::Pointer(_)) || semantic_activation),
        semantic_activation,
    );
    ctx.set_overlay_keyboard_target(scratch.overlay_keyboard_target == Some(widget.id()));
    widget.handle_event(&mut ctx, &local_event);
    let (propagation_stopped, output) = ctx.finish();
    merge_event_output(frame, scratch, output, widget.id(), event);
    frame.ui_events.push(UiEventRecord {
        widget: widget.id(),
        phase: UiEventPhase::Target,
        event: local_event,
        propagation_stopped,
    });
    propagation_stopped
}

#[allow(clippy::too_many_arguments)]
pub(super) fn dispatch_bubble_phase(
    widget: &mut dyn Widget,
    path: &[WidgetId],
    depth: usize,
    min_depth: usize,
    event: &UiEvent,
    frame: &mut UiFrame,
    scratch: &mut FrameRoutingScratch,
    translation: Vec2,
) -> bool {
    if widget.id() != path[depth] {
        return false;
    }
    let translation = overlay_owner_translation(widget, translation);

    let mut halted = false;
    if depth + 1 < path.len() {
        let child_translation = translation + widget.children_translation();
        halted = with_semantics_event_child_mut(
            widget,
            path[depth + 1],
            event,
            bounded_edge(scratch, path[depth], path[depth + 1]),
            |child| {
                dispatch_bubble_phase(
                    child,
                    path,
                    depth + 1,
                    min_depth,
                    event,
                    frame,
                    scratch,
                    child_translation,
                )
            },
        )
        .unwrap_or(false);
    }

    if halted || depth + 1 == path.len() || depth < min_depth {
        return halted;
    }

    let local_event = event_with_translation(event, translation);
    let mut ctx = EventContext::new_for_scene(
        UiEventPhase::Bubble,
        event.target,
        widget.id(),
        path,
        scratch.focused_widget,
        scratch.focus_visible,
        scratch.motion_theme,
    );
    ctx.set_scene_translation(translation);
    ctx.set_window_focused(scratch.window_focused.unwrap_or(true));
    ctx.focus_invalidated = scratch.focus_invalidated;
    ctx.set_semantic_activation_target(scratch.semantic_activation_target);
    let semantic_activation = scratch.semantic_activation_target == Some(widget.id());
    ctx.set_activation_context(
        widget.activation_focus_policy() == crate::ActivationFocusPolicy::Preserve
            && (matches!(local_event.kind, UiEventKind::Pointer(_)) || semantic_activation),
        semantic_activation,
    );
    ctx.set_overlay_keyboard_target(scratch.overlay_keyboard_target == Some(widget.id()));
    widget.handle_event(&mut ctx, &local_event);
    let (propagation_stopped, output) = ctx.finish();
    merge_event_output(frame, scratch, output, widget.id(), event);
    frame.ui_events.push(UiEventRecord {
        widget: widget.id(),
        phase: UiEventPhase::Bubble,
        event: local_event,
        propagation_stopped,
    });
    propagation_stopped
}

pub(super) fn event_with_translation(event: &UiEvent, translation: Vec2) -> UiEvent {
    if translation.length_squared() <= f32::EPSILON {
        return event.clone();
    }
    let mut local = event.clone();
    match &mut local.kind {
        UiEventKind::Pointer(pointer) => pointer.position -= translation,
        UiEventKind::Wheel(wheel) => wheel.position -= translation,
        UiEventKind::Zoom { position, .. } | UiEventKind::TouchpadScroll { position, .. } => {
            *position -= translation;
        }
        UiEventKind::FocusNavigation(_)
        | UiEventKind::Keypad { .. }
        | UiEventKind::KeyState { .. }
        | UiEventKind::Modifiers(_)
        | UiEventKind::Key(_)
        | UiEventKind::Text(_)
        | UiEventKind::Ime(_)
        | UiEventKind::Focus(_)
        | UiEventKind::Command(_)
        | UiEventKind::Frame { .. } => {}
    }
    local
}

pub(super) fn merge_event_output(
    frame: &mut UiFrame,
    scratch: &mut FrameRoutingScratch,
    output: EventOutput,
    owner: WidgetId,
    event: &UiEvent,
) {
    if crate::input_diagnostics::enabled() {
        for action in output.actions.iter().take(64) {
            crate::input_diagnostics::emit(
                "widget_action",
                format_args!(
                    "owner={owner:?} source={:?} kind={:?} sensitive={}",
                    action.source, action.kind, action.sensitive
                ),
            );
        }
    }
    scratch.clipboard_intents.extend(output.clipboard_intents);
    frame.actions.extend(output.actions);
    if let Some(requested) = output.focus_request {
        scratch.event_focus_request = Some(requested);
    }
    if let Some(request) = output.pointer_capture {
        // Enter/Leave follow the physical hit path, even during a captured drag.
        // A hovered widget must not redirect the following Move or Up.
        let boundary = matches!(&event.kind, UiEventKind::Pointer(pointer)
            if matches!(pointer.kind, PointerEventKind::Enter | PointerEventKind::Leave));
        if !boundary
            || (request == PointerCaptureRequest::Release
                && scratch.boundary_release_owner == Some(owner))
        {
            scratch.pointer_capture_request = Some(request);
        }
    }
    match output.invalidation {
        WidgetInvalidation::Clean => {}
        WidgetInvalidation::Paint => {
            scratch.event_paint_requested = true;
            scratch.event_paint_owners.insert(owner);
        }
        WidgetInvalidation::Layout => {
            scratch.layout_request_owners.insert(owner);
            if let Some(surface) = output.captured_move_layout_surface
                && owner == event.target
                && matches!(&event.kind, UiEventKind::Pointer(pointer)
                    if pointer.kind == PointerEventKind::Move
                        && pointer.button == PointerButton::Primary
                        && pointer.pressed)
            {
                scratch.captured_move_layout_surface = Some((owner, surface));
            } else {
                scratch.post_interaction_layout = true;
            }
        }
    }
    if let Some(cursor_icon) = output.cursor_icon {
        frame.cursor_icon = Some(cursor_icon);
    }
    if let Some(text) = output.clipboard_text {
        frame.clipboard_text = Some(text);
    }
}

pub(super) fn dismiss_overlay_entry(
    root: &mut dyn Widget,
    index: &WidgetTreeIndex,
    entry: &OverlayEntry,
    reason: OverlayDismissReason,
    pointer: Option<Vec2>,
    frame: &mut UiFrame,
    scratch: &mut FrameRoutingScratch,
) -> bool {
    // 输入回调可能已更新浮层策略或打开新的模态层。执行使用当前树重新
    // 校验屏障，不能把先前登记快照的关闭许可当作持续有效的输入权限。
    if !collect_overlay_manager(root).allows_dismissal(entry.owner, reason, pointer) {
        return false;
    }
    let Some(path) = index.active_path(entry.owner) else {
        return false;
    };
    let Some(update) =
        visit_widget_mut_on_path(root, path, |widget| widget.dismiss_overlay(reason)).flatten()
    else {
        return false;
    };
    merge_widget_update(frame, scratch, update, entry.owner);
    // 关闭可能只返回 Action，却已改变浮层登记、活动后代或焦点作用域。
    // 必须沿事务收尾请求重新绘制与收集；否则同批后续事件的预绘会清掉
    // Widget 脏标记，留下已关闭的旧 manager 候选，吞掉下一次 Escape。
    scratch.event_paint_requested = true;
    scratch.event_paint_owners.insert(entry.owner);
    true
}

pub(super) fn merge_widget_update(
    frame: &mut UiFrame,
    scratch: &mut FrameRoutingScratch,
    output: WidgetUpdate,
    widget_id: WidgetId,
) {
    if scratch.clipboard_intents.is_empty()
        && let Some(text) = &output.clipboard_text
    {
        scratch.clipboard_intents.push(crate::ClipboardIntent {
            source: widget_id,
            edit_revision: 0,
            operation: crate::ClipboardOperation::Copy,
            text: Some(text.clone()),
        });
    }
    scratch.clipboard_intents.extend(output.clipboard_intents);
    if output.layout_requested {
        scratch.post_interaction_layout = true;
        scratch.layout_request_owners.insert(widget_id);
    }
    if let Some(icon) = output.cursor_icon {
        frame.cursor_icon = Some(icon);
    }
    if output.focus_requested {
        scratch.event_focus_request = Some(widget_id);
    }
    if let Some(text) = output.clipboard_text {
        frame.clipboard_text = Some(text);
    }
    frame.actions.extend(output.actions);
}

pub(super) fn pointer_capture_path(
    event_path: &[WidgetId],
    request: PointerCaptureRequest,
) -> Option<Vec<WidgetId>> {
    match request {
        PointerCaptureRequest::Capture(widget) => event_path
            .iter()
            .position(|candidate| *candidate == widget)
            .map(|index| event_path[..=index].to_vec()),
        PointerCaptureRequest::Release => None,
    }
}

pub(super) fn with_event_child_mut<R>(
    widget: &mut dyn Widget,
    child_id: WidgetId,
    event: &UiEvent,
    f: impl FnOnce(&mut dyn Widget) -> R,
) -> Option<R> {
    if matches!(&event.kind, UiEventKind::Pointer(pointer) if pointer.kind == PointerEventKind::Cancel)
        || matches!(&event.kind, UiEventKind::Focus(focus) if focus.kind == UiFocusEventKind::Out)
    {
        with_all_child_mut(widget, child_id, f)
    } else {
        with_child_mut(widget, child_id, f)
    }
}

/// O(1) 检查控件是否存在任意子节点（含折叠/隐藏子节点）。
pub(super) fn has_any_child(widget: &dyn Widget) -> bool {
    let mut found = false;
    widget.visit_all_children(&mut |_| {
        found = true;
    });
    found
}

/// 仅检查被编辑子树；纯值/绘制变化保留原索引（零堆分配哈希）。
pub(super) fn interaction_signature(widget: &dyn Widget) -> u64 {
    use std::hash::{Hash, Hasher};
    fn collect(
        widget: &dyn Widget,
        hasher: &mut std::collections::hash_map::DefaultHasher,
        count: &mut u64,
    ) {
        *count = count.wrapping_add(1);
        widget.id().hash(hasher);
        std::mem::discriminant(&widget.visibility()).hash(hasher);
        widget.is_enabled().hash(hasher);
        widget.hit_test_visible().hash(hasher);
        std::mem::discriminant(&widget.hit_test_behavior()).hash(hasher);
        widget.blocks_disabled_descendants().hash(hasher);
        std::mem::discriminant(&widget.focus_policy()).hash(hasher);
        widget.tab_index().hash(hasher);
        widget.visit_all_children(&mut |child| collect(child, hasher, count));
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    let mut count = 0u64;
    collect(widget, &mut hasher, &mut count);
    count.hash(&mut hasher);
    hasher.finish()
}

pub(super) fn with_child_mut<F, R>(widget: &mut dyn Widget, child_id: WidgetId, f: F) -> Option<R>
where
    F: FnOnce(&mut dyn Widget) -> R,
{
    let mut callback = Some(f);
    let mut result = None;
    widget.visit_children_mut(&mut |child| {
        if result.is_none()
            && child.id() == child_id
            && let Some(callback) = callback.take()
        {
            result = Some(callback(child));
        }
    });
    result
}

pub(super) fn with_all_child<F, R>(widget: &dyn Widget, child_id: WidgetId, f: F) -> Option<R>
where
    F: FnOnce(&dyn Widget) -> R,
{
    let mut callback = Some(f);
    let mut result = None;
    widget.visit_all_children(&mut |child| {
        if result.is_none()
            && child.id() == child_id
            && let Some(callback) = callback.take()
        {
            result = Some(callback(child));
        }
    });
    result
}

pub(super) fn with_all_child_mut<F, R>(
    widget: &mut dyn Widget,
    child_id: WidgetId,
    f: F,
) -> Option<R>
where
    F: FnOnce(&mut dyn Widget) -> R,
{
    let mut callback = Some(f);
    let mut result = None;
    widget.visit_all_children_mut(&mut |child| {
        if result.is_none()
            && child.id() == child_id
            && let Some(callback) = callback.take()
        {
            result = Some(callback(child));
        }
    });
    result
}

pub(super) fn hit_test_path(widget: &dyn Widget, position: Vec2) -> Option<Vec<WidgetId>> {
    hit_test_path_with_translation(widget, position, Vec2::ZERO)
}

pub(super) fn hit_test_path_with_translation(
    widget: &dyn Widget,
    position: Vec2,
    translation: Vec2,
) -> Option<Vec<WidgetId>> {
    match hit_result(widget, position, translation, false, false, None) {
        HitResult::Target(path) => Some(path),
        HitResult::Blocked | HitResult::Miss => None,
    }
}

/// 一次命中仲裁的结果：未命中、目标路径或阻断；阻断不得退化为穿透。
enum HitResult {
    Miss,
    Target(Vec<WidgetId>),
    Blocked,
}

fn hit_result(
    widget: &dyn Widget,
    position: Vec2,
    translation: Vec2,
    block_disabled: bool,
    ancestor_disabled: bool,
    pending_surface: Option<(WidgetId, Rect)>,
) -> HitResult {
    let mut path = Vec::new();
    match hit_result_reversed(
        widget,
        position,
        translation,
        block_disabled,
        ancestor_disabled,
        pending_surface,
        &mut path,
    ) {
        HitOutcome::Target => {
            path.reverse();
            HitResult::Target(path)
        }
        HitOutcome::Blocked => HitResult::Blocked,
        HitOutcome::Miss => HitResult::Miss,
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum HitOutcome {
    Miss,
    Target,
    Blocked,
}

fn hit_result_reversed(
    widget: &dyn Widget,
    position: Vec2,
    translation: Vec2,
    block_disabled: bool,
    ancestor_disabled: bool,
    pending_surface: Option<(WidgetId, Rect)>,
    out_path: &mut Vec<WidgetId>,
) -> HitOutcome {
    let state = widget.widget_state_without_semantics();
    let local_position = position - translation;
    let behavior = widget.hit_test_behavior();
    if !state.visibility.is_visible()
        || !state.hit_test_visible
        || behavior == crate::HitTestBehavior::None
        || !rect_contains(state.bounds, local_position)
    {
        return HitOutcome::Miss;
    }
    let block_disabled = block_disabled || widget.blocks_disabled_descendants();
    let disabled = ancestor_disabled || !state.enabled;
    if disabled && !block_disabled {
        return HitOutcome::Miss;
    }
    if disabled && behavior == crate::HitTestBehavior::SelfAndChildren {
        return HitOutcome::Blocked;
    }
    if let Some((owner, surface)) = pending_surface
        && widget.id() == owner
    {
        return if rect_contains(surface, local_position) {
            out_path.push(owner);
            HitOutcome::Target
        } else {
            HitOutcome::Miss
        };
    }
    if widget.captures_pointer_before_children(local_position) {
        out_path.push(widget.id());
        return HitOutcome::Target;
    }

    // 子节点结果直接写入 out_path：start 之前是调用方已有内容，
    // start.. 始终保存当前最佳命中的反向路径。未命中或阻断的子节点在返回前
    // 把 out_path 截断回探测起点，因此每个容器节点不再需要单独分配路径缓冲。
    let start = out_path.len();
    let mut outcome = HitOutcome::Miss;
    if widget
        .hit_test_children_clip()
        .is_none_or(|clip| rect_contains(clip, local_position))
    {
        let child_translation = translation + widget.children_translation();
        widget.visit_children(&mut |child| {
            let probe_start = out_path.len();
            match hit_result_reversed(
                child,
                position,
                child_translation,
                block_disabled,
                disabled,
                pending_surface,
                out_path,
            ) {
                HitOutcome::Target => {
                    if outcome == HitOutcome::Target {
                        // 后出现的兄弟覆盖先前命中：移除先前最佳路径，保留本次探测路径。
                        out_path.drain(start..probe_start);
                    }
                    outcome = HitOutcome::Target;
                }
                HitOutcome::Blocked => {
                    out_path.truncate(start);
                    outcome = HitOutcome::Blocked;
                }
                HitOutcome::Miss => {
                    out_path.truncate(probe_start);
                }
            }
        });
    }
    match outcome {
        HitOutcome::Target => {
            out_path.push(widget.id());
            HitOutcome::Target
        }
        HitOutcome::Blocked => HitOutcome::Blocked,
        HitOutcome::Miss => {
            if behavior == crate::HitTestBehavior::ChildrenOnly {
                HitOutcome::Miss
            } else {
                out_path.push(widget.id());
                HitOutcome::Target
            }
        }
    }
}

fn bounded_edge(
    scratch: &FrameRoutingScratch,
    parent: WidgetId,
    child: WidgetId,
) -> Option<Option<usize>> {
    scratch.bounded_semantics_edges.as_ref().map(|edges| {
        edges
            .iter()
            .find(|(p, c, _)| *p == parent && *c == child)
            .map(|(_, _, slot)| *slot)
    })
}
fn with_semantics_event_child_mut<R>(
    widget: &mut dyn Widget,
    child_id: WidgetId,
    event: &UiEvent,
    bounded: Option<Option<usize>>,
    f: impl FnOnce(&mut dyn Widget) -> R,
) -> Option<R> {
    match bounded {
        None => with_event_child_mut(widget, child_id, event, f),
        Some(slot) => {
            let child = widget.bounded_semantics_child_mut(slot?)?;
            (child.id() == child_id).then(|| f(child))
        }
    }
}

#[cfg(test)]
mod overlay_dismissal_conformance_tests {
    use super::*;
    use crate::{Label, Modal, OverlayPanel, OverlaySlot, Popover};

    #[test]
    fn stale_background_dismissal_is_rejected_after_a_new_modal_becomes_visible() {
        for reason in [
            OverlayDismissReason::Escape,
            OverlayDismissReason::OutsidePointer,
        ] {
            let mut background = Popover::new("background");
            background.set_visible(true);
            let background_id = background.id();
            let mut modal = Modal::new(Box::new(Label::new("modal")));
            modal.set_visible(false);
            modal.set_dismiss_on_escape(false);
            modal.set_dismiss_on_background(false);
            let modal_id = modal.id();
            let mut root = OverlayPanel::new();
            root.push(background, OverlaySlot::default()).unwrap();
            root.push(modal, OverlaySlot::default()).unwrap();
            let mut scene = UiScene::new(root);
            scene.update(Vec2::new(500., 360.), UiInput::default());
            let candidate = match reason {
                OverlayDismissReason::Escape => scene.overlays.topmost_escape_dismissible(),
                _ => scene
                    .overlays
                    .topmost_outside_pointer_dismissible(Vec2::splat(-100.)),
            }
            .unwrap()
            .clone();
            assert_eq!(candidate.owner, background_id);
            scene
                .with_widget_mut_preserving_structure(modal_id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<Modal>()
                        .unwrap()
                        .set_visible(true);
                })
                .unwrap();
            let mut output = UiFrame::default();
            let mut scratch = FrameRoutingScratch::default();
            assert!(!dismiss_overlay_entry(
                scene.root.as_mut(),
                &scene.widget_index,
                &candidate,
                reason,
                (reason == OverlayDismissReason::OutsidePointer).then_some(Vec2::splat(-100.)),
                &mut output,
                &mut scratch,
            ));
            assert!(output.actions.is_empty());
            assert_eq!(
                scene.with_widget(background_id, |widget| widget
                    .as_any()
                    .downcast_ref::<Popover>()
                    .unwrap()
                    .is_visible()),
                Some(true)
            );
        }
    }

    #[test]
    fn stale_modal_dismissal_rechecks_the_updated_owner_policy() {
        let modal = Modal::new(Box::new(Label::new("modal")));
        let id = modal.id();
        let mut scene = UiScene::new(modal);
        scene.update(Vec2::new(500., 360.), UiInput::default());
        let candidate = scene.overlays.topmost_escape_dismissible().unwrap().clone();
        scene
            .with_widget_mut_preserving_structure(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Modal>()
                    .unwrap()
                    .set_dismiss_on_escape(false);
            })
            .unwrap();
        let mut output = UiFrame::default();
        let mut scratch = FrameRoutingScratch::default();
        assert!(!dismiss_overlay_entry(
            scene.root.as_mut(),
            &scene.widget_index,
            &candidate,
            OverlayDismissReason::Escape,
            None,
            &mut output,
            &mut scratch,
        ));
        assert!(output.actions.is_empty());
        assert_eq!(
            scene.with_widget(id, |widget| widget
                .as_any()
                .downcast_ref::<Modal>()
                .unwrap()
                .is_visible()),
            Some(true)
        );
    }

    #[test]
    fn stale_background_dismissal_is_rejected_after_a_nonmodal_popup_opens() {
        for reason in [
            OverlayDismissReason::Escape,
            OverlayDismissReason::OutsidePointer,
        ] {
            let mut background = Popover::new("background");
            background.set_visible(true);
            let background_id = background.id();
            let top = Popover::new("new popup");
            let top_id = top.id();
            let mut root = OverlayPanel::new();
            root.push(background, OverlaySlot::default()).unwrap();
            root.push(top, OverlaySlot::default()).unwrap();
            let mut scene = UiScene::new(root);
            scene.update(Vec2::new(500., 360.), UiInput::default());
            let pointer =
                (reason == OverlayDismissReason::OutsidePointer).then_some(Vec2::splat(-100.));
            let candidate = match pointer {
                Some(position) => scene.overlays.topmost_outside_pointer_dismissible(position),
                None => scene.overlays.topmost_escape_dismissible(),
            }
            .unwrap()
            .clone();
            assert_eq!(candidate.owner, background_id);
            scene
                .with_widget_mut_preserving_structure(top_id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<Popover>()
                        .unwrap()
                        .set_visible(true);
                })
                .unwrap();
            let mut output = UiFrame::default();
            let mut scratch = FrameRoutingScratch::default();
            assert!(!dismiss_overlay_entry(
                scene.root.as_mut(),
                &scene.widget_index,
                &candidate,
                reason,
                pointer,
                &mut output,
                &mut scratch,
            ));
            assert!(output.actions.is_empty());
            for id in [background_id, top_id] {
                assert_eq!(
                    scene.with_widget(id, |widget| widget
                        .as_any()
                        .downcast_ref::<Popover>()
                        .unwrap()
                        .is_visible()),
                    Some(true)
                );
            }
        }
    }

    #[test]
    fn successful_action_only_dismissal_requests_owner_paint_and_scope_refresh() {
        let mut popup = Popover::new("popup");
        popup.set_visible(true);
        let id = popup.id();
        let mut scene = UiScene::new(popup);
        scene.update(Vec2::new(500., 360.), UiInput::default());
        let candidate = scene.overlays.topmost_escape_dismissible().unwrap().clone();
        let mut output = UiFrame::default();
        let mut scratch = FrameRoutingScratch::default();
        assert!(dismiss_overlay_entry(
            scene.root.as_mut(),
            &scene.widget_index,
            &candidate,
            OverlayDismissReason::Escape,
            None,
            &mut output,
            &mut scratch,
        ));
        assert!(scratch.event_paint_requested);
        assert!(scratch.event_paint_owners.contains(&id));
        assert!(
            !scratch.post_interaction_layout,
            "closing a popup does not resize its trigger"
        );
        assert_eq!(output.actions.len(), 1);
        assert_eq!(output.actions[0].source, id);
        assert_eq!(output.actions[0].kind, crate::UiActionKind::Closed);
    }
}

#[cfg(test)]
mod hit_result_tests {
    use super::*;
    use crate::HitTestBehavior;
    use crate::widgets::widget::{WidgetPolicy, WidgetSurface};

    /// 仅用于命中仲裁测试的节点：显式矩形、策略与子节点，不参与布局。
    struct HitNode {
        id: WidgetId,
        bounds: Rect,
        policy: WidgetPolicy,
        children: Vec<Box<dyn Widget>>,
        translation: Vec2,
    }

    impl HitNode {
        fn new(bounds: Rect) -> Self {
            Self {
                id: uuid::Uuid::new_v4(),
                bounds,
                policy: WidgetPolicy::DEFAULT,
                children: Vec::new(),
                translation: Vec2::ZERO,
            }
        }

        fn with(mut self, edit: impl FnOnce(&mut WidgetPolicy)) -> Self {
            edit(&mut self.policy);
            self
        }

        fn child(mut self, child: HitNode) -> Self {
            self.children.push(Box::new(child));
            self
        }
    }

    impl Widget for HitNode {
        fn id(&self) -> WidgetId {
            self.id
        }
        fn preferred_size(&self) -> Vec2 {
            self.bounds.size()
        }
        fn layout(&mut self, _origin: Vec2, _max_size: Vec2) {}
        fn bounds(&self) -> Rect {
            self.bounds
        }
        fn render(&self, _renderer: &mut Renderer) {}
        fn mark_clean(&mut self) {}
        fn widget_policy(&self) -> WidgetPolicy {
            self.policy
        }
        fn as_surface(&self) -> Option<&dyn WidgetSurface> {
            Some(self)
        }
        fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
            for child in &self.children {
                visitor(child.as_ref());
            }
        }
        fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
            for child in &mut self.children {
                visitor(child.as_mut());
            }
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
        fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
            crate::widgets::widget::WidgetInvalidation::Clean
        }
    }

    impl WidgetSurface for HitNode {
        fn children_translation(&self) -> Vec2 {
            self.translation
        }
    }

    fn rect(min_x: f32, min_y: f32, max_x: f32, max_y: f32) -> Rect {
        Rect::from_min_max(Vec2::new(min_x, min_y), Vec2::new(max_x, max_y))
    }

    fn result(root: &HitNode, x: f32, y: f32) -> HitResult {
        hit_result(root, Vec2::new(x, y), Vec2::ZERO, false, false, None)
    }

    #[test]
    fn nested_containers_return_root_to_leaf_path() {
        let leaf = HitNode::new(rect(10.0, 10.0, 30.0, 30.0));
        let leaf_id = leaf.id;
        let middle = HitNode::new(rect(5.0, 5.0, 60.0, 60.0)).child(leaf);
        let middle_id = middle.id;
        let root = HitNode::new(rect(0.0, 0.0, 100.0, 100.0)).child(middle);
        let root_id = root.id;

        assert!(
            matches!(result(&root, 20.0, 20.0), HitResult::Target(path) if path == vec![root_id, middle_id, leaf_id])
        );
        // 落在中间容器但不在叶子上时，命中中间容器自身。
        assert!(
            matches!(result(&root, 50.0, 50.0), HitResult::Target(path) if path == vec![root_id, middle_id])
        );
        // 只落在根上时命中根。
        assert!(
            matches!(result(&root, 90.0, 90.0), HitResult::Target(path) if path == vec![root_id])
        );
        // 根之外未命中。
        assert!(matches!(result(&root, 150.0, 10.0), HitResult::Miss));
    }

    #[test]
    fn later_overlapping_sibling_overrides_earlier_one_and_misses_keep_best() {
        let earlier = HitNode::new(rect(0.0, 0.0, 40.0, 40.0))
            .child(HitNode::new(rect(0.0, 0.0, 20.0, 20.0)));
        let earlier_id = earlier.id;
        let earlier_leaf = earlier.children[0].id();
        let later = HitNode::new(rect(10.0, 10.0, 60.0, 60.0));
        let later_id = later.id;
        let trailing_miss = HitNode::new(rect(80.0, 80.0, 90.0, 90.0));
        let root = HitNode::new(rect(0.0, 0.0, 100.0, 100.0))
            .child(earlier)
            .child(later)
            .child(trailing_miss);
        let root_id = root.id;

        // 重叠区域由后出现的兄弟获得。
        assert!(
            matches!(result(&root, 15.0, 15.0), HitResult::Target(path) if path == vec![root_id, later_id])
        );
        // 只在先前兄弟内的点仍命中先前兄弟及其子节点。
        assert!(
            matches!(result(&root, 5.0, 5.0), HitResult::Target(path) if path == vec![root_id, earlier_id, earlier_leaf])
        );
        // 后面的兄弟未命中时保留先前的最佳路径。
        assert!(
            matches!(result(&root, 50.0, 50.0), HitResult::Target(path) if path == vec![root_id, later_id])
        );
    }

    #[test]
    fn blocked_child_clears_earlier_hit_unless_later_sibling_hits() {
        let earlier = HitNode::new(rect(0.0, 0.0, 50.0, 50.0));
        let earlier_id = earlier.id;
        let disabled =
            HitNode::new(rect(10.0, 10.0, 60.0, 60.0)).with(|policy| policy.enabled = false);
        let later = HitNode::new(rect(40.0, 40.0, 70.0, 70.0));
        let later_id = later.id;
        let blocker = HitNode::new(rect(0.0, 0.0, 100.0, 100.0))
            .with(|policy| policy.blocks_disabled_descendants = true)
            .child(earlier)
            .child(disabled)
            .child(later);
        let blocker_id = blocker.id;

        // 禁用且阻断后代的子节点清除先前命中，结果为阻断而不是穿透到容器。
        assert!(matches!(result(&blocker, 20.0, 20.0), HitResult::Blocked));
        assert!(hit_test_path(&blocker, Vec2::new(20.0, 20.0)).is_none());
        // 阻断之后出现的兄弟命中会覆盖阻断。
        assert!(
            matches!(result(&blocker, 45.0, 45.0), HitResult::Target(path) if path == vec![blocker_id, later_id])
        );
        // 阻断子节点之外仍命中先前兄弟。
        assert!(
            matches!(result(&blocker, 5.0, 5.0), HitResult::Target(path) if path == vec![blocker_id, earlier_id])
        );

        // 阻断向上传播穿过中间容器。
        let nested_disabled =
            HitNode::new(rect(10.0, 10.0, 60.0, 60.0)).with(|policy| policy.enabled = false);
        let middle = HitNode::new(rect(0.0, 0.0, 80.0, 80.0)).child(nested_disabled);
        let outer = HitNode::new(rect(0.0, 0.0, 100.0, 100.0))
            .with(|policy| policy.blocks_disabled_descendants = true)
            .child(HitNode::new(rect(0.0, 0.0, 50.0, 50.0)))
            .child(middle);
        assert!(matches!(result(&outer, 20.0, 20.0), HitResult::Blocked));
    }

    #[test]
    fn disabled_without_blocking_is_skipped_and_children_only_does_not_fall_back_to_self() {
        let disabled =
            HitNode::new(rect(10.0, 10.0, 60.0, 60.0)).with(|policy| policy.enabled = false);
        let root = HitNode::new(rect(0.0, 0.0, 100.0, 100.0)).child(disabled);
        let root_id = root.id;
        // 未开启阻断时，禁用子节点视为未命中，回退到父节点自身。
        assert!(
            matches!(result(&root, 20.0, 20.0), HitResult::Target(path) if path == vec![root_id])
        );

        let pass_leaf = HitNode::new(rect(10.0, 10.0, 30.0, 30.0));
        let pass_leaf_id = pass_leaf.id;
        let children_only = HitNode::new(rect(0.0, 0.0, 100.0, 100.0))
            .with(|policy| policy.hit_test_behavior = HitTestBehavior::ChildrenOnly)
            .child(pass_leaf);
        let children_only_id = children_only.id;
        assert!(
            matches!(result(&children_only, 20.0, 20.0), HitResult::Target(path) if path == vec![children_only_id, pass_leaf_id])
        );
        // ChildrenOnly 容器在子节点都未命中时整体未命中。
        assert!(matches!(
            result(&children_only, 70.0, 70.0),
            HitResult::Miss
        ));

        // ChildrenOnly 的未命中不会覆盖同级先前命中，也不会退化为命中自身。
        let under = HitNode::new(rect(0.0, 0.0, 100.0, 100.0));
        let under_id = under.id;
        let overlay = HitNode::new(rect(0.0, 0.0, 100.0, 100.0))
            .with(|policy| policy.hit_test_behavior = HitTestBehavior::ChildrenOnly)
            .child(HitNode::new(rect(10.0, 10.0, 30.0, 30.0)));
        let overlay_leaf = overlay.children[0].id();
        let overlay_id = overlay.id;
        let stack = HitNode::new(rect(0.0, 0.0, 100.0, 100.0))
            .with(|policy| policy.hit_test_behavior = HitTestBehavior::ChildrenOnly)
            .child(under)
            .child(overlay);
        let stack_id = stack.id;
        assert!(
            matches!(result(&stack, 70.0, 70.0), HitResult::Target(path) if path == vec![stack_id, under_id])
        );
        assert!(
            matches!(result(&stack, 20.0, 20.0), HitResult::Target(path) if path == vec![stack_id, overlay_id, overlay_leaf])
        );
    }

    #[test]
    fn children_translation_is_applied_to_descendants() {
        let mut leaf = HitNode::new(rect(10.0, 60.0, 30.0, 80.0));
        leaf.translation = Vec2::ZERO;
        let leaf_id = leaf.id;
        let mut scroll = HitNode::new(rect(0.0, 0.0, 100.0, 100.0)).child(leaf);
        scroll.translation = Vec2::new(0.0, -50.0);
        let scroll_id = scroll.id;
        // 子节点局部坐标 60..80 经 -50 平移后显示在 10..30。
        assert!(
            matches!(result(&scroll, 20.0, 20.0), HitResult::Target(path) if path == vec![scroll_id, leaf_id])
        );
        assert!(
            matches!(result(&scroll, 20.0, 70.0), HitResult::Target(path) if path == vec![scroll_id])
        );
    }
}
