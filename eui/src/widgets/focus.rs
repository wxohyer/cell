use super::WidgetId;

/// Describes why the current keyboard focus changed.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum FocusOrigin {
    #[default]
    Programmatic,
    Pointer,
    Keyboard,
    Restore,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ModalFocusScope {
    pub owner: WidgetId,
    pub roots: Vec<WidgetId>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct FocusScope {
    owner: WidgetId,
    roots: Vec<WidgetId>,
    restore: Option<WidgetId>,
}

/// Owns global focus, navigation requests, modality, and nested focus scopes.
#[derive(Debug, Default)]
pub struct FocusManager {
    current: Option<WidgetId>,
    generation: u64,
    visible: bool,
    origin: FocusOrigin,
    pending_traversal: i8,
    pending_request: Option<WidgetId>,
    scopes: Vec<FocusScope>,
}

impl FocusManager {
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    pub(crate) fn invalidate_lease(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }

    pub fn current(&self) -> Option<WidgetId> {
        self.current
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn origin(&self) -> FocusOrigin {
        self.origin
    }

    pub fn active_scope(&self) -> Option<WidgetId> {
        self.scopes.last().map(|scope| scope.owner)
    }

    pub(crate) fn active_roots(&self) -> Option<&[WidgetId]> {
        self.scopes.last().map(|scope| scope.roots.as_slice())
    }

    pub fn request_next(&mut self) {
        self.pending_traversal = self.pending_traversal.saturating_add(1);
    }

    pub fn request_previous(&mut self) {
        self.pending_traversal = self.pending_traversal.saturating_sub(1);
    }

    pub fn request(&mut self, widget: WidgetId) {
        self.pending_request = Some(widget);
    }

    pub(crate) fn take_traversal(&mut self) -> i8 {
        std::mem::take(&mut self.pending_traversal)
    }

    pub(crate) fn take_request(&mut self) -> Option<WidgetId> {
        self.pending_request.take()
    }

    pub(crate) fn set_pointer_focus(&mut self, widget: Option<WidgetId>) -> bool {
        self.set(widget, false, FocusOrigin::Pointer)
    }

    pub(crate) fn set_keyboard_focus(&mut self, widget: Option<WidgetId>) -> bool {
        self.set(widget, widget.is_some(), FocusOrigin::Keyboard)
    }

    pub(crate) fn set_programmatic_focus(&mut self, widget: Option<WidgetId>) -> bool {
        self.set(widget, false, FocusOrigin::Programmatic)
    }

    pub(crate) fn clear(&mut self) -> bool {
        self.set(None, false, FocusOrigin::Programmatic)
    }

    pub(crate) fn accepts_path(&self, path: &[WidgetId]) -> bool {
        self.active_roots()
            .is_none_or(|roots| roots.iter().any(|root| path.contains(root)))
    }

    /// Synchronizes the focus-scope stack with the visible modal chain.
    pub(crate) fn sync_modal_scopes(
        &mut self,
        scopes: &[ModalFocusScope],
        is_valid_external_focus: impl Fn(WidgetId, WidgetId, &[WidgetId]) -> bool,
    ) -> bool {
        let common = self
            .scopes
            .iter()
            .map(|scope| scope.owner)
            .zip(scopes.iter().map(|scope| scope.owner))
            .take_while(|(current, next)| current == next)
            .count();
        let mut changed = false;

        while self.scopes.len() > common {
            let scope = self.scopes.pop().expect("scope length checked");
            // A multi-root task may end while focus is in a persistent external
            // surface, such as its read-only Console. Keep that actual focus and
            // its clipboard/IME lease. Ordinary single-root Modal restoration,
            // and focus in the disappearing task itself, retain the old behavior.
            let keep_external = scope.roots.len() > 1
                && self.current.is_some_and(|current| {
                    is_valid_external_focus(current, scope.owner, &scope.roots)
                });
            if !keep_external {
                changed |= self.set(scope.restore, false, FocusOrigin::Restore);
            }
        }

        for (current, next) in self.scopes.iter_mut().zip(scopes).take(common) {
            current.roots.clone_from(&next.roots);
        }
        for scope in scopes.iter().skip(common) {
            self.scopes.push(FocusScope {
                owner: scope.owner,
                roots: scope.roots.clone(),
                restore: self.current,
            });
            changed |= self.set(None, false, FocusOrigin::Programmatic);
        }
        changed
    }

    pub(crate) fn validate_current(&mut self, valid: bool) -> bool {
        if self.current.is_none() || valid {
            false
        } else {
            self.clear()
        }
    }

    fn set(&mut self, widget: Option<WidgetId>, visible: bool, origin: FocusOrigin) -> bool {
        if self.current == widget && self.visible == visible && self.origin == origin {
            return false;
        }
        if self.current != widget {
            self.invalidate_lease();
        }
        self.current = widget;
        self.visible = visible && widget.is_some();
        self.origin = origin;
        true
    }
}
