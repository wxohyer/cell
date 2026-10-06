//! Host-owned recovery demand for a consumed CPU UI frame whose GPU preparation
//! was rejected. It is view state, not widget dirtiness or author-document state.
use render::core::resource_budget::ResourceBudgetError;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct UiPreparationRetry {
    pending: bool,
}

impl UiPreparationRetry {
    pub(super) fn prepared(&mut self) {
        self.pending = false;
    }

    pub(super) fn rejected(&mut self, error: ResourceBudgetError, had_pending_frames: bool) {
        // Retry only when existing submissions can release the resource pressure.
        // A failure with no pre-existing submissions is not made into a redraw
        // loop (including a transaction that exceeds the configured slot count).
        self.pending = had_pending_frames
            && matches!(
                error,
                ResourceBudgetError::Busy
                    | ResourceBudgetError::LimitExceeded("submitted frame count exceeded")
            );
    }

    #[cfg(any(test, target_arch = "wasm32"))]
    pub(super) fn pending(&self) -> bool {
        self.pending
    }

    /// Consume one recovery wake when rendering is permitted and prior frames
    /// have retired. Occlusion retains demand; device invalidation retires it.
    pub(super) fn take_ready(
        &mut self,
        drawing_allowed: bool,
        budget_valid: bool,
        frames_pending: bool,
    ) -> bool {
        if !budget_valid {
            self.pending = false;
        } else if drawing_allowed && !frames_pending && self.pending {
            self.pending = false;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consumed_ui_demand_survives_old_frame_success_then_wakes_once() {
        let mut retry = UiPreparationRetry::default();
        retry.rejected(
            ResourceBudgetError::LimitExceeded("submitted frame count exceeded"),
            true,
        );
        assert!(retry.pending());
        assert!(!retry.take_ready(true, true, true));
        // Rendering the old coherent frame must not erase this independent demand.
        assert!(retry.take_ready(true, true, false));
        assert!(!retry.take_ready(true, true, false));
        retry.prepared();
        assert!(!retry.pending());
    }

    #[test]
    fn occlusion_keeps_demand_and_resume_requests_one_redraw() {
        let mut retry = UiPreparationRetry::default();
        retry.rejected(ResourceBudgetError::Busy, true);
        assert!(!retry.take_ready(false, true, false));
        assert!(retry.pending());
        assert!(retry.take_ready(true, true, false));
        assert!(!retry.pending());
    }

    #[test]
    fn permanent_or_unbacked_failures_never_create_an_idle_redraw_loop() {
        for error in [
            ResourceBudgetError::DeviceLost,
            ResourceBudgetError::WrongDomain,
            ResourceBudgetError::KeyConflict,
            ResourceBudgetError::Overflow,
            ResourceBudgetError::AlreadyCommitted,
            ResourceBudgetError::DeviceBudgetExceeded,
            ResourceBudgetError::ConsumerBudgetExceeded,
            ResourceBudgetError::LimitExceeded("device resource count exceeded"),
            ResourceBudgetError::LimitExceeded("consumer resource count exceeded"),
            ResourceBudgetError::LimitExceeded("atlas resize requires matching UI mesh"),
            ResourceBudgetError::LimitExceeded("frame resource pin count exceeded"),
        ] {
            let mut retry = UiPreparationRetry::default();
            retry.rejected(error, true);
            assert!(!retry.take_ready(true, true, false), "{error:?}");
        }
        for error in [
            ResourceBudgetError::Busy,
            ResourceBudgetError::DeviceBudgetExceeded,
            ResourceBudgetError::ConsumerBudgetExceeded,
            ResourceBudgetError::LimitExceeded("submitted frame count exceeded"),
        ] {
            let mut retry = UiPreparationRetry::default();
            retry.rejected(error, false);
            assert!(!retry.take_ready(true, true, false), "{error:?}");
        }
    }

    #[test]
    fn invalidation_or_success_clears_previous_rejection() {
        let mut retry = UiPreparationRetry::default();
        retry.rejected(ResourceBudgetError::Busy, true);
        assert!(!retry.take_ready(true, false, false));
        assert!(!retry.pending());
        retry.rejected(
            ResourceBudgetError::LimitExceeded("submitted frame count exceeded"),
            true,
        );
        retry.prepared();
        assert!(!retry.take_ready(true, true, false));
    }
}
