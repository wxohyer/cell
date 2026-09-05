use super::*;

pub(super) fn commit_event_focus_request(
    root: &mut dyn Widget,
    index: &WidgetTreeIndex,
    focus: &mut FocusManager,
    window_focused: bool,
    announced_focus: &mut Option<WidgetId>,
    frame: &mut UiFrame,
) -> bool {
    let changed = frame.event_focus_request.take().is_some_and(|requested| {
        let accepted = index
            .active_path(requested)
            .is_some_and(|path| focus.accepts_path(path));
        accepted
            && index
                .active_state(requested)
                .is_some_and(WidgetState::accepts_programmatic_focus)
            && focus.set_programmatic_focus(Some(requested))
    });
    let current_focus = focus.current();
    dispatch_focus_transition(
        root,
        index,
        *announced_focus,
        current_focus,
        focus.origin(),
        frame,
    );
    *announced_focus = current_focus;
    frame.focused_widget = current_focus;
    frame.focus_visible = window_focused && focus.is_visible();
    changed
}

pub(super) fn navigate_focus(
    index: &WidgetTreeIndex,
    current: Option<WidgetId>,
    direction: i8,
    scope: Option<WidgetId>,
) -> Option<WidgetId> {
    let focusable = index.focus_order(scope);
    if focusable.is_empty() {
        return None;
    }

    let current_index =
        current.and_then(|id| focusable.iter().position(|candidate| *candidate == id));
    let next_index = match (direction.is_positive(), current_index) {
        (true, Some(index)) => (index + 1) % focusable.len(),
        (false, Some(0)) => focusable.len() - 1,
        (false, Some(index)) => index - 1,
        (true, None) => 0,
        (false, None) => focusable.len() - 1,
    };
    Some(focusable[next_index])
}

pub(super) fn settle_focus(focus: &mut FocusManager, index: &WidgetTreeIndex) -> bool {
    let current_is_valid = focus.current().is_none_or(|current| {
        index
            .active_state(current)
            .is_some_and(WidgetState::accepts_programmatic_focus)
            && index
                .active_path(current)
                .is_some_and(|path| focus.accepts_path(path))
    });
    let mut changed = focus.validate_current(current_is_valid);
    if focus.current().is_none()
        && let Some(scope) = focus.active_scope()
    {
        let initial = navigate_focus(index, None, 1, Some(scope));
        changed |= focus.set_programmatic_focus(initial);
    }
    changed
}
