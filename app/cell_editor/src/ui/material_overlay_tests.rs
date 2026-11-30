use super::material_overlay::MaterialOverlayUi;
use super::*;
use asset_preview::material_overlay::MaterialPreviewLease;
use asset_preview::material_overlay::MaterialPreviewSourceKind as Kind;
use eui::UiAction;
use std::sync::Arc;

fn frames(app: &mut CellEditor, asset: db::AssetId, expected: Kind) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let _ = app.update(&eui::UiInputFrame::default(), Vec2::new(1440., 900.));
        let status = app.editor_documents.material_preview_source_status(asset);
        if !app.project_controller.has_pending_operation()
            && !app.project_controller.has_pending_publication()
            && status
                .as_ref()
                .is_some_and(|status| status.eligible && status.kind == expected)
            && app.editor_documents.material_preview_ready(asset)
            && !app.material_overlay.inspector_pending
        {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "overlay did not settle: {status:?}; full_baseline={:?}; author_meta={:?}; form={}; preview_state={}; draft_state={}; form_candidate={:?}",
            app.project_controller.material_definition_baseline(asset),
            app.project_controller
                .material_author_frame(asset)
                .map(|f| (
                    f.project_revision,
                    f.author
                        .map(|a| (a.document.revision, a.saved_revision, a.document.dirty)),
                    f.pending,
                    f.error.map(str::to_owned)
                )),
            app.inspector_host.material.status_text(),
            app.project_controller
                .material_author_preview_state_for_test(asset),
            app.project_controller
                .material_draft_preview_state_for_test(),
            app.inspector_host
                .material
                .definition_preview_candidate()
                .map(|v| (
                    v.kind,
                    v.generation,
                    v.definition.double_sided,
                    v.options_generation
                )),
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}
fn edit(app: &mut CellEditor, value: f64) {
    let id = app
        .inspector_host
        .material
        .control_id("ma-author-roughness")
        .unwrap();
    for (kind, value) in [
        (UiActionKind::EditStarted, UiActionValue::None),
        (UiActionKind::ValueChanged, UiActionValue::Number(value)),
        (UiActionKind::EditConfirmed, UiActionValue::Number(value)),
    ] {
        assert!(app.handle_material_author_action(&UiAction::new(id, kind).with_value(value)));
    }
}
fn candidate_roughness(app: &CellEditor) -> f64 {
    let candidate = app.inspector_host.material.preview_candidate().unwrap();
    candidate.parameters.roughness
}

