use super::*;
use crate::authoring_diagnostics::{Domain, Trace};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};

#[test]
fn ui_observation_rejects_late_revision_session_cursor_and_identity() {
    let _guard = crate::authoring_diagnostics::test_capture_lock();
    let capture = crate::authoring_diagnostics::start_capture(32);
    let mut ids = SequenceIdGenerator::new(85_000_000);
    let mut controller = ProjectController::new();
    let snapshot = UiAuthorSnapshot {
        project: ids.generate(),
        asset: ids.generate(),
        project_revision: cell_project::ProjectRevision::new(7),
        document_revision: 11,
        document: Some(ui_editor::layout_document::LayoutDocument::new(
            "Observation metadata",
            ui_editor::layout_document::UiLayoutNode::new("Label"),
        )),
        dirty: false,
        #[cfg(feature = "memory-authoring-test")]
        edit_cursor: Some(cell_project::ProjectEditCursor {
            session: ids.generate(),
            seq: 3,
        }),
    };
    controller.active_editor = EditorKind::Ui;
    controller.ui_author.asset = Some(snapshot.asset);
    controller.ui_author.set_test_snapshot(snapshot.clone());
    let mut trace = Trace::new(
        Domain::Ui,
        snapshot.project,
        snapshot.asset,
        controller.application_session_generation(),
        None,
    )
    .unwrap();
    trace.revision = Some(snapshot.project_revision);
    #[cfg(feature = "memory-authoring-test")]
    {
        trace.cursor = snapshot.edit_cursor;
    }
    assert!(trace.ready(&controller));
    let mut late = snapshot.clone();
    late.project_revision = cell_project::ProjectRevision::new(8);
    controller.ui_author.set_test_snapshot(late);
    assert!(!trace.ready(&controller));
    controller.ui_author.set_test_snapshot(snapshot.clone());
    let mut wrong = trace;
    wrong.project = ids.generate();
    assert!(!wrong.ready(&controller));
    let mut wrong = trace;
    wrong.asset = ids.generate();
    assert!(!wrong.ready(&controller));
    let mut wrong = trace;
    wrong.session_generation += 1;
    assert!(!wrong.ready(&controller));
    let mut empty = snapshot.clone();
    empty.document = None;
    controller.ui_author.set_test_snapshot(empty);
    assert!(!trace.ready(&controller));
    #[cfg(feature = "memory-authoring-test")]
    {
        let mut newer = snapshot.clone();
        newer.edit_cursor.as_mut().unwrap().seq += 1;
        controller.ui_author.set_test_snapshot(newer);
        assert!(!trace.ready(&controller));
        let mut foreign = snapshot.clone();
        foreign.edit_cursor.as_mut().unwrap().session = ids.generate();
        controller.ui_author.set_test_snapshot(foreign);
        assert!(!trace.ready(&controller));
    }
    crate::authoring_diagnostics::stop_capture(&capture);
}
