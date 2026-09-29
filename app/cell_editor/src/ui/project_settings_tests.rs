use super::super::blueprint_tests::{create_asset, fixture, open, settle};
use super::*;
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
use crate::project_controller::ProjectAssetTemplate;
use eui::TextInput;
const SIZE: Vec2 = Vec2::new(1440., 1000.);
fn pump(app: &mut CellEditor) {
    let frame = app.update(&Default::default(), SIZE);
    app.process_frame(frame, SIZE);
}
fn wait_settings(app: &mut CellEditor) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while app.project_settings.needs_frame() {
        pump(app);
        assert!(
            std::time::Instant::now() < deadline,
            "settings query did not complete"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    settle(app, None);
    pump(app);
    assert!(
        app.project_settings.snapshot.is_some(),
        "settings must load authorized current entrypoint and choices: {}",
        app.project_settings
            .form
            .and_then(|f| app
                .declarative
                .runtime()
                .scene()
                .with_widget(f.status, |w| w
                    .as_any()
                    .downcast_ref::<Label>()
                    .unwrap()
                    .text()
                    .to_owned()))
            .unwrap_or_default()
    );
}
fn current_main(app: &CellEditor) -> ProjectEntrypointView {
    let (session, revision, _) = app.project_controller.application_run_source().unwrap();
    pollster::block_on(session.query_entrypoint(ProjectEntrypointQuery {
        project: session.manifest().project_id,
        expected_revision: revision,
        role: "main".into(),
    }))
    .unwrap()
}
fn select(app: &mut CellEditor, asset: db::AssetId) {
    let id = app.project_settings.form.unwrap().choice;
    let (bounds, index) = app
        .declarative
        .runtime()
        .scene()
        .with_widget(id, |w| {
            let select = w.as_any().downcast_ref::<Select>().unwrap();
            (
                w.bounds(),
                select
                    .options()
                    .iter()
                    .position(|option| option.value() == asset.to_string())
                    .unwrap(),
            )
        })
        .unwrap();
    let mut input = input::UiInputCollector::default();
    input.pointer_moved((bounds.min + bounds.max) * 0.5);
    input.primary_pressed();
    let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
    app.process_frame(frame, SIZE);
    input.primary_released();
    let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
    app.process_frame(frame, SIZE);
    assert!(
        app.declarative
            .runtime()
            .scene()
            .with_widget(id, |w| w
                .as_any()
                .downcast_ref::<Select>()
                .unwrap()
                .is_open())
            .unwrap()
    );
    for key in std::iter::once(input::UiInputKey::Home)
        .chain(std::iter::repeat_n(input::UiInputKey::ArrowDown, index))
        .chain(std::iter::once(input::UiInputKey::Enter))
    {
        input.key_input(key.clone(), true, false);
        let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
        app.process_frame(frame, SIZE);
        input.key_input(key, false, false);
        let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
        app.process_frame(frame, SIZE);
    }
    assert_eq!(
        app.declarative.runtime().scene().with_widget(id, |w| w
            .as_any()
            .downcast_ref::<Select>()
            .unwrap()
            .selected()),
        Some(Some(index))
    );
}

fn activate(app: &mut CellEditor, id: WidgetId) {
    app.declarative
        .runtime_mut()
        .perform_semantics_action(eui::SemanticsActionRequest {
            target: id,
            action: eui::SemanticsAction::Activate,
        });
    pump(app);
}
#[test]
fn settings_picker_confirms_three_main_types_once_without_saving_dirty_author() {
    let (_temp, mut app, bp) = fixture();
    let ui = create_asset(&mut app, ProjectAssetTemplate::Ui);
    let scene = create_asset(&mut app, ProjectAssetTemplate::Scene);
    open(&mut app, bp);
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(BlueprintEditAction {
        context,
        kind: BlueprintEditKind::Create {
            template: blueprint_editor::NodeTemplate::Float,
            position: Vec2::new(20., 20.),
        },
    });
    settle(&mut app, None);
    let before = app.project_controller.blueprint_snapshot().unwrap().clone();
    assert!(before.dirty);
    let session = app.project_controller.automation_session().unwrap();
    for (asset, kind) in [(bp, "蓝图"), (ui, "界面"), (scene, "场景")] {
        app.open_project_settings().unwrap();
        wait_settings(&mut app);
        let rev = current_main(&app).project_revision;
        let history = session.history_state().unwrap();
        select(&mut app, asset);
        assert_eq!(
            current_main(&app).project_revision,
            rev,
            "selection is only a Draft"
        );
        let ids = app.project_settings.form.unwrap();
        let description = app
            .declarative
            .runtime()
            .scene()
            .with_widget(ids.kind, |w| {
                w.as_any()
                    .downcast_ref::<Label>()
                    .unwrap()
                    .text()
                    .to_owned()
            })
            .unwrap();
        assert!(description.contains(kind), "{kind}: {description}");
        activate(&mut app, ids.apply);
        settle(&mut app, None);
        assert!(!app.project_settings.is_open());
        let main = current_main(&app);
        assert_eq!(main.entry.unwrap().asset, asset);
        assert_eq!(main.project_revision.value(), rev.value() + 1);
        assert_eq!(
            session.history_state().unwrap().undo_len,
            history.undo_len + 1
        );
    }
    open(&mut app, bp);
    let after = app.project_controller.blueprint_snapshot().unwrap();
    assert!(after.dirty);
    assert_eq!(after.document_revision, before.document_revision);
    assert_eq!(
        after.document.to_graph_data().unwrap(),
        before.document.to_graph_data().unwrap()
    );
    let undo = app
        .project_controller
        .handle("project", ProjectExplorerAction::Undo);
    settle(&mut app, Some(undo));
    assert_eq!(current_main(&app).entry.unwrap().asset, ui);
}
#[test]
fn settings_cancel_old_source_and_stale_revision_cannot_change_main() {
    let (_temp, mut app, bp) = fixture();
    app.open_project_settings().unwrap();
    wait_settings(&mut app);
    select(&mut app, bp);
    let old = app.project_settings.form.unwrap();
    let before = current_main(&app);
    activate(&mut app, old.cancel);
    assert_eq!(current_main(&app), before);
    app.open_project_settings().unwrap();
    wait_settings(&mut app);
    assert!(
        !app.handle_project_settings_action(&UiAction::new(old.apply, UiActionKind::Activated))
    );
    assert_eq!(current_main(&app), before);
    select(&mut app, bp);
    let stale = app.project_settings.form.unwrap();
    // A confirmed independent Command advances authority while the settings choice stays open.
    let out = app
        .project_controller
        .create_asset(None, ProjectAssetTemplate::Scene);
    settle(&mut app, Some(out));
    let after_create = current_main(&app);
    assert!(
        app.handle_project_settings_action(&UiAction::new(stale.apply, UiActionKind::Activated))
    );
    assert_eq!(current_main(&app), after_create);
    assert!(after_create.entry.is_none());
    assert!(app.project_settings.is_open());
}
#[test]
fn settings_and_explicit_run_targets_reject_real_unconfirmed_text_draft() {
    let (_temp, mut app, _) = fixture();
    let ui = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, ui);
    let root = app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .root;
    let out = app.project_controller.ui_select_node(root);
    settle(&mut app, Some(out));
    app.inspector_owner = InspectorOwner::Editor;
    app.refresh_inspector_binding();
    pump(&mut app);
    let row = app
        .ui_inspector_rows
        .outputs_mut()
        .into_iter()
        .filter_map(|row| Some((row.id("ui-row-label")?, row.id("ui-row-text")?)))
        .collect::<Vec<_>>();
    let field = row
        .into_iter()
        .find_map(|(label, field)| {
            app.declarative
                .runtime()
                .scene()
                .with_widget(label, |w| {
                    (w.as_any().downcast_ref::<Label>().unwrap().text() == "名称").then_some(field)
                })
                .flatten()
        })
        .unwrap();
    let before = app.project_controller.ui_snapshot().unwrap().clone();
    let main = current_main(&app);
    app.declarative
        .runtime_mut()
        .perform_semantics_action(eui::SemanticsActionRequest {
            target: field,
            action: eui::SemanticsAction::SetValue("未确认主入口编辑".into()),
        });
    pump(&mut app);
    assert!(app.open_project_settings().is_err());
    assert!(!app.project_settings.is_open());
    assert!(app.preview_current_resource().is_err());
    assert!(app.try_current_graph().is_err());
    assert_eq!(current_main(&app), main);
    let after = app.project_controller.ui_snapshot().unwrap();
    assert_eq!(before.document_revision, after.document_revision);
    assert_eq!(before.document, after.document);
    let candidate = app
        .declarative
        .runtime()
        .scene()
        .with_widget(field, |w| {
            w.as_any()
                .downcast_ref::<TextInput>()
                .unwrap()
                .text()
                .to_owned()
        })
        .unwrap();
    assert_eq!(candidate, "未确认主入口编辑");
}

