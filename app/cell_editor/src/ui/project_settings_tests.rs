use super::super::blueprint_tests::{create_asset, fixture as blueprint_fixture, open, settle};
use super::*;
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
use crate::project_controller::ProjectAssetTemplate;
#[cfg(feature = "memory-authoring-test")]
use cell_project::ProjectSessionQueryPort;
use eui::TextInput;
const SIZE: Vec2 = Vec2::new(1440., 1000.);
fn fixture() -> (tempfile::TempDir, CellEditor, db::AssetId) {
    let (temporary, mut app, asset) = blueprint_fixture();
    // These cases control publication explicitly. Hold only the independent
    // autosave timer; real recovery flush, pending receipts and explicit saves
    // retain their original paths (see the existing publication-hold regression).
    #[cfg(feature = "memory-authoring-test")]
    app.project_controller
        .hold_background_publication_for_test(true);
    (temporary, app, asset)
}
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
    eprintln!(
        "settings read/write: open={} stale={} status={} draft={:?}",
        app.project_settings.opened,
        app.project_settings.stale,
        app.project_settings.status,
        app.project_settings.draft.as_ref().map(|d| &d.name)
    );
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
fn publish_fixture(app: &mut CellEditor) {
    let saved = app.project_controller.save_project();
    settle(app, Some(saved));
}