#[test]
fn complete_draft_begin_retains_only_original_source_and_none_stays_none() {
    use super::material_full_overlay::FullDraftBasis;
    let (_dir, controller, asset) =
        crate::project_controller::tests::material_author_tests::fixture("CompleteDraftBegin");
    let mut app = CellEditor::new();
    app.project_controller = controller;
    app.inspector_owner = InspectorOwner::Editor;
    app.apply_project_outcome(crate::scene_ui::status("打开材质"));
    frames(&mut app, asset, Kind::Author);
    let input = app
        .project_controller
        .author_material_preview_input(asset)
        .unwrap();
    let mut candidate = app
        .inspector_host
        .material
        .definition_preview_candidate()
        .unwrap();
    candidate.kind = Kind::Draft;
    assert!(candidate.source_key.is_some());
    let failed = FullDraftBasis::capture(&candidate, None);
    assert!(failed.is_err());
    app.material_overlay.full_basis = Some(failed);
    assert!(
        app.full_material_form_source(&candidate.baseline, candidate.options_generation)
            .is_none()
    );
    // Equal metadata in a newly available input cannot replace the failed Begin latch.
    assert!(app.material_overlay.full_basis.as_ref().unwrap().is_err());
    app.material_overlay.full_basis =
        Some(FullDraftBasis::capture(&candidate, Some(input.clone())));
    let kept = app
        .full_material_form_source(&candidate.baseline, candidate.options_generation)
        .unwrap()
        .unwrap();
    assert!(Arc::ptr_eq(&kept, &input));
    let mut changed = candidate.baseline.clone();
    changed.lease.view_generation += 1;
    assert!(
        app.full_material_form_source(&changed, candidate.options_generation)
            .is_none()
    );
    assert!(
        app.full_material_form_source(&candidate.baseline, candidate.options_generation + 1)
            .is_none()
    );
    candidate.source_key = None;
    app.material_overlay.full_basis = Some(FullDraftBasis::capture(&candidate, Some(input)));
    assert!(
        app.full_material_form_source(&candidate.baseline, candidate.options_generation)
            .unwrap()
            .is_none()
    );
}
#[test]
fn material_overlay_workbench_draft_cancel_confirm_save_and_view_retirement() {
    let (dir, controller, asset) = crate::project_controller::tests::material_author_tests::fixture(
        "MaterialOverlayWorkbench",
    );
    let session = controller.application_run_source().unwrap().0;
    let before = session.history_state().unwrap();
    let mut app = CellEditor::new();
    app.project_controller = controller;
    app.inspector_owner = InspectorOwner::Editor;
    app.apply_project_outcome(crate::scene_ui::status("打开材质"));
    frames(&mut app, asset, Kind::Author);
    let original = candidate_roughness(&app);
    let builds = app.material_overlay.qualification_builds;
    assert!(builds > 0);
    let source = app
        .project_controller
        .author_material_preview_input(asset)
        .unwrap();
    let base = source.source.baseline_metadata().unwrap().clone();
    let id = app
        .inspector_host
        .material
        .control_id("ma-author-roughness")
        .unwrap();
    assert!(app.handle_material_author_action(&UiAction::new(id, UiActionKind::EditStarted)));
    for n in 1..=100 {
        let value = n as f64 / 100.;
        assert!(app.handle_material_author_action(
            &UiAction::new(id, UiActionKind::ValueChanged).with_value(UiActionValue::Number(value))
        ));
        assert_eq!(
            app.editor_documents
                .material_preview_source_status(asset)
                .unwrap()
                .kind,
            Kind::Draft
        );
        assert_eq!(
            app.material_overlay.qualification_builds, builds,
            "scalar updates reuse decoded qualification"
        );
        assert_eq!(session.history_state().unwrap(), before);
        assert_eq!(
            *source.source.baseline_metadata().unwrap(),
            base,
            "accepted source is immutable"
        );
    }
    let cancel = app
        .inspector_host
        .material
        .control_id("ma-author-cancel")
        .unwrap();
    assert!(app.handle_material_author_action(&UiAction::new(cancel, UiActionKind::Activated)));
    assert_eq!(
        app.editor_documents
            .material_preview_source_status(asset)
            .unwrap()
            .kind,
        Kind::Author
    );
    assert_eq!(candidate_roughness(&app), original);
    edit(&mut app, 0.43);
    let apply = app
        .inspector_host
        .material
        .control_id("ma-author-apply")
        .unwrap();
    assert!(app.handle_material_author_action(&UiAction::new(apply, UiActionKind::Activated)));
    frames(&mut app, asset, Kind::Author);
    assert_eq!(candidate_roughness(&app), 0.43);
    assert!(
        app.project_controller
            .cached_material_author(asset)
            .unwrap()
            .document
            .dirty
    );
    assert_eq!(
        session.history_state().unwrap().undo_len,
        before.undo_len + 1
    );
    let result = app.project_controller.save_project();
    app.apply_project_outcome(result);
    frames(&mut app, asset, Kind::Author);
    assert_eq!(candidate_roughness(&app), 0.43);
    assert!(
        !app.project_controller
            .cached_material_author(asset)
            .unwrap()
            .document
            .dirty
    );
    edit(&mut app, 0.7);
    app.inspector_owner = InspectorOwner::ProjectBrowser;
    app.sync_material_author();
    assert_eq!(candidate_roughness(&app), 0.43);
    assert_eq!(
        app.editor_documents
            .material_preview_source_status(asset)
            .unwrap()
            .kind,
        Kind::Author
    );
    app.project_controller.close_document(asset);
    app.apply_project_outcome(crate::scene_ui::status("关闭材质"));
    assert!(
        app.editor_documents
            .material_preview_source_status(asset)
            .is_none_or(|status| status.kind == Kind::Unavailable)
    );
    drop(session);
    let outcome = app.project_controller.close_project();
    assert!(outcome.error_code.is_none());
    app.apply_project_outcome(outcome);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while app.project_controller.needs_background_poll() {
        let _ = app.update(&eui::UiInputFrame::default(), Vec2::new(1440., 900.));
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let outcome = app.project_controller.open_project_path_with_access(
        &dir.path().join("MaterialOverlayWorkbench.cell"),
        "重开材质",
        cell_project::ProjectAccessMode::Writable,
    );
    assert!(outcome.error_code.is_none());
    app.apply_project_outcome(outcome);
    app.wait_for_project_task_for_test();
    let project = app.project_controller.current_project_id().unwrap();
    let outcome = app.project_controller.open_document(project, asset);
    app.inspector_owner = InspectorOwner::Editor;
    app.apply_project_outcome(outcome);
    frames(&mut app, asset, Kind::Author);
    assert_eq!(candidate_roughness(&app), 0.43);
    assert!(
        !app.project_controller
            .cached_material_author(asset)
            .unwrap()
            .document
            .dirty
    );
}
#[test]
fn material_overlay_gpu_range_failure_keeps_author_and_cancel_restores_qualified_source() {
    let (_dir, mut controller, asset) =
        crate::project_controller::tests::material_author_tests::fixture("MaterialOverlayRange");
    // This test isolates GPU numeric qualification. Publish the real import
    // setup and drain its recovery/read receipts before freezing the Begin lease.
    let saved = controller.save_project();
    assert!(
        crate::project_controller::tests::drain_scene_tasks(&mut controller, saved)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while controller.needs_background_poll() || controller.has_pending_publication() {
        if let Some(outcome) = controller.poll_async_without_publication() {
            assert!(outcome.error_code.is_none(), "range setup: {outcome:?}");
        }
        assert!(
            std::time::Instant::now() < deadline,
            "range setup must drain: {}",
            controller.source_busy_observation_for_test()
        );
        std::thread::yield_now();
    }
    let session = controller.application_run_source().unwrap().0;
    #[cfg(feature = "memory-authoring-test")]
    assert!(
        session
            .session_is_fully_published(
                session.manifest().project_id,
                session.edit_cursor().unwrap()
            )
            .unwrap()
    );
    let before = session.history_state().unwrap();
    let mut app = CellEditor::new();
    app.project_controller = controller;
    app.inspector_owner = InspectorOwner::Editor;
    app.apply_project_outcome(crate::scene_ui::status("打开材质"));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let frame = app.update(&eui::UiInputFrame::default(), Vec2::new(1440., 900.));
        app.process_frame(frame, Vec2::new(1440., 900.));
        let status = app.editor_documents.material_preview_source_status(asset);
        let original = app.project_controller.author_material_preview_input(asset);
        let candidate = app.inspector_host.material.definition_preview_candidate();
        let begin_ready =
            candidate
                .as_ref()
                .zip(original.as_ref())
                .is_some_and(|(candidate, original)| {
                    super::material_full_overlay::FullDraftBasis::capture(
                        candidate,
                        Some(original.clone()),
                    )
                    .is_ok()
                });
        if !app.project_controller.has_pending_operation()
            && !app.project_controller.has_pending_publication()
            && status
                .as_ref()
                .is_some_and(|status| status.eligible && status.kind == Kind::Author)
            && app.editor_documents.material_preview_ready(asset)
            && begin_ready
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "range Begin not ready: status={status:?}; full_input={}; candidate={}; {}",
            original.is_some(),
            candidate.is_some(),
            app.project_controller.source_busy_observation_for_test()
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let author = app
        .project_controller
        .cached_material_author(asset)
        .unwrap()
        .clone();
    let id = app
        .inspector_host
        .material
        .control_id("ma-author-normal-scale")
        .unwrap();
    assert!(app.handle_material_author_action(&UiAction::new(id, UiActionKind::EditStarted)));
    assert!(app.handle_material_author_action(
        &UiAction::new(id, UiActionKind::ValueChanged).with_value(UiActionValue::Number(1.0e100))
    ));
    let status = app
        .editor_documents
        .material_preview_source_status(asset)
        .unwrap();
    assert_eq!(status.kind, Kind::Unavailable);
    assert!(!status.eligible);
    assert!(
        status
            .reason
            .as_deref()
            .is_some_and(|reason| reason.contains("f32")),
        "status={status:?}; full_basis_error={:?}; full_input={}; baseline={:?}; author_frame={:?}; {}",
        app.material_overlay
            .full_basis
            .as_ref()
            .and_then(|basis| basis.as_ref().err()),
        app.project_controller
            .author_material_preview_input(asset)
            .is_some(),
        app.project_controller.material_definition_baseline(asset),
        app.project_controller
            .material_author_frame(asset)
            .map(|frame| (
                frame.project_revision,
                frame.author.map(|author| (
                    author.document.revision,
                    author.saved_revision,
                    author.document.dirty
                )),
                frame.pending,
                frame.error.map(str::to_owned)
            )),
        app.project_controller.source_busy_observation_for_test()
    );
    assert_eq!(
        app.project_controller.cached_material_author(asset),
        Some(&author)
    );
    assert_eq!(session.history_state().unwrap(), before);
    let cancel = app
        .inspector_host
        .material
        .control_id("ma-author-cancel")
        .unwrap();
    assert!(app.handle_material_author_action(&UiAction::new(cancel, UiActionKind::Activated)));
    assert_eq!(
        app.editor_documents
            .material_preview_source_status(asset)
            .unwrap()
            .kind,
        Kind::Author
    );
}
fn visible_source_text(app: &CellEditor, asset: db::AssetId) -> String {
    fn source_text(widget: &dyn eui::Widget) -> Option<String> {
        if let Some(label) = widget.as_any().downcast_ref::<eui::Label>()
            && label.text().contains("预览：")
        {
            return Some(label.text().to_owned());
        }
        let mut text = None;
        widget.visit_children(&mut |child| {
            if text.is_none() {
                text = source_text(child);
            }
        });
        text
    }
    let root = app.editor_documents.material_view_identity(asset).unwrap();
    app.declarative
        .runtime()
        .scene()
        .with_widget(root, |widget| {
            source_text(widget).expect("Material source label must exist in actual widget tree")
        })
        .unwrap()
}
#[test]
fn material_overlay_draft_source_label_updates_immediately_and_stays_correct_in_idle_frames() {
    let (_dir, controller, asset) =
        crate::project_controller::tests::material_author_tests::fixture(
            "MaterialOverlaySourceLabel",
        );
    let mut app = CellEditor::new();
    app.project_controller = controller;
    // This case holds one author source stable while checking disposable Draft
    // labels. An independent autosave may legitimately replace that source.
    #[cfg(feature = "memory-authoring-test")]
    app.project_controller
        .hold_background_publication_for_test(true);
    app.inspector_owner = InspectorOwner::Editor;
    app.apply_project_outcome(crate::scene_ui::status("打开材质"));
    frames(&mut app, asset, Kind::Author);
    let initial = candidate_roughness(&app);
    let id = app
        .inspector_host
        .material
        .control_id("ma-author-roughness")
        .unwrap();
    assert!(visible_source_text(&app, asset).contains("预览：作者参数"));
    assert!(app.handle_material_author_action(&UiAction::new(id, UiActionKind::EditStarted)));
    assert!(app.handle_material_author_action(
        &UiAction::new(id, UiActionKind::ValueChanged).with_value(UiActionValue::Number(0.12))
    ));
    let text = visible_source_text(&app, asset);
    assert!(text.contains("粗糙度 0.12"), "{text}");
    assert!(text.contains("预览：临时参数草稿"), "{text}");
    for _ in 0..5 {
        let _ = app.update(&eui::UiInputFrame::default(), Vec2::new(1440., 900.));
        let text = visible_source_text(&app, asset);
        assert!(
            text.contains("粗糙度 0.12") && text.contains("预览：临时参数草稿"),
            "{text}"
        );
    }
    let cancel = app
        .inspector_host
        .material
        .control_id("ma-author-cancel")
        .unwrap();
    assert!(app.handle_material_author_action(&UiAction::new(cancel, UiActionKind::Activated)));
    let text = visible_source_text(&app, asset);
    assert!(
        text.contains(&format!("粗糙度 {initial:.2}")) && text.contains("预览：作者参数"),
        "{text}"
    );
}

#[test]
fn material_draft_freezes_full_source_and_input_owner_without_late_recapture() {
    let (_dir, controller, asset) =
        crate::project_controller::tests::material_author_tests::fixture("MaterialDraftFullSource");
    let mut app = CellEditor::new();
    app.project_controller = controller;
    app.inspector_owner = InspectorOwner::Editor;
    app.apply_project_outcome(crate::scene_ui::status("打开材质"));
    frames(&mut app, asset, Kind::Author);
    let input = app
        .project_controller
        .author_material_preview_input(asset)
        .unwrap();
    let asset_preview::material_data::MaterialPreviewSource::Author(proof) = &input.source else {
        panic!("Host must supply the formal Author source");
    };
    let key = proof.key().clone();
    let lease = MaterialPreviewLease {
        session_generation: app.project_controller.application_session_generation(),
        view_generation: 77,
    };
    let mut candidate = app.inspector_host.material.preview_candidate().unwrap();
    let mut state = MaterialOverlayUi::default();
    assert_eq!(
        state
            .candidate_source_key(&candidate, lease, Some(&key), Some(&input))
            .unwrap(),
        key
    );
    candidate.kind = Kind::Draft;
    for generation in 1..=32 {
        candidate.generation = generation;
        assert_eq!(
            state
                .candidate_source_key(&candidate, lease, Some(&key), Some(&input))
                .unwrap(),
            key
        );
    }
    let mut different_closure = key.clone();
    different_closure.dirty = !key.dirty;
    assert!(
        state
            .candidate_source_key(&candidate, lease, Some(&different_closure), Some(&input))
            .is_err()
    );
    let new_owner = Arc::new((*input).clone());
    assert!(
        state
            .candidate_source_key(&candidate, lease, Some(&key), Some(&new_owner))
            .is_err()
    );
    let other_lease = MaterialPreviewLease {
        view_generation: lease.view_generation + 1,
        ..lease
    };
    assert!(
        state
            .candidate_source_key(&candidate, other_lease, Some(&key), Some(&input))
            .is_err()
    );
    candidate.kind = Kind::Author;
    assert!(
        state
            .candidate_source_key(&candidate, lease, Some(&key), Some(&new_owner))
            .is_ok()
    );
    candidate.kind = Kind::Draft;
    assert!(
        state
            .candidate_source_key(&candidate, lease, Some(&key), Some(&new_owner))
            .is_ok()
    );

    let mut pending = MaterialOverlayUi::default();
    assert!(
        pending
            .candidate_source_key(&candidate, lease, None, None)
            .is_err()
    );
    assert!(
        pending
            .candidate_source_key(&candidate, lease, Some(&key), Some(&input))
            .is_err(),
        "an unavailable source at Begin must not acquire a later source"
    );
    candidate.kind = Kind::Author;
    assert!(
        pending
            .candidate_source_key(&candidate, lease, Some(&key), Some(&input))
            .is_ok()
    );
    candidate.kind = Kind::Draft;
    assert!(
        pending
            .candidate_source_key(&candidate, lease, Some(&key), Some(&input))
            .is_ok()
    );
}

#[test]
fn scalar_mixed_and_cancel_keep_the_original_begin_owner_and_unknown_form_stays_submitted() {
    use asset_preview::material_inspector::{
        MaterialDefinitionInspectorDecision, MaterialSubmissionResult,
    };
    let (_dir, controller, asset) =
        crate::project_controller::tests::material_author_tests::fixture("MaterialScalarMixed");
    let session = controller.application_run_source().unwrap().0;
    let mut app = CellEditor::new();
    app.project_controller = controller;
    app.inspector_owner = InspectorOwner::Editor;
    app.apply_project_outcome(crate::scene_ui::status("打开材质"));
    frames(&mut app, asset, Kind::Author);
    #[cfg(feature = "memory-authoring-test")]
    app.project_controller
        .hold_background_publication_for_test(true);
    let original = app
        .project_controller
        .author_material_preview_input(asset)
        .unwrap();
    let history = session.history_state().unwrap();
    edit(&mut app, 0.21);
    assert_eq!(
        app.editor_documents
            .material_preview_source_status(asset)
            .unwrap()
            .kind,
        Kind::Draft
    );
    let candidate = app
        .inspector_host
        .material
        .definition_preview_candidate()
        .unwrap();
    let begin = app
        .full_material_form_source(&candidate.baseline, candidate.options_generation)
        .unwrap()
        .unwrap();
    assert!(Arc::ptr_eq(&begin, &original));
    let double = app
        .inspector_host
        .material
        .control_id("ma-author-double-sided")
        .unwrap();
    assert!(app.handle_material_author_action(
        &UiAction::new(double, UiActionKind::ValueChanged).with_value(UiActionValue::Bool(true))
    ));
    assert_eq!(
        app.inspector_host
            .material
            .preview_candidate()
            .unwrap()
            .kind,
        Kind::Author
    );
    if let Some(ready) = app.project_controller.material_draft_preview_input(asset) {
        // The formal same-reference fast path can already be Ready; timing is
        // not the authority boundary. Prove the exact new candidate and owner.
        let candidate = app
            .inspector_host
            .material
            .definition_preview_candidate()
            .unwrap();
        assert_eq!(ready.candidate(), &candidate);
        assert!(candidate.definition.double_sided);
        assert!(Arc::ptr_eq(ready.begin_input().unwrap(), &original));
        let asset_preview::material_data::MaterialPreviewSource::Author(author) = &original.source
        else {
            panic!("Begin requires its actual Author proof");
        };
        let overlay = asset_preview::material_overlay::QualifiedMaterialDraft::new(
            ready.frozen().anchor(),
            ready.frozen().dependencies(),
            &candidate,
            Some(author),
        )
        .unwrap()
        .overlay();
        assert_eq!(overlay.kind(), Kind::Draft);
        assert_eq!(overlay.generation(), candidate.generation);
        assert_eq!(overlay.lease(), candidate.baseline.lease);
        assert_eq!(overlay.parameters(), &candidate.definition.base);
    } else {
        assert_ne!(
            app.editor_documents
                .material_preview_source_status(asset)
                .unwrap()
                .kind,
            Kind::Draft,
            "mixed metadata must not borrow the scalar image while full qualification is pending"
        );
    }
    frames(&mut app, asset, Kind::Draft);
    let ready = app
        .project_controller
        .material_draft_preview_input(asset)
        .unwrap();
    assert!(ready.candidate().definition.double_sided);
    assert!(Arc::ptr_eq(ready.begin_input().unwrap(), &original));
    assert!(app.handle_material_author_action(
        &UiAction::new(double, UiActionKind::ValueChanged).with_value(UiActionValue::Bool(false))
    ));
    assert_eq!(
        app.editor_documents
            .material_preview_source_status(asset)
            .unwrap()
            .kind,
        Kind::Draft
    );
    assert!(
        app.project_controller
            .material_draft_preview_input(asset)
            .is_none()
    );
    let candidate = app
        .inspector_host
        .material
        .definition_preview_candidate()
        .unwrap();
    assert!(Arc::ptr_eq(
        &app.full_material_form_source(&candidate.baseline, candidate.options_generation)
            .unwrap()
            .unwrap(),
        &original
    ));
    let cancel = app
        .inspector_host
        .material
        .control_id("ma-author-cancel")
        .unwrap();
    assert!(app.handle_material_author_action(&UiAction::new(cancel, UiActionKind::Activated)));
    assert_eq!(
        app.editor_documents
            .material_preview_source_status(asset)
            .unwrap()
            .kind,
        Kind::Author
    );
    assert_eq!(session.history_state().unwrap(), history);
    // UI-level Unknown projection only: the real Core unknown-ticket tests cover
    // writes. View routing must neither unlock nor change this frozen request.
    edit(&mut app, 0.37);
    let apply = app
        .inspector_host
        .material
        .control_id("ma-author-apply")
        .unwrap();
    let Some(MaterialDefinitionInspectorDecision::Apply(request)) =
        app.inspector_host.material.action(
            &mut app.declarative,
            &UiAction::new(apply, UiActionKind::Activated),
        )
    else {
        panic!("complete form must produce its exact request");
    };
    assert!(app.inspector_host.material.complete(
        &request.baseline,
        MaterialSubmissionResult::Unknown("outcome notification unavailable".into())
    ));
    app.sync_material_overlay();
    let submitted = app
        .inspector_host
        .material
        .definition_preview_candidate()
        .unwrap();
    assert_eq!(submitted.kind, Kind::Submitted);
    app.handle_material_author_action(&UiAction::new(cancel, UiActionKind::Activated));
    assert_eq!(
        app.inspector_host
            .material
            .definition_preview_candidate()
            .unwrap(),
        submitted
    );
    assert_eq!(session.history_state().unwrap(), history);
}
