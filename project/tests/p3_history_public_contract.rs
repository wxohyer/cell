//! The same public OperationHistory contract cases run on Native and in Chrome.
//! This suite owns only test operations. It does not inspect private roots/AVL
//! nodes, exercise Core seed persistence, or replace Native/Web App acceptance.
use db::{HistoryLimits, OperationHistory, OperationHistoryError, ReversibleOperation};
use std::cell::Cell;
use std::collections::VecDeque;
use std::fmt;
use std::rc::Rc;

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

const CHARGE: usize = 256;

#[derive(Clone, Default)]
struct Counters {
    clones: Rc<Cell<usize>>,
    estimates: Rc<Cell<usize>>,
}
impl Counters {
    fn reset(&self) {
        self.clones.set(0);
        self.estimates.set(0);
    }
}

struct Edit {
    before: i32,
    after: i32,
    charge: usize,
    memo: usize,
    fail_apply: bool,
    fail_revert: bool,
    merge: bool,
    key: Option<&'static str>,
    // A real owned payload: invoking Edit::clone would copy this allocation.
    payload: Vec<u8>,
    // Shared diagnostics do not affect apply/revert/merge/charge semantics.
    counters: Counters,
}
impl Clone for Edit {
    fn clone(&self) -> Self {
        self.counters.clones.set(self.counters.clones.get() + 1);
        Self {
            before: self.before,
            after: self.after,
            charge: self.charge,
            memo: self.memo,
            fail_apply: self.fail_apply,
            fail_revert: self.fail_revert,
            merge: self.merge,
            key: self.key,
            payload: self.payload.clone(),
            counters: self.counters.clone(),
        }
    }
}
impl Edit {
    fn new(before: i32, after: i32) -> Self {
        Self {
            before,
            after,
            charge: CHARGE,
            memo: 0,
            fail_apply: false,
            fail_revert: false,
            merge: false,
            key: None,
            payload: vec![before as u8; 64],
            counters: Counters::default(),
        }
    }
}
#[derive(Debug)]
struct ReplayError;
impl fmt::Display for ReplayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("test replay rejected")
    }
}
impl std::error::Error for ReplayError {}
impl ReversibleOperation<i32> for Edit {
    type Error = ReplayError;
    fn apply(&mut self, target: &mut i32) -> Result<(), Self::Error> {
        self.memo += 1;
        if self.fail_apply || *target != self.before {
            return Err(ReplayError);
        }
        *target = self.after;
        Ok(())
    }
    fn revert(&mut self, target: &mut i32) -> Result<(), Self::Error> {
        self.memo += 10;
        if self.fail_revert || *target != self.after {
            return Err(ReplayError);
        }
        *target = self.before;
        Ok(())
    }
    fn estimated_bytes(&self) -> usize {
        self.counters
            .estimates
            .set(self.counters.estimates.get() + 1);
        self.charge
    }
    fn merge_key(&self) -> Option<&str> {
        self.key
    }
    fn try_merge(&mut self, newer: &Self) -> bool {
        // Deliberate semantic scratch mutation even when merging is refused.
        self.memo += 1000;
        if self.merge && self.after == newer.before {
            self.after = newer.after;
            self.charge = newer.charge;
            true
        } else {
            false
        }
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn clone_and_full_capacity_capture_do_not_clone_owned_payloads_or_reestimate() {
    let counters = Counters::default();
    let mut history = OperationHistory::new(HistoryLimits::new(1000, 1000 * CHARGE).unwrap());
    let mut target = 0;
    for before in 0..1000 {
        let mut edit = Edit::new(before, before + 1);
        edit.counters = counters.clone();
        history.execute(&mut target, edit).unwrap();
    }
    counters.reset();
    let retained = history.clone();
    let another = retained.clone();
    let (undo, redo) = history.entries_for_backup();
    assert_eq!((undo.len(), redo.len()), (1000, 0));
    assert_eq!(history.estimated_undo_bytes(), 1000 * CHARGE);
    assert_eq!(undo.first().unwrap().before, 0);
    assert_eq!(undo.last().unwrap().after, 1000);
    assert_eq!(counters.clones.get(), 0);
    assert_eq!(counters.estimates.get(), 0);

    let mut next = Edit::new(1000, 1001);
    next.counters = counters.clone();
    history.execute(&mut target, next).unwrap();
    assert_eq!(history.undo_len(), 1000);
    assert_eq!(history.entries_for_backup().0[0].before, 1);
    assert_eq!(retained.entries_for_backup().0[0].before, 0);
    assert_eq!(another.next_undo().unwrap().after, 1000);
    assert_eq!(another.next_undo().unwrap().payload, vec![999u16 as u8; 64]);
    assert_eq!(counters.clones.get(), 0);
    assert_eq!(counters.estimates.get(), 1);
    history.clear();
    assert_eq!(history.undo_len(), 0);
    assert_eq!(retained.undo_len(), 1000);
    assert_eq!(retained.next_undo().unwrap().after, 1000);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn legacy_order_and_mixed_double_ended_views_have_exact_sizes() {
    let history = OperationHistory::from_entries::<i32>(
        (0..17)
            .map(|before| Edit::new(before, before + 1))
            .collect(),
        vec![Edit::new(19, 20), Edit::new(18, 19), Edit::new(17, 18)],
        HistoryLimits::default(),
    )
    .unwrap();
    let mut expected: VecDeque<_> = (1..=17).collect();
    let mut actual = history.iter_undo();
    for step in 0..17 {
        assert_eq!(actual.len(), expected.len());
        assert_eq!(actual.size_hint(), (expected.len(), Some(expected.len())));
        if step % 3 == 0 {
            assert_eq!(
                actual.next_back().map(|edit| edit.after),
                expected.pop_back()
            );
        } else {
            assert_eq!(actual.next().map(|edit| edit.after), expected.pop_front());
        }
    }
    assert!(actual.next().is_none());
    assert!(actual.next_back().is_none());
    assert_eq!(actual.len(), 0);
    let (undo, redo) = history.entries_for_backup();
    assert_eq!(undo.get(17).map(|edit| edit.after), None);
    assert_eq!(
        redo.iter().map(|edit| edit.after).collect::<Vec<_>>(),
        vec![20, 19, 18]
    );
    let imported =
        OperationHistory::from_entries::<i32>(undo.to_vec(), redo.to_vec(), history.limits())
            .unwrap();
    assert_eq!(
        imported
            .iter_undo()
            .map(|edit| edit.after)
            .collect::<Vec<_>>(),
        (1..=17).collect::<Vec<_>>()
    );
    assert_eq!(
        imported
            .iter_redo()
            .rev()
            .map(|edit| edit.after)
            .collect::<Vec<_>>(),
        vec![18, 19, 20]
    );
    let mut target = 17;
    let mut moved = imported.clone();
    assert!(moved.prepare_redo(&mut target).unwrap());
    assert!(moved.commit_redo::<i32>());
    assert_eq!(target, 18);
    assert_eq!(moved.next_undo().unwrap().after, 18);
    assert_eq!(history.next_undo().unwrap().after, 17);
    assert_eq!(history.redo_len(), 3);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn byte_budget_and_usize_max_trim_preserve_target_and_old_snapshot() {
    let mut history = OperationHistory::new(HistoryLimits::new(10, 3 * CHARGE).unwrap());
    let mut target = 0;
    for before in 0..3 {
        history
            .execute(&mut target, Edit::new(before, before + 1))
            .unwrap();
    }
    let retained = history.clone();
    history.execute(&mut target, Edit::new(3, 4)).unwrap();
    assert_eq!(target, 4);
    assert_eq!(history.undo_len(), 3);
    assert_eq!(history.estimated_undo_bytes(), 3 * CHARGE);
    assert_eq!(history.entries_for_backup().0[0].before, 1);
    assert_eq!(retained.entries_for_backup().0[0].before, 0);

    let limits = HistoryLimits::new(10, usize::MAX).unwrap();
    let mut wide = OperationHistory::new(limits);
    let mut target = 0;
    let mut first = Edit::new(0, 1);
    first.charge = usize::MAX - 1;
    wide.execute(&mut target, first).unwrap();
    let old = wide.clone();
    let mut second = Edit::new(1, 2);
    second.charge = usize::MAX - 1;
    let prepared = wide.prepare_execute(&mut target, second).unwrap();
    assert!(wide.matches_prepared(&prepared));
    wide.commit_prepared::<i32>(prepared);
    assert_eq!(target, 2);
    assert_eq!(wide.undo_len(), 1);
    assert_eq!(wide.estimated_undo_bytes(), usize::MAX - 1);
    assert_eq!(old.next_undo().unwrap().after, 1);
    wide.undo(&mut target).unwrap();
    assert_eq!(target, 1);
    wide.redo(&mut target).unwrap();
    assert_eq!(target, 2);
    let mut a = Edit::new(0, 1);
    let mut b = Edit::new(1, 2);
    a.charge = usize::MAX;
    b.charge = usize::MAX;
    assert!(matches!(
        OperationHistory::from_entries::<i32>(vec![a, b], vec![], limits),
        Err(OperationHistoryError::OperationTooLarge { .. })
    ));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn successful_and_false_merges_preserve_retained_entry_semantics() {
    let mut history = OperationHistory::default();
    let mut target = 0;
    let mut first = Edit::new(0, 1);
    first.key = Some("edit");
    first.merge = true;
    history.execute(&mut target, first).unwrap();
    let retained = history.clone();
    let mut newer = Edit::new(1, 2);
    newer.key = Some("edit");
    newer.charge = 2 * CHARGE;
    let prepared = history.prepare_execute(&mut target, newer).unwrap();
    assert!(history.matches_prepared(&prepared));
    assert_eq!(prepared.operation_for_acceptance().after, 2);
    history.commit_prepared::<i32>(prepared);
    assert_eq!(history.undo_len(), 1);
    assert_eq!(history.estimated_undo_bytes(), 2 * CHARGE);
    assert_eq!(history.next_undo().unwrap().memo, 1001);
    assert_eq!(retained.next_undo().unwrap().after, 1);
    assert_eq!(retained.next_undo().unwrap().memo, 1);
    assert_eq!(retained.estimated_undo_bytes(), CHARGE);
    history.undo(&mut target).unwrap();
    assert_eq!(target, 0);
    history.redo(&mut target).unwrap();
    assert_eq!(target, 2);

    let mut refused = OperationHistory::default();
    let mut target = 0;
    let mut first = Edit::new(0, 1);
    first.key = Some("refuse");
    refused.execute(&mut target, first).unwrap();
    let retained = refused.clone();
    let mut newer = Edit::new(1, 2);
    newer.key = Some("refuse");
    refused.execute(&mut target, newer).unwrap();
    assert_eq!(target, 2);
    assert_eq!(refused.undo_len(), 2);
    assert_eq!(refused.entries_for_backup().0[0].memo, 1);
    assert_eq!(retained.next_undo().unwrap().memo, 1);
    assert_eq!(retained.next_undo().unwrap().after, 1);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn direct_success_keeps_scratch_while_prepared_moves_original_entry() {
    let mut history = OperationHistory::default();
    let mut target = 0;
    history.execute(&mut target, Edit::new(0, 1)).unwrap();
    let original = history.clone();
    history.undo(&mut target).unwrap();
    assert_eq!(target, 0);
    assert_eq!(history.next_redo().unwrap().memo, 11);
    history.redo(&mut target).unwrap();
    assert_eq!(target, 1);
    assert_eq!(history.next_undo().unwrap().memo, 12);
    assert_eq!(original.next_undo().unwrap().memo, 1);

    let mut prepared_path = original.clone();
    let mut target = 1;
    assert!(prepared_path.prepare_undo(&mut target).unwrap());
    assert_eq!(target, 0);
    assert_eq!((prepared_path.undo_len(), prepared_path.redo_len()), (1, 0));
    assert!(prepared_path.commit_undo::<i32>());
    assert_eq!(prepared_path.next_redo().unwrap().memo, 1);
    assert!(prepared_path.prepare_redo(&mut target).unwrap());
    assert_eq!(target, 1);
    assert_eq!((prepared_path.undo_len(), prepared_path.redo_len()), (0, 1));
    assert!(prepared_path.commit_redo::<i32>());
    assert_eq!(prepared_path.next_undo().unwrap().memo, 1);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn rejected_oversize_and_failed_replay_keep_target_and_original_entries() {
    let limits = HistoryLimits::new(8, 2 * CHARGE).unwrap();
    let mut history = OperationHistory::new(limits);
    let mut target = 0;
    history.execute(&mut target, Edit::new(0, 1)).unwrap();
    history.undo(&mut target).unwrap();
    let original = history.clone();
    let mut too_large = Edit::new(0, 2);
    too_large.charge = 2 * CHARGE + 1;
    assert!(matches!(
        history.execute(&mut target, too_large),
        Err(OperationHistoryError::OperationTooLarge { .. })
    ));
    assert_eq!(target, 0);
    assert_eq!((history.undo_len(), history.redo_len()), (0, 1));
    let mut failing = Edit::new(0, 2);
    failing.fail_apply = true;
    assert!(history.execute(&mut target, failing).is_err());
    assert_eq!(target, 0);
    assert_eq!(history.next_redo().unwrap().memo, 11);
    target = 9;
    assert!(history.redo(&mut target).is_err());
    assert!(history.prepare_redo(&mut target).is_err());
    assert_eq!(target, 9);
    assert_eq!((history.undo_len(), history.redo_len()), (0, 1));
    assert_eq!(history.next_redo().unwrap().memo, 11);
    assert_eq!(original.next_redo().unwrap().memo, 11);

    let mut bad = Edit::new(0, 1);
    bad.fail_revert = true;
    let mut failed_undo = OperationHistory::default();
    let mut target = 0;
    failed_undo.execute(&mut target, bad).unwrap();
    let original = failed_undo.clone();
    assert!(failed_undo.undo(&mut target).is_err());
    assert!(failed_undo.prepare_undo(&mut target).is_err());
    assert_eq!(target, 1);
    assert_eq!((failed_undo.undo_len(), failed_undo.redo_len()), (1, 0));
    assert_eq!(failed_undo.next_undo().unwrap().memo, 1);
    assert_eq!(original.next_undo().unwrap().memo, 1);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn prepared_source_rejects_late_history_and_empty_root_aba_before_installation() {
    let mut history = OperationHistory::default();
    let mut isolated = 0;
    let stale = history
        .prepare_execute(&mut isolated, Edit::new(0, 1))
        .unwrap();
    assert_eq!(isolated, 1);
    assert_eq!(history.undo_len(), 0);
    let same_root = history.clone();
    assert!(same_root.matches_prepared(&stale));
    let mut live = 0;
    history.execute(&mut live, Edit::new(0, 2)).unwrap();
    assert!(!history.matches_prepared(&stale));
    // The public split protocol rejects before acceptance. Do not call commit
    // for stale source or replace the live target with its isolated candidate.
    assert_eq!(live, 2);
    assert_eq!(history.next_undo().unwrap().after, 2);
    history.clear();
    assert_eq!((history.undo_len(), history.redo_len()), (0, 0));
    assert!(!history.matches_prepared(&stale));
    assert_eq!(live, 2);
    let current = history.prepare_execute(&mut live, Edit::new(2, 3)).unwrap();
    assert!(history.matches_prepared(&current));
    history.commit_prepared::<i32>(current);
    assert_eq!(live, 3);
    assert_eq!(history.next_undo().unwrap().after, 3);
    // The original empty snapshot still names the exact original source.
    assert!(same_root.matches_prepared(&stale));
}