fn current_main(app: &CellEditor) -> ProjectEntrypointView {
    // This helper queries an entrypoint; run installation has an unrelated Busy gate.
    let (session, _) = app.project_controller.project_settings_source().unwrap();
    let revision =
        cell_project::ProjectRevision::new(session.current_explorer_snapshot().unwrap().generation);
    pollster::block_on(session.query_entrypoint(ProjectEntrypointQuery {
        project: session.manifest().project_id,
        expected_revision: revision,
        role: "main".into(),
    }))
    .unwrap()
}
fn select(app: &mut CellEditor, asset: db::AssetId) {
    app.set_settings_page("entry");
    pump(app);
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
    let (viewport, offset) = app
        .declarative
        .runtime()
        .scene()
        .with_widget(app.project_settings.form.unwrap().scroll, |w| {
            let scroll = w
                .as_any()
                .downcast_ref::<eui::widgets::ScrollView>()
                .unwrap();
            (scroll.viewport_rect(), scroll.scroll_offset())
        })
        .unwrap();
    let center = (bounds.min + bounds.max) * 0.5;
    assert!(
        center.x >= viewport.min.x
            && center.x <= viewport.max.x
            && center.y >= viewport.min.y
            && center.y <= viewport.max.y,
        "entry picker must be visible after page navigation: bounds={bounds:?} viewport={viewport:?} offset={offset:?}"
    );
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
fn document_settings_read_exposes_main_policy_and_preserves_unknown_roles() {
    let (_temp, mut app, bp) = blueprint_fixture();
    let before = current_main(&app);
    assert_eq!(
        before.policy,
        Some(crate::session_api::main_entrypoint_policy())
    );
    let (port, _) = app.project_controller.project_settings_source().unwrap();
    let unknown = pollster::block_on(port.query_entrypoint(ProjectEntrypointQuery {
        project: before.project,
        expected_revision: before.project_revision,
        role: "other".into(),
    }))
    .unwrap();
    assert!(unknown.policy.is_none());
    assert!(unknown.entry.is_none());
    app.open_project_settings().unwrap();
    wait_settings(&mut app);
    let snapshot = app.project_settings.snapshot.as_ref().unwrap();
    assert!(snapshot.assets.iter().any(|asset| asset.asset == bp));
    assert_eq!(current_main(&app), before);
}

#[test]
fn settings_picker_confirms_three_main_types_once_without_saving_dirty_author() {
    let (_temp, mut app, bp) = fixture();
    let ui = create_asset(&mut app, ProjectAssetTemplate::Ui);
    let scene = create_asset(&mut app, ProjectAssetTemplate::Scene);
    publish_fixture(&mut app);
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
        let expected_name = app
            .project_settings
            .snapshot
            .as_ref()
            .unwrap()
            .assets
            .iter()
            .find(|entry| entry.asset == asset)
            .unwrap()
            .display_name
            .clone();
        let option_label = app
            .declarative
            .runtime()
            .scene()
            .with_widget(ids.choice, |w| {
                w.as_any()
                    .downcast_ref::<Select>()
                    .unwrap()
                    .options()
                    .iter()
                    .find(|option| option.value() == asset.to_string())
                    .unwrap()
                    .label()
                    .to_owned()
            })
            .unwrap();
        assert_eq!(
            option_label, expected_name,
            "root entry names must not repeat their path"
        );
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
        wait_settings(&mut app);
        assert!(app.project_settings.is_open());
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
    app.close_project_settings();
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
    wait_settings(&mut app);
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
        .inspector_host
        .ui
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
    // This case needs a published fixture, not an implicit product save on mode change.
    let initialized = app.project_controller.save_project();
    settle(&mut app, Some(initialized));
    #[cfg(feature = "memory-first-authoring")]
    {
        let (source, _) = app.project_controller.project_settings_source().unwrap();
        let cursor = source.edit_cursor().unwrap();
        assert!(
            source
                .session_is_fully_published(source.manifest().project_id, cursor)
                .unwrap()
        );
    }
    let closed = app.project_controller.close_project();
    settle(&mut app, Some(closed));
    drop(app);
    let mut app = CellEditor::new_with_platform(PlatformCapabilities::for_platform(
        eui_winit::PlatformKind::Windows,
    ));
    app.project_controller
        .set_user_state_root_for_test(temp.path().join("readonly-user-state"));
    let opened = app.project_controller.open_project_path_with_access(
        &temp.path().join("blueprint.cell"),
        "只读入口设置",
        cell_project::ProjectAccessMode::ReadOnly,
    );
    settle(&mut app, Some(opened));
    {
        let (source, _) = app.project_controller.project_settings_source().unwrap();
        assert_eq!(
            source.access_mode().unwrap(),
            cell_project::ProjectAccessMode::ReadOnly
        );
    }
    assert!(!app.project_controller.has_project_write_access());
    app.open_project_settings().unwrap();
    wait_settings(&mut app);
    assert!(
        app.project_settings
            .snapshot
            .as_ref()
            .unwrap()
            .settings
            .read_only
    );
    let name = app.project_settings.form.unwrap().name;
    assert_eq!(
        app.declarative.runtime().scene().with_widget(name, |w| {
            w.as_any()
                .downcast_ref::<TextInput>()
                .unwrap()
                .is_read_only()
        }),
        Some(true)
    );
    let original_name = app.project_settings.draft.as_ref().unwrap().name.clone();
    app.handle_project_settings_action(
        &UiAction::new(name, UiActionKind::ValueChanged)
            .with_value(UiActionValue::Text("不能更改的项目名称".into())),
    );
    assert_eq!(
        app.project_settings.draft.as_ref().unwrap().name,
        original_name
    );
    let choice = app.project_settings.form.unwrap().choice;
    app.handle_project_settings_action(
        &UiAction::new(choice, UiActionKind::SelectionChanged).with_value(
            UiActionValue::Selection {
                index: 1,
                key: Some(UiSelectionKey::Text(bp.to_string())),
            },
        ),
    );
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
    wait_settings(&mut app);
    assert_eq!(current_main(&app), before);
    assert!(app.project_settings.is_open());
}

#[test]
fn metadata_busy_retry_preserves_successful_phase_and_original_revision() {
    let (_temp, mut app, _) = fixture();
    app.open_project_settings().unwrap();
    wait_settings(&mut app);
    let snapshot = app.project_settings.snapshot.take().unwrap();
    app.project_settings.read_session = Some(snapshot.source.clone());
    let mut lease = snapshot.lease;
    let entry = current_main(&app);
    app.project_settings.read_progress = Some(ReadProgress {
        phase: ReadPhase::Entry,
        settings: Some(snapshot.settings),
        ..Default::default()
    });
    assert!(
        app.accept_project_settings_read(&mut lease, ReadReply::Entry(entry.clone()))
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

fn edit_text(app: &mut CellEditor, id: WidgetId, value: &str) {
    app.declarative
        .runtime_mut()
        .perform_semantics_action(eui::SemanticsActionRequest {
            target: id,
            action: eui::SemanticsAction::SetValue(value.into()),
        });
    pump(app);
}
fn request_settings_close(app: &mut CellEditor) {
    let key = app.project_settings.key.clone().unwrap();
    let source = app
        .declarative
        .runtime()
        .scene()
        .with_widget(app.editor_documents.tabs, |w| {
            let mut source = None;
            w.visit_all_children(&mut |child| {
                if let Some(tabs) = child.as_any().downcast_ref::<eui::TabView>()
                    && tabs
                        .pages()
                        .iter()
                        .any(|page| page.key() == Some(key.as_str()))
                {
                    source = Some(child.id());
                }
            });
            source.unwrap()
        })
        .unwrap();
    app.handle_project_settings_action(
        &UiAction::new(source, UiActionKind::CloseRequested).with_value(UiActionValue::Selection {
            index: 0,
            key: Some(UiSelectionKey::Text(key)),
        }),
    );
    pump(app);
}
#[test]
fn project_settings_tab_reuses_draft_and_roundtrips_basic_fields_to_manifest() {
    let (temp, mut app, bp) = fixture();
    publish_fixture(&mut app);
    app.open_project_settings().unwrap();
    wait_settings(&mut app);
    let ids = app.project_settings.form.unwrap();
    let revision = app
        .project_settings
        .snapshot
        .as_ref()
        .unwrap()
        .lease
        .revision;
    edit_text(&mut app, ids.name, "四冲程课件");
    edit_text(&mut app, ids.author, "教学团队");
    edit_text(&mut app, ids.version, "1.2.0");
    edit_text(&mut app, ids.description, "吸气与压缩\n做功与排气");
    assert!(app.project_settings.dirty());
    assert_eq!(
        current_main(&app).project_revision,
        revision,
        "typing must stay a Draft"
    );
    app.open_project_settings().unwrap();
    assert_eq!(app.project_settings.form.unwrap().name, ids.name);
    assert_eq!(
        app.project_settings.draft.as_ref().unwrap().author,
        "教学团队"
    );
    let count = app
        .declarative
        .runtime()
        .scene()
        .with_widget(app.editor_documents.tabs, |w| {
            w.as_any()
                .downcast_ref::<WorkbenchViewGrid>()
                .unwrap()
                .snapshot()
                .groups
                .iter()
                .flat_map(|g| &g.view_order)
                .filter(|key| key.starts_with("project-settings/"))
                .count()
        })
        .unwrap();
    assert_eq!(count, 1);
    app.declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(ids.scroll, |w| {
            let scroll = w
                .as_any_mut()
                .downcast_mut::<eui::widgets::ScrollView>()
                .unwrap();
            assert!(
                scroll.vertical_scroll_range() > 0.,
                "basic form must exercise actual scrolling"
            );
            scroll.set_scroll_offset(Vec2::new(0., scroll.vertical_scroll_range()));
        });
    pump(&mut app);
    select(&mut app, bp);
    activate(&mut app, ids.apply);
    assert!(
        app.project_settings.is_open(),
        "dispatch is not a save receipt"
    );
    wait_settings(&mut app);
    assert!(!app.project_settings.dirty());
    assert_eq!(
        app.project_settings.form.unwrap().name,
        ids.name,
        "save keeps the live widgets"
    );
    let path = temp.path().join("blueprint.cell/project.json");
    let manifest: db::ProjectManifest =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert!(!manifest.raytracing_enabled);
    assert_eq!(manifest.name, "四冲程课件");
    assert_eq!(manifest.author, "教学团队");
    assert_eq!(manifest.description, "吸气与压缩\n做功与排气");
    assert_eq!(manifest.version, "1.2.0");
    assert_eq!(manifest.entrypoints.get("main"), Some(&bp));
    assert_eq!(
        current_main(&app).project_revision.value(),
        revision.value() + 1
    );
    app.set_settings_page("basic");
    pump(&mut app);
    edit_text(&mut app, ids.name, "取消这次修改");
    request_settings_close(&mut app);
    let cancel = app.project_settings.confirmation.as_ref().unwrap().1.cancel;
    activate(&mut app, cancel);
    assert!(app.project_settings.is_open());
    assert_eq!(
        app.project_settings.draft.as_ref().unwrap().name,
        "取消这次修改"
    );
    request_settings_close(&mut app);
    let discard = app
        .project_settings
        .confirmation
        .as_ref()
        .unwrap()
        .1
        .discard;
    activate(&mut app, discard);
    assert!(!app.project_settings.is_open());
    let manifest: db::ProjectManifest =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert!(!manifest.raytracing_enabled);
    assert_eq!(manifest.name, "四冲程课件");
}
#[test]
fn external_project_json_refresh_preserves_draft_on_conflict_then_imports_explicitly() {
    let (temp, mut app, _) = fixture();
    publish_fixture(&mut app);
    app.open_project_settings().unwrap();
    wait_settings(&mut app);
    let ids = app.project_settings.form.unwrap();
    edit_text(&mut app, ids.name, "本页草稿");
    let path = temp.path().join("blueprint.cell/project.json");
    let mut value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    value["name"] = serde_json::json!("外部文件名称");
    value["author"] = serde_json::json!("外部作者");
    value["raytracing_enabled"] = serde_json::json!(true);
    std::fs::write(&path, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
    activate(&mut app, ids.apply);
    wait_settings(&mut app);
    assert_eq!(
        app.project_settings.draft.as_ref().unwrap().name,
        "本页草稿"
    );
    assert!(app.project_settings.stale);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&std::fs::read(&path).unwrap()).unwrap()["name"],
        "外部文件名称"
    );
    activate(&mut app, ids.refresh);
    let cancel = app.project_settings.confirmation.as_ref().unwrap().1.cancel;
    activate(&mut app, cancel);
    assert_eq!(
        app.project_settings.draft.as_ref().unwrap().name,
        "本页草稿",
        "取消刷新确认不能丢弃仍未保存的输入"
    );
    assert!(app.project_settings.stale);
    activate(&mut app, ids.refresh);
    let reload = app.project_settings.confirmation.as_ref().unwrap().1.save;
    activate(&mut app, reload);
    wait_settings(&mut app);
    assert!(
        app.project_settings
            .snapshot
            .as_ref()
            .unwrap()
            .settings
            .external_settings
            .is_some()
    );
    activate(&mut app, ids.reload);
    wait_settings(&mut app);
    assert_eq!(
        app.project_settings.draft.as_ref().unwrap().name,
        "外部文件名称"
    );
    assert_eq!(
        app.project_settings.draft.as_ref().unwrap().author,
        "外部作者"
    );
    assert!(!app.project_settings.dirty());
    assert!(
        app.project_settings
            .draft
            .as_ref()
            .unwrap()
            .raytracing_enabled
    );
    edit_text(&mut app, ids.author, "本页保存的作者");
    activate(&mut app, ids.apply);
    wait_settings(&mut app);
    let manifest: db::ProjectManifest =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(manifest.author, "本页保存的作者");
    assert!(manifest.raytracing_enabled);
}
#[test]
fn repeated_external_changes_require_a_fresh_query_and_a_new_explicit_acceptance() {
    for retry_via_reload in [false, true] {
        let (temp, mut app, _) = fixture();
        publish_fixture(&mut app);
        app.open_project_settings().unwrap();
        wait_settings(&mut app);
        let ids = app.project_settings.form.unwrap();
        let baseline = app.project_settings.snapshot.as_ref().unwrap();
        let original = baseline.settings.settings.clone();
        let original_revision = baseline.lease.revision;
        let path = temp.path().join("blueprint.cell/project.json");
        let mut manifest: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();

        manifest["name"] = serde_json::json!("第一次外部修改");
        std::fs::write(&path, serde_json::to_vec_pretty(&manifest).unwrap()).unwrap();
        activate(&mut app, ids.refresh);
        wait_settings(&mut app);
        let first_hash = app
            .project_settings
            .snapshot
            .as_ref()
            .unwrap()
            .settings
            .manifest_hash;
        assert_eq!(app.project_settings.draft.as_ref(), Some(&original));
        assert!(
            app.project_settings
                .snapshot
                .as_ref()
                .unwrap()
                .settings
                .external_settings
                .is_some()
        );

        // A second query over a known external image must still be read-only.
        activate(&mut app, ids.refresh);
        wait_settings(&mut app);
        assert_eq!(app.project_settings.draft.as_ref(), Some(&original));
        assert_eq!(
            app.project_settings
                .snapshot
                .as_ref()
                .unwrap()
                .lease
                .revision,
            original_revision
        );

        // The file changes again after the user reviewed its first hash.
        manifest["name"] = serde_json::json!("第二次外部修改");
        std::fs::write(&path, serde_json::to_vec_pretty(&manifest).unwrap()).unwrap();
        activate(&mut app, ids.reload);
        wait_settings(&mut app);
        assert!(app.project_settings.stale);
        assert_eq!(app.project_settings.draft.as_ref(), Some(&original));

        // Both the Refresh button and a repeated acceptance of stale evidence
        // obtain fresh evidence without silently accepting the unseen file.
        activate(
            &mut app,
            if retry_via_reload {
                ids.reload
            } else {
                ids.refresh
            },
        );
        wait_settings(&mut app);
        let refreshed = app.project_settings.snapshot.as_ref().unwrap();
        assert!(!app.project_settings.stale);
        assert_ne!(refreshed.settings.manifest_hash, first_hash);
        assert_eq!(refreshed.lease.revision, original_revision);
        assert_eq!(&refreshed.settings.settings, &original);
        assert_eq!(app.project_settings.draft.as_ref(), Some(&original));
        assert_eq!(
            refreshed.settings.external_settings.as_ref().unwrap().name,
            "第二次外部修改"
        );

        activate(&mut app, ids.reload);
        wait_settings(&mut app);
        let accepted = app.project_settings.snapshot.as_ref().unwrap();
        assert!(accepted.settings.external_settings.is_none());
        assert!(accepted.lease.revision > original_revision);
        assert_eq!(accepted.settings.settings.name, "第二次外部修改");
        assert!(!app.project_settings.dirty());
    }
}

#[test]
fn settings_tab_preserves_scene_when_switching_and_clean_background_does_not_block_preview() {
    let (_temp, mut app, _) = fixture();
    let scene = create_asset(&mut app, ProjectAssetTemplate::Scene);
    open(&mut app, scene);
    pump(&mut app);
    let before = app.project_controller.scene_snapshot().unwrap() as *const _;
    app.open_project_settings().unwrap();
    wait_settings(&mut app);
    assert!(app.project_controller.active_document().is_none());
    assert!(app.project_controller.author_surface_suspended());
    assert_eq!(
        app.project_controller.scene_snapshot().unwrap() as *const _,
        before
    );
    open(&mut app, scene);
    pump(&mut app);
    assert!(!app.project_controller.author_surface_suspended());
    assert_eq!(
        app.project_controller.scene_snapshot().unwrap() as *const _,
        before
    );
    assert!(app.project_settings.is_open());
    assert_eq!(
        app.explicit_run_command_enabled(CellEditorCommand::PreviewCurrentResource),
        Some(true)
    );
}

#[test]
#[ignore = "requires a real GPU; captures the live Workbench settings tab"]
fn capture_project_settings_tabs_gpu() {
    let (temp, mut app, _) = fixture();
    let scene = create_asset(&mut app, ProjectAssetTemplate::Scene);
    app.open_project_settings().unwrap();
    wait_settings(&mut app);
    let ids = app.project_settings.form.unwrap();
    edit_text(&mut app, ids.name, "四冲程内燃机");
    edit_text(&mut app, ids.author, "Cell 教学工作室");
    edit_text(&mut app, ids.version, "1.0.0");
    edit_text(
        &mut app,
        ids.description,
        "通过三维模型、动画与粒子特效，演示内燃机的吸气、压缩、做功与排气过程。",
    );
    select(&mut app, scene);
    activate(&mut app, ids.apply);
    wait_settings(&mut app);
    app.with_workbench_mut(|w| {
        w.set_region_visible(eui_components::WorkbenchRegion::PrimarySideBar, false);
        w.set_region_visible(eui_components::WorkbenchRegion::SecondarySideBar, false);
        w.set_region_visible(eui_components::WorkbenchRegion::Panel, false);
    });
    app.set_settings_page("basic");
    pump(&mut app);
    crate::ui::visual_regression::capture_workbench_page_gpu(
        &mut app,
        "/tmp/cell-settings-basic",
        "Project settings tab: basic info loaded from and saved to project.json.",
    );
    app.set_settings_page("entry");
    pump(&mut app);
    crate::ui::visual_regression::capture_workbench_page_gpu(
        &mut app,
        "/tmp/cell-settings-entry",
        "The same settings tab: authorized entry resource selection.",
    );
    if std::env::var_os("CELL_KEEP_SETTINGS_FIXTURE").is_some() {
        eprintln!(
            "Settings acceptance project: {}",
            temp.keep().join("blueprint.cell").display()
        );
    }
}

#[cfg(feature = "memory-authoring-test")]
fn settings_author(app: &CellEditor, asset: db::AssetId) -> cell_project::ProjectAuthorDocument {
    let (source, _) = app.project_controller.project_settings_source().unwrap();
    pollster::block_on(crate::run_input::read_with_backoff(
        &Default::default(),
        || {
            let revision = cell_project::ProjectRevision::new(
                source.current_explorer_snapshot().unwrap().generation,
            );
            source.read_author_document(
                cell_project::ProjectAuthorDocumentRequest {
                    project: source.manifest().project_id,
                    asset,
                    expected_project_revision: revision,
                    max_bytes: 32 * 1024 * 1024,
                },
                Default::default(),
            )
        },
    ))
    .unwrap()
}
#[cfg(feature = "memory-authoring-test")]
#[test]
fn settings_scoped_gui_keeps_graph_ui_pending_catalog_and_real_published_main() {
    use cell_id::IdGeneratorExt;
    let (temp, mut app, bp) = fixture();
    let ui = create_asset(&mut app, ProjectAssetTemplate::Ui);
    publish_fixture(&mut app);
    open(&mut app, bp);
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(BlueprintEditAction {
        context,
        kind: BlueprintEditKind::Create {
            template: blueprint_editor::NodeTemplate::Float,
            position: Vec2::new(80., 30.),
        },
    });
    settle(&mut app, None);
    let (source, _) = app.project_controller.project_settings_source().unwrap();
    let project = source.manifest().project_id;
    let request = cell_semantics::SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: ui_editor::widget_ref(ui, ui_editor::UiProjectAdapter::initial_root(ui)),
        operation: "ui.widget_create".parse().unwrap(),
        arguments: std::collections::BTreeMap::from([(
            "ui.widget_kind".parse().unwrap(),
            cell_semantics::SemanticValue::Text("label".into()),
        )]),
        expected_revision: Some(settings_author(&app, ui).document.revision),
        dry_run: false,
    };
    let changed = resource_browser::BrowserProjectPort::execute(
        &mut app.project_controller,
        cell_project::ProjectCommand::ApplySemanticAction { asset: ui, request },
        "Dirty UI fixture",
        resource_browser::BrowserCompletion::None,
    );
    settle(&mut app, Some(changed));
    let pending = resource_browser::BrowserProjectPort::execute(
        &mut app.project_controller,
        cell_project::ProjectCommand::CreateFolder {
            parent: cell_project::ProjectEntryRef::Project { id: project },
            name: "Still pending".into(),
        },
        "Pending catalog",
        resource_browser::BrowserCompletion::None,
    );
    settle(&mut app, Some(pending));
    let before_bp = settings_author(&app, bp);
    let before_ui = settings_author(&app, ui);
    assert!(before_bp.document.dirty && before_ui.document.dirty);
    let before_catalog = source.current_catalog().unwrap();
    app.open_project_settings().unwrap();
    wait_settings(&mut app);
    select(&mut app, bp);
    let form = app.project_settings.form.unwrap();
    app.set_settings_page("basic");
    pump(&mut app);
    edit_text(&mut app, form.name, "Scoped GUI settings");
    activate(&mut app, form.apply);
    assert!(app.project_settings.is_open());
    assert!(
        app.project_settings.dirty(),
        "accepting authorship is not Saved"
    );
    wait_settings(&mut app);
    assert!(
        !app.project_settings.dirty(),
        "{}",
        app.project_settings.status
    );
    for (asset, before) in [(bp, before_bp), (ui, before_ui)] {
        let after = settings_author(&app, asset);
        assert_eq!(after.document, before.document);
        assert_eq!(after.saved_revision, before.saved_revision);
    }
    assert_eq!(
        source.current_catalog().unwrap().assets,
        before_catalog.assets
    );
    let manifest: db::ProjectManifest = serde_json::from_slice(
        &std::fs::read(temp.path().join("blueprint.cell/project.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(manifest.name, "Scoped GUI settings");
    assert_eq!(manifest.entrypoints.get("main"), Some(&bp));
    // A separate read-only Core verifies persisted author state without changing the GUI source.
    let reopened = pollster::block_on(cell_project::DesktopProjectSession::open(
        temp.path().join("blueprint.cell"),
        cell_project::ProjectAccessMode::ReadOnly,
    ))
    .unwrap();
    reopened
        .register_domain_adapter(std::sync::Arc::new(
            blueprint_editor::BlueprintProjectAdapter::new(),
        ))
        .unwrap();
    reopened
        .register_domain_adapter(std::sync::Arc::new(ui_editor::UiProjectAdapter::new()))
        .unwrap();
    for asset in [bp, ui] {
        let doc = pollster::block_on(reopened.read_author_document(
            cell_project::ProjectAuthorDocumentRequest {
                project,
                asset,
                expected_project_revision: reopened.revision(),
                max_bytes: 32 * 1024 * 1024,
            },
            Default::default(),
        ))
        .unwrap();
        assert!(doc.document.dirty);
        let original = settings_author(&app, asset);
        assert_eq!(doc.document, original.document);
        assert_eq!(doc.saved_revision, original.saved_revision);
    }
    let mut expected = source.current_explorer_snapshot().unwrap();
    let actual = reopened.current_explorer_snapshot();
    // Access-mode presentation differs, but every retained catalog identity,
    // path, parent, name, kind and published generation must be identical.
    assert!(
        actual
            .entries
            .iter()
            .all(|entry| entry.state == cell_project::ProjectEntryState::ReadOnly)
    );
    for entry in &mut expected.entries {
        entry.state = cell_project::ProjectEntryState::ReadOnly;
    }
    assert_eq!(actual, expected);
}
#[cfg(feature = "memory-authoring-test")]
#[test]
fn settings_gui_unpublished_main_and_stale_full_cursor_reject_keep_draft() {
    use cell_id::IdGeneratorExt;
    let (temp, mut app, _bp) = fixture();
    publish_fixture(&mut app);
    let pending = create_asset(&mut app, ProjectAssetTemplate::Blueprint);
    app.open_project_settings().unwrap();
    wait_settings(&mut app);
    select(&mut app, pending);
    let draft = app.project_settings.draft.clone();
    let before = std::fs::read(temp.path().join("blueprint.cell/project.json")).unwrap();
    let form = app.project_settings.form.unwrap();
    activate(&mut app, form.apply);
    wait_settings(&mut app);
    assert_eq!(app.project_settings.draft, draft);
    assert!(app.project_settings.is_open());
    assert!(app.project_settings.dirty());
    assert!(
        app.project_settings.status.contains("unpublished"),
        "{}",
        app.project_settings.status
    );
    assert_eq!(
        std::fs::read(temp.path().join("blueprint.cell/project.json")).unwrap(),
        before
    );

    let (temp, mut app, _) = fixture();
    publish_fixture(&mut app);
    app.open_project_settings().unwrap();
    wait_settings(&mut app);
    let form = app.project_settings.form.unwrap();
    edit_text(&mut app, form.name, "Keep stale GUI draft");
    let original = app.project_settings.snapshot.as_ref().unwrap();
    let source = original.source.clone();
    let mut settings = original.settings.settings.clone();
    settings.author = "Independent accepted author".into();
    let plan = pollster::block_on(source.prepare_session_edit(
        cell_id::SystemIdGenerator.generate(),
        cell_project::ProjectCommand::UpdateProjectSettings {
            settings,
            expected_manifest: original.settings.manifest_hash,
        },
        "Independent settings acceptance".into(),
        original.lease.revision,
        original.lease.edit.unwrap(),
    ))
    .unwrap();
    let accepted = pollster::block_on(source.apply_prepared_session_edit(plan)).unwrap();
    assert_eq!(
        accepted.status,
        cell_project::ProjectSessionEditStatus::AcceptedInSession
    );
    let before = std::fs::read(temp.path().join("blueprint.cell/project.json")).unwrap();
    activate(&mut app, form.apply);
    wait_settings(&mut app);
    assert_eq!(
        app.project_settings.draft.as_ref().unwrap().name,
        "Keep stale GUI draft"
    );
    assert!(app.project_settings.stale && app.project_settings.dirty());
    assert_eq!(source.author_cursor().unwrap(), Some(accepted.to));
    assert_eq!(
        std::fs::read(temp.path().join("blueprint.cell/project.json")).unwrap(),
        before
    );
}

fn recent_settings_navigation_case(save: bool) {
    use crate::project_picker::{FixedProjectPicker, ProjectSelectionResult};
    use cell_project::{
        DesktopProjectStoreProvider, ProjectCreateRequest, ProjectLocator, ProjectStoreProvider,
        ProjectStoreRecord,
    };
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path().join("recent-state");
    let provider = DesktopProjectStoreProvider::with_user_state_root(&state);
    let old_path = temp.path().join("CleanOld.cell");
    drop(
        pollster::block_on(provider.create_project(ProjectCreateRequest {
            name: "CleanOld".into(),
            locator: Some(ProjectLocator::DesktopPath(old_path.clone())),
        }))
        .unwrap(),
    );
    let picker = FixedProjectPicker::new([ProjectSelectionResult::Selected(
        crate::command::ProjectSelection::NativePath(old_path.to_str().unwrap().into()),
    )]);
    let mut app = CellEditor::new_with_platform_and_picker(
        eui_winit::PlatformCapabilities::for_platform(eui_winit::PlatformKind::Windows),
        Box::new(picker),
    );

    let path = temp.path().join("RecentTarget.cell");
    let target = pollster::block_on(provider.create_project(ProjectCreateRequest {
        name: "RecentTarget".into(),
        locator: Some(ProjectLocator::DesktopPath(path.clone())),
    }))
    .unwrap();
    let id = target.manifest().project_id;
    drop(target);
    pollster::block_on(provider.remember_recent_project(ProjectStoreRecord {
        project_id: id,
        name: "RecentTarget".into(),
        locator: ProjectLocator::DesktopPath(path.canonicalize().unwrap()),
    }))
    .unwrap();
    app.project_controller.set_user_state_root_for_test(state);
    assert!(app.execute_command_id("file.open-project"));
    settle(&mut app, None);

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while app.project_controller.needs_background_poll() {
        if let Some(outcome) = app.project_controller.poll_async() {
            app.apply_project_outcome(outcome);
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    app.open_project_settings().unwrap();
    wait_settings(&mut app);
    let field = app.project_settings.form.unwrap().name;
    edit_text(&mut app, field, "保留当前设置草稿");
    let old = app.project_controller.current_project_id();
    let index = app
        .project_controller
        .recent_projects()
        .iter()
        .position(|r| r.project_id == id)
        .unwrap();
    let recent = format!(
        "file.recent.{}.{index}",
        app.project_controller.recent_projects_generation()
    );
    assert!(app.execute_command_id(&recent));
    assert!(app.pending_recent_project.is_some());
    let cancel = app.project_settings.confirmation.as_ref().unwrap().1.cancel;
    activate(&mut app, cancel);
    assert!(app.pending_recent_project.is_none());
    assert_eq!(app.project_controller.current_project_id(), old);
    assert_eq!(
        app.project_settings.draft.as_ref().unwrap().name,
        "保留当前设置草稿"
    );
    assert!(app.execute_command_id(&recent));
    let ids = app.project_settings.confirmation.as_ref().unwrap().1;
    activate(&mut app, if save { ids.save } else { ids.discard });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while app.project_settings.needs_frame() || app.pending_settings_navigation.is_some() {
        pump(&mut app);
        assert!(
            std::time::Instant::now() < deadline,
            "settings navigation must settle: {}",
            app.project_settings.status
        );
        std::thread::yield_now();
    }
    settle(&mut app, None);
    assert_eq!(
        app.project_controller.current_project_id(),
        Some(id),
        "gate={:?}; status={}; workbench={:?}; pendingRecent={:?}; pendingSettings={:?}; canOpen={}",
        app.current_live_gate(),
        app.project_settings.status,
        app.declarative
            .runtime()
            .scene()
            .with_widget(app.ids.workbench, |w| w
                .as_any()
                .downcast_ref::<Workbench>()
                .unwrap()
                .chrome()
                .status_left
                .clone()),
        app.pending_recent_project,
        app.pending_settings_navigation,
        app.project_controller.can_open_project()
    );
    assert!(app.pending_recent_project.is_none());
}

#[test]
fn recent_project_settings_cancel_and_discard_preserve_frozen_navigation_target() {
    recent_settings_navigation_case(false);
}
#[test]
fn recent_project_settings_cancel_and_save_preserve_frozen_navigation_target() {
    recent_settings_navigation_case(true);
}
