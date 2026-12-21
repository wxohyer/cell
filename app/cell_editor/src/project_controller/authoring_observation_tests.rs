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
    };
    controller.workbench.active_editor = EditorKind::Ui;
    controller.authoring.ui_author.asset = Some(snapshot.asset);
    controller.authoring.ui_author.set_test_snapshot(snapshot.clone());
    let mut trace = Trace::new(
        Domain::Ui,
        snapshot.project,
        snapshot.asset,
        controller.application_session_generation(),
        None,
    )
    .unwrap();
    trace.revision = Some(snapshot.project_revision);
    assert!(trace.ready(&controller));
    let mut late = snapshot.clone();
    late.project_revision = cell_project::ProjectRevision::new(8);
    controller.authoring.ui_author.set_test_snapshot(late);
    assert!(!trace.ready(&controller));
    controller.authoring.ui_author.set_test_snapshot(snapshot.clone());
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
    controller.authoring.ui_author.set_test_snapshot(empty);
    assert!(!trace.ready(&controller));
    crate::authoring_diagnostics::stop_capture(&capture);
}
