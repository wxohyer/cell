//! Only process-local image identities: no pixels, GPU ownership or author authority.
use cell_graphics::paint_image::ExternalImageId;
use std::collections::BTreeSet;

pub(super) struct SceneImageRetirement {
    current: ExternalImageId,
    registered: bool,
    // Normally one ID: Host drains before any new producer. Keep all observed
    // registrations if control turns coalesce; never overwrite an older retirement.
    // Production IDs enter here only after registry admission, so this small set
    // is bounded by the same window's ExternalImageRegistry capacity.
    retired: BTreeSet<ExternalImageId>,
}
impl Default for SceneImageRetirement {
    fn default() -> Self {
        Self {
            current: ExternalImageId::new(),
            registered: false,
            retired: BTreeSet::new(),
        }
    }
}
impl SceneImageRetirement {
    pub(super) fn id(&self) -> ExternalImageId {
        self.current
    }
    /// The shared encoder reports the actual registry lookup, including on errors.
    pub(super) fn observe_registered(&mut self, registered: bool) {
        self.registered = registered;
    }
    pub(super) fn retire(&mut self) -> bool {
        if !std::mem::take(&mut self.registered) {
            return false;
        }
        self.retired.insert(self.current);
        self.current = ExternalImageId::new();
        true
    }
    pub(super) fn drain(&mut self, mut unregister: impl FnMut(ExternalImageId)) {
        for id in std::mem::take(&mut self.retired) {
            unregister(id);
        }
    }
}
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    #[test]
    fn repeated_stop_without_a_registered_target_creates_no_retirement_or_id_churn() {
        let mut state = SceneImageRetirement::default();
        let id = state.id();
        for _ in 0..16 {
            assert!(!state.retire());
        }
        assert_eq!(state.id(), id);
        state.drain(|_| panic!("unregistered IDs must not become background work"));
    }
    #[test]
    fn stop_then_immediate_replacement_never_loses_old_ids_or_retires_the_new_binding() {
        let mut state = SceneImageRetirement::default();
        let old = state.id();
        state.observe_registered(true);
        assert!(state.retire());
        let replacement = state.id();
        assert_ne!(old, replacement);
        assert!(!state.retire());
        state.observe_registered(true);
        assert!(state.retire());
        let latest = state.id();
        assert_ne!(replacement, latest);
        let mut retired = Vec::new();
        state.drain(|id| retired.push(id));
        assert_eq!(retired, vec![old, replacement]);
        assert!(!retired.contains(&latest));
        state.drain(|_| panic!("retirement drains exactly once"));
    }
}
