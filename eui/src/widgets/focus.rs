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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct FocusScope {
    owner: WidgetId,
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
        self.active_scope()
            .is_none_or(|owner| path.contains(&owner))
    }

    /// Synchronizes the focus-scope stack with the visible modal chain.
    pub(crate) fn sync_modal_scopes(&mut self, owners: &[WidgetId]) -> bool {
        let common = self
            .scopes
            .iter()
            .map(|scope| scope.owner)
            .zip(owners.iter().copied())
            .take_while(|(current, next)| current == next)
            .count();
        let mut changed = false;

        while self.scopes.len() > common {
            let scope = self.scopes.pop().expect("scope length checked");
            changed |= self.set(scope.restore, false, FocusOrigin::Restore);
        }

        for owner in owners.iter().copied().skip(common) {
            self.scopes.push(FocusScope {
                owner,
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
