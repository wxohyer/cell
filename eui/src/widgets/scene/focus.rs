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

impl UiScene {
    /// Retire editing and deferred clipboard leases before an explicit host
    /// transition. Call before hiding/removing an ancestor so the old path exists.
    /// Does not alter logical focus or generate user actions.
    pub fn retire_widget_edit_session(
        &mut self,
        widget: WidgetId,
        suppress_blur_once: bool,
    ) -> bool {
        self.rebuild_widget_index();
        let Some(path) = self.widget_index.all_path(widget).map(<[_]>::to_vec) else {
            return false;
        };
        if visit_widget_mut_on_path(self.root.as_mut(), &path, |widget| {
            widget.retire_text_edit_session(suppress_blur_once);
        })
        .is_none()
        {
            return false;
        }
        if self.focus.current() == Some(widget) {
            self.focus.invalidate_lease();
        }
        self.dirty = true;
        true
    }

    /// Queue an accepted programmatic focus transfer without committing the
    /// previous field. Invalid targets and idle same-target requests have no
    /// retirement side effects. A newer same-target request cancels a queued
    /// transfer. Ordinary request_focus retains normal user blur behavior.
    pub fn request_focus_silent(&mut self, widget: WidgetId) -> bool {
        self.rebuild_widget_index();
        if !self
            .widget_index
            .active_state(widget)
            .is_some_and(WidgetState::accepts_programmatic_focus)
            || !self
                .widget_index
                .active_path(widget)
                .is_some_and(|path| self.focus.accepts_path(path))
        {
            return false;
        }
        if self.focus.current() == Some(widget) {
            // A newer same-owner request cancels an earlier queued transfer.
            // Release its one-shot suppression so the next real user blur submits.
            if self.focus.take_request().is_some() {
                self.retire_widget_edit_session(widget, false);
                self.request_focus(widget);
            }
            return true;
        }
        if let Some(previous) = self.focus.current() {
            self.retire_widget_edit_session(previous, true);
        }
        self.request_focus(widget);
        true
    }
}

pub(super) fn preserves_activation_focus(index: &WidgetTreeIndex, path: &[WidgetId]) -> bool {
    path.iter().any(|id| {
        index.active_state(*id).is_some_and(|state| {
            state.visibility.is_visible()
                && state.activation_focus_policy == crate::ActivationFocusPolicy::Preserve
        })
    })
}

impl UiScene {
    /// Highest-priority interactive overlay owning the keyboard context. A
    /// capturing overlay routes the stream to itself; a focus scope routes to
    /// its normal focused descendant. Hosts may choose semantic input contexts
    /// using this same read-only query before editor intents are dispatched.
    pub fn interaction_keyboard_owner(&self) -> Option<WidgetId> {
        let top = self.overlays.entries().iter().rev().find(|entry| {
            entry.pointer_policy != super::super::overlay::OverlayPointerPolicy::PassThrough
                || entry.focus_scope
        })?;
        let state = self.widget_index.active_state(top.owner)?;
        if !state.enabled || !state.visibility.is_visible() {
            return None;
        }
        if top.focus_scope
            || self.with_widget(top.owner, |widget| widget.captures_overlay_keyboard())?
        {
            Some(top.owner)
        } else {
            None
        }
    }

    pub fn overlay_keyboard_owned(&self) -> bool {
        self.interaction_keyboard_owner().is_some()
    }

    pub(super) fn refresh_overlay_keyboard_owner(&mut self) {
        let owner = self.interaction_keyboard_owner().filter(|owner| {
            self.with_widget(*owner, |widget| widget.captures_overlay_keyboard()) == Some(true)
        });
        if owner != self.overlay_keyboard_owner {
            self.overlay_keyboard_owner = owner;
            self.focus.invalidate_lease();
        }
    }
}