#[test]
fn settings_reject_pending_author_and_discard_a_cancelled_late_query() {
    let (_temp, mut app, _) = fixture();
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(BlueprintEditAction {
        context,
        kind: BlueprintEditKind::Create {
            template: blueprint_editor::NodeTemplate::Boolean,
            position: Vec2::ZERO,
        },
    });
    assert!(app.project_controller.has_pending_author_operation());
    assert!(app.open_project_settings().is_err());
    assert!(!app.project_settings.is_open());
    settle(&mut app, None);
    let before = current_main(&app);
    app.open_project_settings().unwrap();
    assert!(app.project_settings.pending.is_some());
    let old_apply = app.project_settings.form.unwrap().apply;
    app.close_project_settings();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while app.project_settings.needs_frame() {
        pump(&mut app);
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(!app.project_settings.is_open());
    assert!(app.project_settings.snapshot.is_none());
    app.open_project_settings().unwrap();
    wait_settings(&mut app);
    assert!(
        !app.handle_project_settings_action(&UiAction::new(old_apply, UiActionKind::Activated))
    );
    assert_eq!(current_main(&app), before);
}

#[test]
fn readonly_project_settings_are_queryable_but_cannot_apply_main() {
    let (temp, mut app, bp) = fixture();
    let closed = app.project_controller.close_project();
    settle(&mut app, Some(closed));
    let opened = app.project_controller.open_project_path_with_access(
        &temp.path().join("blueprint.cell"),
        "只读入口设置",
        cell_project::ProjectAccessMode::ReadOnly,
    );
    settle(&mut app, Some(opened));
    app.open_project_settings().unwrap();
    wait_settings(&mut app);
    select(&mut app, bp);
    let form = app.project_settings.form.unwrap();
    assert_eq!(
        app.declarative
            .runtime()
            .scene()
            .with_widget(form.apply, |w| w.is_enabled()),
        Some(false)
    );
    let before = current_main(&app);
    assert!(
        app.handle_project_settings_action(&UiAction::new(form.apply, UiActionKind::Activated))
    );
    assert_eq!(current_main(&app), before);
    assert!(app.project_settings.is_open());
}

#[test]
fn metadata_busy_retry_preserves_successful_phase_and_original_revision() {
    let (_temp, mut app, _) = fixture();
    app.open_project_settings().unwrap();
    wait_settings(&mut app);
    let snapshot = app.project_settings.snapshot.take().unwrap();
    let lease = snapshot.lease;
    let entry = snapshot.entry;
    app.project_settings.read_progress = Some(ReadProgress::default());
    assert!(
        app.accept_project_settings_read(lease, ReadReply::Entry(entry.clone()))
            .unwrap_or_else(|e| panic!("{}", e.message))
            .is_none()
    );
    app.project_settings.read_session =
        Some(app.project_controller.application_run_source().unwrap().0);
    app.project_settings.pending = Some(lease);
    app.project_settings
        .tasks
        .dispatch(move || async move {
            (
                lease,
                Err(ReadError {
                    message: "injected busy after successful entrypoint".into(),
                    retryable: true,
                }),
            )
        })
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        app.poll_project_settings();
        if app.project_settings.retry_at.is_some() {
            break;
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(app.project_settings.pending, Some(lease));
    let progress = app.project_settings.read_progress.as_ref().unwrap();
    assert_eq!(progress.entry.as_ref(), Some(&entry));
    let ReadPhase::Assets(query) = &progress.phase else {
        panic!("a Busy asset page must not restart entrypoint IO")
    };
    assert_eq!(query.expected_revision, Some(lease.revision));
    assert_eq!(query.project, lease.project);
    assert!(progress.assets.is_empty());
    assert_eq!(progress.pages, 0);
    assert!(
        app.project_settings.snapshot.is_none(),
        "partial data is never presented as a ready picker"
    );
    app.close_project_settings();
    assert!(!app.project_settings.needs_frame());
    assert_eq!(current_main(&app), entry);
}
