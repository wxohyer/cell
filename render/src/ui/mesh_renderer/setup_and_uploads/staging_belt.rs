//! StagingBelt 生命周期 RAII 守卫（确保错误早退时仍正确 finish + recall）。

/// RAII guard for [`wgpu::util::StagingBelt`] writes within a single upload frame.
/// Ensures `finish()` + `recall()` run exactly once on both normal submission and
/// early-error/panic exits so mapped staging slices are never stranded across frames.
pub(super) trait BeltLifecycle {
    fn finish_belt(&mut self);
    fn recall_belt(&mut self);
}

impl BeltLifecycle for wgpu::util::StagingBelt {
    fn finish_belt(&mut self) {
        self.finish();
    }

    fn recall_belt(&mut self) {
        self.recall();
    }
}

pub(super) struct StagingBeltGuard<'a, B: BeltLifecycle = wgpu::util::StagingBelt> {
    belt: &'a mut B,
    dirty: bool,
    finished: bool,
    recalled: bool,
}

impl<'a, B: BeltLifecycle> StagingBeltGuard<'a, B> {
    pub(super) fn new(belt: &'a mut B) -> Self {
        Self {
            belt,
            dirty: false,
            finished: false,
            recalled: false,
        }
    }

    pub(super) fn belt_mut(&mut self) -> &mut B {
        self.dirty = true;
        self.belt
    }

    pub(super) fn finish_and_recall<R>(mut self, submit: impl FnOnce() -> R) -> R {
        if self.dirty && !self.finished {
            self.belt.finish_belt();
            self.finished = true;
        }
        let result = submit();
        if self.finished && !self.recalled {
            self.belt.recall_belt();
            self.recalled = true;
        }
        self.dirty = false;
        result
    }
}

impl<B: BeltLifecycle> Drop for StagingBeltGuard<'_, B> {
    fn drop(&mut self) {
        if self.dirty && !self.finished {
            self.belt.finish_belt();
            self.finished = true;
        }
        if self.finished && !self.recalled {
            self.belt.recall_belt();
            self.recalled = true;
        }
    }
}

#[cfg(test)]
mod staging_belt_guard_tests {
    use super::{BeltLifecycle, StagingBeltGuard};

    #[derive(Default)]
    struct MockBelt {
        events: Vec<&'static str>,
    }

    impl BeltLifecycle for MockBelt {
        fn finish_belt(&mut self) {
            self.events.push("finish");
        }

        fn recall_belt(&mut self) {
            self.events.push("recall");
        }
    }

    #[test]
    fn early_error_return_finishes_and_recalls_dirty_belt_once() {
        let mut belt = MockBelt::default();
        let res: Result<(), &'static str> = (|| {
            let mut guard = StagingBeltGuard::new(&mut belt);
            let _ = guard.belt_mut();
            Err("simulated budget error")
        })();
        assert_eq!(res, Err("simulated budget error"));
        assert_eq!(belt.events, vec!["finish", "recall"]);
    }

    #[test]
    fn clean_guard_without_writes_is_noop_on_drop() {
        let mut belt = MockBelt::default();
        {
            let _guard = StagingBeltGuard::new(&mut belt);
        }
        assert!(belt.events.is_empty());
    }

    #[test]
    fn normal_submit_runs_finish_before_submit_and_recall_after_once() {
        let mut belt = MockBelt::default();
        let mut submit_saw_finish = false;
        let out = {
            let mut guard = StagingBeltGuard::new(&mut belt);
            let _ = guard.belt_mut();
            guard.finish_and_recall(|| {
                submit_saw_finish = true;
                42
            })
        };
        assert!(submit_saw_finish);
        assert_eq!(out, 42);
        assert_eq!(belt.events, vec!["finish", "recall"]);
    }
}
