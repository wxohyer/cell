//! Pure Core regressions for source-bound history plans and legacy seed capture.
use super::*;
use crate::session_recovery::{PendingRecoveryFrame, RecoveryHeader, RecoveryLog};
use cell_id::SequenceIdGenerator;

fn state(ids: &mut SequenceIdGenerator) -> ProjectResourceState {
    ProjectResourceState::new(
        db::ResourceCatalog::new(ids.generate(), "Initial"),
        Default::default(),
    )
    .unwrap()
}
fn rename(
    ids: &mut SequenceIdGenerator,
    before: &ProjectResourceState,
    name: &str,
) -> ProjectChangeSet {
    let mut after = before.clone();
    after.catalog.project_name = name.into();
    ProjectChangeSet::from_states(
        ids.generate(),
        name,
        None,
        before,
        &after,
        vec![],
        vec![],
        "project.resource.rename",
        Default::default(),
    )
}
#[test]
fn captured_history_seed_keeps_original_order_across_branch_clear_trim_and_legacy_codec() {
    let mut ids = SequenceIdGenerator::new(4_800_000);
    let mut author = state(&mut ids);
    let mut history = OperationHistory::new(HistoryLimits::new(2, usize::MAX).unwrap());
    for name in ["First", "Second"] {
        let change = rename(&mut ids, &author, name);
        history.execute(&mut author, change).unwrap();
    }
    assert!(history.prepare_undo(&mut author).unwrap());
    assert!(history.commit_undo::<ProjectResourceState>());
    let expected_undo = history
        .iter_undo()
        .map(ProjectChangeSet::recovery_record)
        .collect::<Vec<_>>();
    let expected_redo = history
        .iter_redo()
        .map(ProjectChangeSet::recovery_record)
        .collect::<Vec<_>>();
    let command_id = ids.generate();
    // This is the same owning-root boundary used by first epoch, reviewed edit
    // and save-tail capture. Encoding remains explicit and legacy below.
    let pending =
        PendingRecoveryFrame::from_author_transition(1, command_id, &author, &author, &[])
            .unwrap()
            .with_history_seed(Some(history.clone()));
    for name in ["New branch", "Trim one", "Trim two"] {
        let change = rename(&mut ids, &author, name);
        history.execute(&mut author, change).unwrap();
    }
    assert_eq!(history.undo_len(), 2);
    assert_eq!(history.redo_len(), 0);
    let frame = pending.to_frame().unwrap();
    let seed = frame.history_seed.as_ref().unwrap();
    assert_eq!(seed.undo, expected_undo);
    assert_eq!(seed.redo, expected_redo);
    let mut log = RecoveryLog::new(RecoveryHeader {
        schema_version: 1,
        project: author.catalog.project_id,
        base_head: db::BlobId::for_bytes(b"published"),
        session: ids.generate(),
        first_seq: 1,
    });
    log.push(frame).unwrap();
    let bytes = log.encode().unwrap();
    assert_eq!(&bytes[..8], b"CELLRCB1");
    let decoded = RecoveryLog::decode(&bytes).unwrap().log;
    let seed = decoded.frames[0].history_seed.as_ref().unwrap();
    assert_eq!(seed.undo, expected_undo);
    assert_eq!(seed.redo, expected_redo);
}
#[test]
fn project_rejects_old_prepared_root_before_installing_candidate_or_losing_late_tail() {
    let mut ids = SequenceIdGenerator::new(4_900_000);
    let mut author = state(&mut ids);
    let mut history = OperationHistory::default();
    let mut isolated = author.clone();
    let stale_change = rename(&mut ids, &isolated, "Stale candidate");
    let stale = history
        .prepare_execute(&mut isolated, stale_change)
        .unwrap();
    let late = rename(&mut ids, &author, "Accepted late tail");
    let late_id = late.id;
    history.execute(&mut author, late).unwrap();
    let error = require_history_source(&history, &stale).unwrap_err();
    assert_eq!(error.code, ProjectErrorCode::RevisionConflict);
    assert_eq!(author.catalog.project_name, "Accepted late tail");
    assert_eq!(history.next_undo().unwrap().id, late_id);
    assert_eq!(history.undo_len(), 1);
    // Even when both visible stacks become empty, the old source identity does
    // not revive; Project's existing state epoch/cursor CAS remains separate.
    history.clear();
    assert_eq!(
        require_history_source(&history, &stale).unwrap_err().code,
        ProjectErrorCode::RevisionConflict
    );
    assert_eq!(author.catalog.project_name, "Accepted late tail");
}
