use super::super::focus::ModalFocusScope;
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
    roots: Option<&[WidgetId]>,
) -> Option<WidgetId> {
    let focusable = index.focus_order(roots);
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

pub(super) fn sync_modal_focus(
    focus: &mut FocusManager,
    index: &WidgetTreeIndex,
    scopes: &[ModalFocusScope],
) -> bool {
    focus.sync_modal_scopes(scopes, |current, owner, roots| {
        index
            .active_state(current)
            .is_some_and(WidgetState::accepts_programmatic_focus)
            && index.active_path(current).is_some_and(|path| {
                !path.contains(&owner)
                    && roots
                        .iter()
                        .any(|root| *root != owner && path.contains(root))
            })
    })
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
        // Begin inside the task itself even when an earlier external root has
        // a lower TabIndex/document order (for example a toolbar Stop button).
        let initial = navigate_focus(index, None, 1, Some(&[scope]))
            .or_else(|| navigate_focus(index, None, 1, focus.active_roots()));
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
        let scopes = collect_modal_focus_scopes(self.root(), &self.widget_index, &self.overlays);
        let scope = scopes.last();
        let capturing = self.overlays.entries().iter().rev().find(|entry| {
            if entry.focus_scope
                || entry.pointer_policy == super::super::overlay::OverlayPointerPolicy::PassThrough
            {
                return false;
            }
            self.widget_index
                .active_state(entry.owner)
                .is_some_and(|state| state.enabled && state.visibility.is_visible())
                && self
                    .widget_index
                    .active_path(entry.owner)
                    .is_some_and(|path| {
                        scope.is_none_or(|scope| scope.roots.iter().any(|root| path.contains(root)))
                    })
                && self.with_widget(entry.owner, |widget| widget.captures_overlay_keyboard())
                    == Some(true)
        });
        capturing
            .map(|entry| entry.owner)
            .or_else(|| scope.map(|scope| scope.owner))
    }

    pub fn overlay_keyboard_owned(&self) -> bool {
        self.interaction_keyboard_owner().is_some()
    }

    pub(super) fn refresh_overlay_keyboard_owner(&mut self) {
        let owner = self.interaction_keyboard_owner().filter(|owner| {
            !self
                .overlays
                .entries()
                .iter()
                .any(|entry| entry.owner == *owner && entry.focus_scope)
                && self.with_widget(*owner, |widget| widget.captures_overlay_keyboard())
                    == Some(true)
        });
        if owner != self.overlay_keyboard_owner {
            self.overlay_keyboard_owner = owner;
            self.focus.invalidate_lease();
        }
    }
}

/// Build one shared modal-root policy for focus routing and keyboard arbitration.
pub(super) fn collect_modal_focus_scopes(
    root: &dyn Widget,
    index: &WidgetTreeIndex,
    overlays: &OverlayManager,
) -> Vec<ModalFocusScope> {
    let owners = overlays
        .focus_scopes()
        .filter(|owner| {
            index
                .active_state(*owner)
                .is_some_and(|state| state.enabled && state.visibility.is_visible())
        })
        .collect::<Vec<_>>();
    owners
        .iter()
        .copied()
        .filter_map(|owner| {
            let mut roots = vec![owner];
            visit_widget_on_path(root, index.active_path(owner)?, |widget| {
                for extra in widget.overlay_focus_roots() {
                    let allowed = index.active_path(*extra).is_some_and(|path| {
                        // External roots cannot reopen a different modal's subtree.
                        // The owner's own subtree remains allowed independently.
                        path.contains(&owner)
                            || !owners
                                .iter()
                                .any(|other| *other != owner && path.contains(other))
                    });
                    if allowed && !roots.contains(extra) {
                        roots.push(*extra);
                    }
                }
            });
            Some(ModalFocusScope { owner, roots })
        })
        .collect()
}

impl UiScene {
    pub(super) fn cancel_invalid_pointer_capture(
        &mut self,
        modifiers: UiModifiers,
        frame: &mut UiFrame,
    ) {
        if self.pointer_capture.as_ref().is_none_or(|path| {
            self.window_focused
                && self.focus.accepts_path(path)
                && path.last().is_some_and(|id| {
                    self.widget_index
                        .active_state(*id)
                        .is_some_and(WidgetState::accepts_pointer)
                        && self.widget_index.active_path(*id) == Some(path.as_slice())
                })
        }) {
            return;
        }
        let path = self.pointer_capture.take().expect("capture was checked");
        dispatch_pointer_event_on_path(
            self.root.as_mut(),
            PointerState {
                position: self.last_pointer_position.unwrap_or(Vec2::ZERO),
                pressed: false,
                released: false,
            },
            self.pointer_capture_button,
            PointerEventKind::Cancel,
            &path,
            modifiers,
            frame,
        );
        frame.pointer_capture_request = None;
    }
}
