//! Display failure cancels only disposable previews, never Project author facts.
use super::*;
use cell_project::{
    ProjectAuthorDocument, ProjectAuthorDocumentRequest, ProjectRevision, ProjectSessionErrorCode,
    ProjectSessionHandle, ProjectSessionPortError,
};
use cell_storage::OperationContext;
use eui::{UiAction, UiActionKind, UiActionValue};
use eui_winit::EuiApplication;
use std::time::{Duration, Instant};

fn prepare(app: &mut CellEditor, ready: impl Fn(&CellEditor) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let frame = app.update(&Default::default(), Vec2::new(1440., 900.));
        app.process_frame(frame, Vec2::new(1440., 900.));
        if ready(app) && !app.project_controller.has_pending_author_operation() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "author preview fixture was not ready"
        );
        std::thread::yield_now();
    }
    app.project_controller
        .hold_background_publication_for_test(true);
}
/// A concurrent authorized source read may hold the real Core briefly. Retry
/// only Busy observations while servicing original receipts, never a write.
pub(super) fn session_read<T>(
    app: &mut CellEditor,
    operation: &str,
    mut read: impl FnMut() -> Result<T, ProjectSessionPortError>,
) -> T {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match read() {
            Ok(value) => return value,
            Err(error) if error.code() == ProjectSessionErrorCode::Busy => {
                assert!(
                    Instant::now() < deadline,
                    "{operation} remained Busy: {error:?}"
                );
                EuiApplication::service_host_work(app);
                std::thread::yield_now();
            }
            Err(error) => panic!("{operation} failed: {error:?}"),
        }
    }
}
fn author(
    app: &mut CellEditor,
    session: &ProjectSessionHandle,
    asset: db::AssetId,
) -> ProjectAuthorDocument {
    let expected = session_read(app, "author baseline", || {
        session.current_explorer_snapshot()
    })
    .generation;
    session_read(app, "complete author document", || {
        pollster::block_on(session.read_author_document(
            ProjectAuthorDocumentRequest {
                project: session.manifest().project_id,
                asset,
                expected_project_revision: ProjectRevision::new(expected),
                max_bytes: 1024 * 1024,
            },
            OperationContext::default(),
        ))
    })
}
fn font_fault(app: &mut CellEditor) {
    let focused = app.declarative.runtime().scene().is_window_focused();
    let atlas = app.declarative.runtime().font_atlas();
    let error = {
        let mut atlas = atlas.borrow_mut();
        atlas.set_scale_factor(1.);
        let size = atlas.limits().max_dimension as f32 + 1.;
        assert_eq!(
            atlas.layout_text("A", size, Vec2::ZERO, None).error(),
            Some(eui::FontLoadError::AtlasCapacity)
        );
        atlas.take_error().unwrap()
    };
    app.declarative.runtime_mut().retire_display_input();
    EuiApplication::ui_preparation_failed(app, error);
    assert_eq!(
        app.declarative.runtime().scene().is_window_focused(),
        focused
    );
    for _ in 0..8 {
        EuiApplication::service_host_work(app);
    }
}

#[test]
fn material_font_failure_retires_only_preview_draft_without_author_write() {
    use asset_preview::material_overlay::MaterialPreviewSourceKind;
    let (_dir, controller, asset) =
        crate::project_controller::tests::material_author_tests::fixture("FontFailureMaterial");
    let session = controller.automation_session().unwrap();
    let mut app = CellEditor::new();
    app.project_controller = controller;
    app.inspector_owner = InspectorOwner::Editor;
    app.apply_project_outcome(crate::scene_ui::status("字体故障材质夹具"));
    prepare(&mut app, |app| {
        app.inspector_host
            .material
            .control_id("ma-author-roughness")
            .is_some()
    });
    let before = author(&mut app, &session, asset);
    let cursor = session_read(&mut app, "edit cursor", || session.edit_cursor());
    let history = session_read(&mut app, "history", || session.history_state());
    let head = session_read(&mut app, "published Head", || {
        session.current_explorer_snapshot()
    })
    .generation;
    let id = app
        .inspector_host
        .material
        .control_id("ma-author-roughness")
        .unwrap();
    assert!(app.handle_material_author_action(&UiAction::new(id, UiActionKind::EditStarted)));
    assert!(app.handle_material_author_action(
        &UiAction::new(id, UiActionKind::ValueChanged).with_value(UiActionValue::Number(0.31))
    ));
    assert_eq!(
        app.inspector_host
            .material
            .definition_preview_candidate()
            .unwrap()
            .kind,
        MaterialPreviewSourceKind::Draft
    );
    font_fault(&mut app);
    assert_eq!(
        app.inspector_host
            .material
            .definition_preview_candidate()
            .unwrap()
            .kind,
        MaterialPreviewSourceKind::Author
    );
    assert_eq!(
        session_read(&mut app, "edit cursor", || session.edit_cursor()),
        cursor
    );
    assert_eq!(
        session_read(&mut app, "history", || session.history_state()),
        history
    );
    assert_eq!(
        session_read(&mut app, "published Head", || session
            .current_explorer_snapshot())
        .generation,
        head
    );
    assert_eq!(
        author(&mut app, &session, asset).document.bytes,
        before.document.bytes
    );
    assert!(!app.project_controller.has_pending_author_operation());
}

#[test]
fn recipe_font_failure_retires_only_preview_draft_without_author_write() {
    use asset_preview::render_recipe_inspector::RecipeCandidateKind;
    let (_dir, controller, asset) =
        crate::project_controller::tests::render_recipe_author_tests::fixture("FontFailureRecipe");
    let session = controller.automation_session().unwrap();
    let mut app = CellEditor::new();
    app.project_controller = controller;
    app.inspector_owner = InspectorOwner::Editor;
    app.apply_project_outcome(crate::scene_ui::status("字体故障配方夹具"));
    prepare(&mut app, |app| {
        app.recipe_inspector.control_id("rr-exposure").is_some()
    });
    let before = author(&mut app, &session, asset);
    let cursor = session_read(&mut app, "edit cursor", || session.edit_cursor());
    let history = session_read(&mut app, "history", || session.history_state());
    let head = session_read(&mut app, "published Head", || {
        session.current_explorer_snapshot()
    })
    .generation;
    let id = app.recipe_inspector.control_id("rr-exposure").unwrap();
    assert!(app.handle_recipe_author_action(&UiAction::new(id, UiActionKind::EditStarted)));
    assert!(app.handle_recipe_author_action(
        &UiAction::new(id, UiActionKind::ValueChanged).with_value(UiActionValue::Number(1.25))
    ));
    assert_eq!(
        app.recipe_inspector.preview_candidate().unwrap().kind,
        RecipeCandidateKind::Draft
    );
    font_fault(&mut app);
    assert_eq!(
        app.recipe_inspector.preview_candidate().unwrap().kind,
        RecipeCandidateKind::Author
    );
    assert_eq!(
        session_read(&mut app, "edit cursor", || session.edit_cursor()),
        cursor
    );
    assert_eq!(
        session_read(&mut app, "history", || session.history_state()),
        history
    );
    assert_eq!(
        session_read(&mut app, "published Head", || session
            .current_explorer_snapshot())
        .generation,
        head
    );
    assert_eq!(
        author(&mut app, &session, asset).document.bytes,
        before.document.bytes
    );
    assert!(!app.project_controller.has_pending_author_operation());
}
