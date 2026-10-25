use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Debug, thiserror::Error)]
#[error("step rejected")]
struct StepError;
struct Step {
    before: i32,
    after: i32,
    charge: usize,
    memo: usize,
    fail_apply: bool,
    fail_revert: bool,
    merge: bool,
    key: Option<&'static str>,
    clones: Arc<AtomicUsize>,
    estimates: Arc<AtomicUsize>,
}
impl Clone for Step {
    fn clone(&self) -> Self {
        self.clones.fetch_add(1, Ordering::Relaxed); // diagnostic, no semantics
        Self {
            before: self.before,
            after: self.after,
            charge: self.charge,
            memo: self.memo,
            fail_apply: self.fail_apply,
            fail_revert: self.fail_revert,
            merge: self.merge,
            key: self.key,
            clones: self.clones.clone(),
            estimates: self.estimates.clone(),
        }
    }
}
impl Step {
    fn new(before: i32, after: i32, charge: usize) -> Self {
        Self {
            before,
            after,
            charge,
            memo: 0,
            fail_apply: false,
            fail_revert: false,
            merge: false,
            key: None,
            clones: Arc::new(AtomicUsize::new(0)),
            estimates: Arc::new(AtomicUsize::new(0)),
        }
    }
}
impl ReversibleOperation<i32> for Step {
    type Error = StepError;
    fn apply(&mut self, target: &mut i32) -> Result<(), StepError> {
        self.memo += 1;
        if self.fail_apply || *target != self.before {
            return Err(StepError);
        }
        *target = self.after;
        Ok(())
    }
    fn revert(&mut self, target: &mut i32) -> Result<(), StepError> {
        self.memo += 10;
        if self.fail_revert || *target != self.after {
            return Err(StepError);
        }
        *target = self.before;
        Ok(())
    }
    fn estimated_bytes(&self) -> usize {
        self.estimates.fetch_add(1, Ordering::Relaxed);
        self.charge
    }
    fn merge_key(&self) -> Option<&str> {
        self.key
    }
    fn try_merge(&mut self, newer: &Self) -> bool {
        self.memo += 1000; // Deliberately writes scratch even on false.
        if self.merge && self.after == newer.before {
            self.after = newer.after;
            self.charge = newer.charge;
            true
        } else {
            false
        }
    }
}
#[test]
fn root_capture_and_full_capacity_trim_never_clone_retained_operations_or_reestimate() {
    let clones = Arc::new(AtomicUsize::new(0));
    let estimates = Arc::new(AtomicUsize::new(0));
    let mut history = OperationHistory::default();
    let mut target = 0;
    for value in 0..1000 {
        let mut step = Step::new(value, value + 1, 1);
        step.clones = clones.clone();
        step.estimates = estimates.clone();
        history.execute(&mut target, step).unwrap();
    }
    clones.store(0, Ordering::Relaxed);
    estimates.store(0, Ordering::Relaxed);
    let retained = history.clone();
    let (undo, redo) = history.entries_for_backup();
    assert_eq!((undo.len(), redo.len()), (1000, 0));
    assert_eq!(history.estimated_undo_bytes(), 1000);
    assert_eq!(clones.load(Ordering::Relaxed), 0);
    assert_eq!(estimates.load(Ordering::Relaxed), 0);
    let mut next = Step::new(1000, 1001, 1);
    next.clones = clones.clone();
    next.estimates = estimates.clone();
    history.execute(&mut target, next).unwrap();
    assert_eq!(history.undo_len(), 1000);
    assert_eq!(history.entries_for_backup().0[0].before, 1);
    assert_eq!(retained.entries_for_backup().0[0].before, 0);
    assert_eq!(retained.next_undo().unwrap().after, 1000);
    assert_eq!(clones.load(Ordering::Relaxed), 0);
    assert_eq!(estimates.load(Ordering::Relaxed), 1);
}
#[test]
fn successful_direct_replay_keeps_scratch_but_prepared_replay_moves_original_entry() {
    let mut history = OperationHistory::default();
    let mut target = 0;
    history.execute(&mut target, Step::new(0, 1, 1)).unwrap();
    let original = history.clone();
    assert_eq!(original.next_undo().unwrap().memo, 1);
    history.undo(&mut target).unwrap();
    assert_eq!(history.next_redo().unwrap().memo, 11);
    history.redo(&mut target).unwrap();
    assert_eq!(history.next_undo().unwrap().memo, 12);
    assert_eq!(original.next_undo().unwrap().memo, 1);
    let mut prepared_path = original.clone();
    let mut candidate = 1;
    assert!(prepared_path.prepare_undo(&mut candidate).unwrap());
    assert!(prepared_path.commit_undo::<i32>());
    assert_eq!(prepared_path.next_redo().unwrap().memo, 1);
    assert!(prepared_path.prepare_redo(&mut candidate).unwrap());
    assert!(prepared_path.commit_redo::<i32>());
    assert_eq!(prepared_path.next_undo().unwrap().memo, 1);
}
#[test]
fn failure_and_false_merge_discard_mutating_scratch_and_keep_old_roots() {
    let mut history = OperationHistory::default();
    let mut target = 0;
    let mut first = Step::new(0, 1, 1);
    first.key = Some("step");
    history.execute(&mut target, first).unwrap();
    let retained = history.clone();
    let mut second = Step::new(1, 2, 1);
    second.key = Some("step");
    history.execute(&mut target, second).unwrap();
    assert_eq!(history.entries_for_backup().0[0].memo, 1);
    assert_eq!(retained.next_undo().unwrap().memo, 1);
    let mut failure = Step::new(2, 3, 1);
    failure.fail_apply = true;
    let before = history.clone();
    assert!(history.execute(&mut target, failure).is_err());
    assert_eq!(target, 2);
    assert!(Arc::ptr_eq(&history.root, &before.root));
    let mut bad = Step::new(0, 1, 1);
    bad.fail_revert = true;
    let mut failed_undo = OperationHistory::default();
    let mut target = 0;
    failed_undo.execute(&mut target, bad).unwrap();
    let before = failed_undo.clone();
    assert!(failed_undo.undo(&mut target).is_err());
    assert!(failed_undo.prepare_undo(&mut target).is_err());
    assert_eq!(target, 1);
    assert!(Arc::ptr_eq(&failed_undo.root, &before.root));
    assert_eq!(failed_undo.next_undo().unwrap().memo, 1);
    // Wrong target triggers redo failure after mutating operation scratch.
    let mut redo = retained.clone();
    let mut candidate = 1;
    redo.undo(&mut candidate).unwrap();
    candidate = 9;
    let before = redo.clone();
    assert!(redo.redo(&mut candidate).is_err());
    assert!(redo.prepare_redo(&mut candidate).is_err());
    assert_eq!(candidate, 9);
    assert!(Arc::ptr_eq(&redo.root, &before.root));
    assert_eq!(redo.next_redo().unwrap().memo, 11);
}
#[test]
fn wide_charge_handles_usize_max_without_post_acceptance_failure() {
    let limits = HistoryLimits::new(10, usize::MAX).unwrap();
    let mut history = OperationHistory::new(limits);
    let mut target = 0;
    history
        .execute(&mut target, Step::new(0, 1, usize::MAX - 1))
        .unwrap();
    let retained = history.clone();
    let prepared = history
        .prepare_execute(&mut target, Step::new(1, 2, usize::MAX - 1))
        .unwrap();
    assert!(history.matches_prepared(&prepared));
    history.commit_prepared::<i32>(prepared);
    assert_eq!(target, 2);
    assert_eq!(history.undo_len(), 1);
    assert_eq!(history.estimated_undo_bytes(), usize::MAX - 1);
    assert_eq!(retained.next_undo().unwrap().after, 1);
    history.undo(&mut target).unwrap();
    assert_eq!(target, 1);
    history.redo(&mut target).unwrap();
    assert_eq!(target, 2);
    assert!(
        OperationHistory::from_entries::<i32>(
            vec![Step::new(0, 1, usize::MAX), Step::new(1, 2, usize::MAX)],
            vec![],
            limits
        )
        .is_err()
    );
}
#[test]
fn stale_complete_plan_is_detected_before_acceptance_including_empty_root_aba() {
    let mut history = OperationHistory::default();
    let mut isolated = 0;
    let stale = history
        .prepare_execute(&mut isolated, Step::new(0, 1, 1))
        .unwrap();
    let same_root = history.clone();
    assert!(same_root.matches_prepared(&stale));
    let mut live = 0;
    history.execute(&mut live, Step::new(0, 2, 1)).unwrap();
    let accepted = history.clone();
    // Caller rejects before installing isolated target/root; never calls commit
    // for a stale plan. Late accepted history and author target both survive.
    assert!(!history.matches_prepared(&stale));
    assert_eq!(live, 2);
    assert!(Arc::ptr_eq(&history.root, &accepted.root));
    history.clear();
    assert!(!history.matches_prepared(&stale));
    assert_eq!(history.undo_len(), 0);
    assert_eq!(live, 2);
}
#[test]
fn explicit_legacy_materialization_preserves_both_stack_orders() {
    let limits = HistoryLimits::default();
    let history = OperationHistory::from_entries::<i32>(
        vec![Step::new(0, 1, 1), Step::new(1, 2, 1)],
        vec![Step::new(3, 4, 1), Step::new(2, 3, 1)],
        limits,
    )
    .unwrap();
    let (undo, redo) = history.entries_for_backup();
    let restored =
        OperationHistory::from_entries::<i32>(undo.to_vec(), redo.to_vec(), limits).unwrap();
    assert_eq!(
        restored
            .iter_undo()
            .map(|step| step.after)
            .collect::<Vec<_>>(),
        vec![1, 2]
    );
    assert_eq!(
        restored
            .iter_redo()
            .map(|step| step.after)
            .collect::<Vec<_>>(),
        vec![4, 3]
    );
    let mut mixed = restored.iter_redo();
    assert_eq!(mixed.next().unwrap().after, 4);
    assert_eq!(mixed.len(), 1);
    assert_eq!(mixed.next_back().unwrap().after, 3);
    assert_eq!(mixed.len(), 0);
}

#[test]
fn successful_merge_creates_new_entry_without_mutating_retained_root() {
    let mut history = OperationHistory::default();
    let mut target = 0;
    let mut first = Step::new(0, 1, 1);
    first.key = Some("step");
    first.merge = true;
    history.execute(&mut target, first).unwrap();
    let retained = history.clone();
    let mut second = Step::new(1, 2, 2);
    second.key = Some("step");
    let prepared = history.prepare_execute(&mut target, second).unwrap();
    assert!(history.matches_prepared(&prepared));
    assert_eq!(prepared.operation_for_acceptance().after, 2);
    history.commit_prepared::<i32>(prepared);
    assert_eq!(history.undo_len(), 1);
    assert_eq!(history.estimated_undo_bytes(), 2);
    assert_eq!(history.next_undo().unwrap().memo, 1001);
    assert_eq!(retained.next_undo().unwrap().after, 1);
    assert_eq!(retained.next_undo().unwrap().memo, 1);
    assert_eq!(retained.estimated_undo_bytes(), 1);
    history.undo(&mut target).unwrap();
    assert_eq!(target, 0);
    history.redo(&mut target).unwrap();
    assert_eq!(target, 2);
    assert_eq!(retained.next_undo().unwrap().after, 1);
}
