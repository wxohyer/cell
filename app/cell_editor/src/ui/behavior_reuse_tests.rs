use super::super::blueprint_tests::{create_asset, fixture, settle};
use super::*;
use crate::project_controller::ProjectAssetTemplate;
use eui::{Select, SemanticsAction, SemanticsActionRequest};
const SIZE: math::Vec2 = math::Vec2::new(1440., 1000.);
fn pump(app: &mut CellEditor) {
    let frame = app.update(&Default::default(), SIZE);
    app.process_frame(frame, SIZE);
}
fn wait(app: &mut CellEditor) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        if app.project_controller.has_pending_operation() {
            settle(app, None);
        }
        pump(app);
        if !app.behavior_reuse.needs_frame() && !app.project_controller.has_pending_operation() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{} / {}",
            app.behavior_reuse.library_status,
            app.behavior_reuse.slot_status
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    pump(app);
}
fn show(app: &mut CellEditor) {
    wait(app);
    let bounds = app
        .declarative
        .runtime()
        .scene()
        .with_widget(app.ids.activity_bar, |w| {
            let bar = w
                .as_any()
                .downcast_ref::<eui_components::ActivityBar>()
                .unwrap();
            bar.item_bounds_for_key("behavior-reuse")
                .unwrap_or_else(|| {
                    panic!(
                        "missing declaration activity: {:?}",
                        bar.items()
                            .iter()
                            .map(|i| (&i.key, &i.label))
                            .collect::<Vec<_>>()
                    )
                })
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
    wait(app);
    assert_eq!(
        app.declarative
            .runtime()
            .scene()
            .with_widget(app.ids.primary_side_bar, |w| w
                .as_any()
                .downcast_ref::<eui_components::SideBarHost>()
                .unwrap()
                .active_key()
                .map(str::to_owned)),
        Some(Some("behavior-reuse".into()))
    );
    assert!(app.behavior_reuse.opened);
}

fn id(app: &mut CellEditor, name: &str) -> WidgetId {
    if let Some(form) = app.behavior_reuse.form.as_mut() {
        form.outputs_mut()[0].id(name).unwrap()
    } else {
        app.behavior_reuse
            .source_view
            .as_mut()
            .unwrap()
            .output_mut()
            .id(name)
            .unwrap()
    }
}
fn slot_id(app: &mut CellEditor, name: &str) -> WidgetId {
    app.behavior_reuse
        .slot_ui
        .as_mut()
        .unwrap()
        .output_mut()
        .id(name)
        .unwrap()
}
fn semantic(app: &mut CellEditor, target: WidgetId, action: SemanticsAction) {
    let intent = format!("{action:?}");
    eprintln!(
        "before={:?} primary={:?}",
        app.declarative.runtime().scene().with_widget(target, |w| (
            w.is_enabled(),
            w.bounds(),
            w.semantics().label.clone()
        )),
        app.declarative
            .runtime()
            .scene()
            .with_widget(app.ids.primary_side_bar, |w| w
                .as_any()
                .downcast_ref::<eui_components::SideBarHost>()
                .unwrap()
                .active_key()
                .map(str::to_owned))
    );

    app.declarative
        .runtime_mut()
        .perform_semantics_action(SemanticsActionRequest { target, action });
    let frame = app.update(&Default::default(), SIZE);
    eprintln!(
        "semantic {intent} target={target:?} actions={:?}",
        frame
            .actions
            .iter()
            .map(|a| (a.source, a.kind))
            .collect::<Vec<_>>()
    );
    eprintln!(
        "after_update={:?}",
        app.declarative.runtime().scene().with_widget(target, |w| (
            w.is_enabled(),
            w.bounds(),
            w.semantics().label.clone()
        ))
    );
    app.process_frame(frame, SIZE);
    eprintln!(
        "declaration={} library={} pending={}",
        app.behavior_reuse.status,
        app.behavior_reuse.library_status,
        app.project_controller.has_pending_operation()
    );
}
fn select(app: &mut CellEditor, target: WidgetId, index: usize) {
    semantic(app, target, SemanticsAction::ScrollIntoView);
    let bounds = app
        .declarative
        .runtime()
        .scene()
        .semantics_tree()
        .and_then(|tree| tree.find(target).map(|node| node.bounds))
        .expect("visible selector semantics");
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
            .with_widget(target, |w| w
                .as_any()
                .downcast_ref::<Select>()
                .unwrap()
                .is_open())
            .unwrap()
    );
    let steps = app
        .declarative
        .runtime()
        .scene()
        .with_widget(target, |w| {
            w.as_any().downcast_ref::<Select>().unwrap().options()[..index]
                .iter()
                .filter(|option| !option.is_disabled())
                .count()
        })
        .unwrap();
    for key in std::iter::once(input::UiInputKey::Home)
        .chain(std::iter::repeat_n(input::UiInputKey::ArrowDown, steps))
        .chain(std::iter::once(input::UiInputKey::Enter))
    {
        input.key_input(key.clone(), true, false);
        let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
        app.process_frame(frame, SIZE);
        input.key_input(key, false, false);
        let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
        app.process_frame(frame, SIZE);
    }
}
fn author(app: &CellEditor, asset: db::AssetId) -> cell_project::ProjectAuthorDocument {
    let (session, revision, _) = app.project_controller.application_run_source().unwrap();
    pollster::block_on(session.read_author_document(
        cell_project::ProjectAuthorDocumentRequest {
            project: session.manifest().project_id,
            asset,
            expected_project_revision: revision,
            max_bytes: 32 * 1024 * 1024,
        },
        Default::default(),
    ))
    .unwrap()
}
#[test]
fn real_declaration_field_is_draft_then_one_command_and_stale_button_cannot_write() {
    let (_temp, mut app, asset) = fixture();
    show(&mut app);
    let session = app.project_controller.automation_session().unwrap();
    let before = author(&app, asset);
    let history = session.history_state().unwrap();
    let field = id(&mut app, "member-name");
    semantic(
        &mut app,
        field,
        SemanticsAction::SetValue("gui_function".into()),
    );
    assert_eq!(author(&app, asset), before);
    assert!(
        app.behavior_reuse
            .has_unconfirmed_draft(app.declarative.runtime().scene())
    );
    let apply = id(&mut app, "member-apply");
    semantic(&mut app, apply, SemanticsAction::Activate);
    wait(&mut app);
    let after = author(&app, asset);
    let document = blueprint_editor::decode_program(&after.document.bytes).unwrap();
    assert!(
        document
            .attachment
            .inline_definition()
            .unwrap()
            .interfaces
            .iter()
            .any(|i| i.name == "gui_function"),
        "{} / {} pending={} context={:?}",
        app.behavior_reuse.status,
        app.behavior_reuse.library_status,
        app.project_controller.has_pending_operation(),
        app.project_controller.blueprint_edit_context()
    );
    assert_eq!(
        session.history_state().unwrap().undo_len,
        history.undo_len + 1
    );
    let current = author(&app, asset);
    semantic(&mut app, apply, SemanticsAction::Activate);
    pump(&mut app);
    assert_eq!(author(&app, asset), current);
}
#[test]
fn real_library_picker_and_local_parameter_staging_attach_one_valid_shared_slot() {
    library_picker_flow(false);
}
#[test]
fn real_library_refresh_recovers_missing_initial_owner_projection_before_publishing_choices() {
    library_picker_flow(true);
}
fn library_picker_flow(missing_initial_projection: bool) {
    let (temp, mut app, _) = fixture();
    let owner = create_asset(&mut app, ProjectAssetTemplate::Scene);
    open_scene(&mut app, owner);
    let result = app.project_controller.scene_create_entity();
    settle(&mut app, Some(result));
    app.set_spatial_author_surface(crate::spatial_author_document::SceneAuthorSurface::Logic)
        .unwrap();
    settle(&mut app, None);
    let result = app.project_controller.ensure_spatial_ready_handler();
    settle(&mut app, Some(result));
    let context = app.project_controller.blueprint_edit_context().unwrap();
    let target = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .spatial_local_choices[0]
        .reference
        .clone();
    let request = cell_semantics::SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: blueprint_editor::graph_semantic_ref(context.asset.into_raw(), context.graph),
        operation: "behavior.local_reference_create".parse().unwrap(),
        arguments: [
            (
                "behavior.name".parse().unwrap(),
                cell_semantics::SemanticValue::Text("host".into()),
            ),
            (
                "behavior.target".parse().unwrap(),
                cell_semantics::SemanticValue::Reference(Box::new(target)),
            ),
            (
                "blueprint.position_x".parse().unwrap(),
                cell_semantics::SemanticValue::Number(20.),
            ),
            (
                "blueprint.position_y".parse().unwrap(),
                cell_semantics::SemanticValue::Number(30.),
            ),
        ]
        .into(),
        expected_revision: Some(context.document_revision),
        dry_run: false,
    };
    let outcome =
        app.project_controller
            .apply_behavior_author_request(context, request, "fixture binding");
    settle(&mut app, Some(outcome));
    show(&mut app);
    let extract = id(&mut app, "library-extract");
    semantic(&mut app, extract, SemanticsAction::Activate);
    wait(&mut app);
    assert!(
        app.behavior_reuse.source_view.is_some(),
        "Shared owner must not keep a fake editable graph"
    );
    let shared = scene_editor::SceneProjectAdapter::new()
        .decode(&author(&app, owner).document.bytes)
        .unwrap();
    let source = shared.attachment.unwrap().source;
    assert!(matches!(
        source,
        blueprint_editor::BehaviorSource::Shared { .. }
    ));
    let other = create_asset(&mut app, ProjectAssetTemplate::Scene);
    open_scene(&mut app, other);
    let outcome = app.project_controller.scene_create_entity();
    settle(&mut app, Some(outcome));
    app.set_spatial_author_surface(crate::spatial_author_document::SceneAuthorSurface::Logic)
        .unwrap();
    show(&mut app);
    let before = author(&app, other);
    if missing_initial_projection {
        // Model the observable state after a bounded initial read failed. The
        // user-visible Refresh must drive the missing formal reads itself.
        app.behavior_reuse.slot_projection = None;
        app.behavior_reuse.slot_lease = None;
        app.behavior_reuse.slot_status = "initial read unavailable".into();
    }
    let session = app.project_controller.automation_session().unwrap();
    let history = session.history_state().unwrap();
    let refresh = id(&mut app, "library-refresh");
    semantic(&mut app, refresh, SemanticsAction::Activate);
    wait(&mut app);
    assert_eq!(
        app.behavior_reuse.library_choices.len(),
        1,
        "{}",
        app.behavior_reuse.library_status
    );
    assert!(
        app.behavior_reuse.slot_projection.is_some(),
        "authorized choices cannot precede complete owner metadata"
    );
    assert_eq!(
        author(&app, other),
        before,
        "metadata refresh must not mutate the owner"
    );
    let picker = id(&mut app, "library-choice");
    select(&mut app, picker, 0);
    wait(&mut app);
    assert!(
        app.behavior_reuse.source_parameter_asset.is_some(),
        "{}",
        app.behavior_reuse.library_status
    );
    let choice = slot_id(&mut app, "slot-choice");
    select(&mut app, choice, 0);
    let stage = slot_id(&mut app, "slot-apply");
    semantic(&mut app, stage, SemanticsAction::Activate);
    assert_eq!(author(&app, other), before);
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(app.behavior_reuse.source_parameters.len(), 1);
    let apply = id(&mut app, "library-use");
    semantic(&mut app, apply, SemanticsAction::Activate);
    wait(&mut app);
    let body = scene_editor::SceneProjectAdapter::new()
        .decode(&author(&app, other).document.bytes)
        .unwrap();
    let attachment = body.attachment.unwrap();
    assert_eq!(attachment.slot.targets.len(), 1);
    assert!(matches!(
        attachment.source,
        blueprint_editor::BehaviorSource::Shared { .. }
    ));
    assert_eq!(
        session.history_state().unwrap().undo_len,
        history.undo_len + 1
    );
    let outcome = app.project_controller.save_project();
    settle(&mut app, Some(outcome));
    wait(&mut app);
    let saved = author(&app, other);
    assert!(!saved.document.dirty);
    drop(session);
    drop(app);
    let provider = cell_project::DesktopProjectStoreProvider::new();
    let reopened = pollster::block_on(
        crate::project_controller::document_project::open_v3_session(
            &provider,
            cell_project::ProjectLocator::DesktopPath(temp.path().join("blueprint.cell")),
            cell_project::ProjectAccessMode::ReadOnly,
        ),
    )
    .unwrap();
    reopened
        .register_domain_adapter(std::sync::Arc::new(scene_editor::SceneProjectAdapter::new()))
        .unwrap();
    reopened
        .register_domain_adapter(std::sync::Arc::new(
            blueprint_editor::BlueprintLibraryProjectAdapter::new(),
        ))
        .unwrap();
    let body = pollster::block_on(reopened.read_author_document(
        cell_project::ProjectAuthorDocumentRequest {
            project: reopened.manifest().project_id,
            asset: other,
            expected_project_revision: reopened.current_project_revision().unwrap(),
            max_bytes: 32 * 1024 * 1024,
        },
        Default::default(),
    ))
    .unwrap();
    assert_eq!(body.document.bytes, saved.document.bytes);
    assert!(!body.document.dirty);
}

fn open_scene(app: &mut CellEditor, asset: db::AssetId) {
    app.handle_browser_action(ProjectBrowserAction::Explorer {
        source_id: "project".into(),
        action: ProjectExplorerAction::OpenPinned {
            key: asset.to_string(),
        },
    });
    settle(app, None);
}

fn library_fixture(zero_graph: bool) -> (tempfile::TempDir, CellEditor, db::AssetId) {
    let (temp, mut app, _) = fixture();
    let session = app.project_controller.automation_session().unwrap();
    let project = session.manifest().project_id;
    let generation = app.project_controller.automation_generation();
    if zero_graph {
        let library = blueprint_editor::BlueprintLibraryDocument::new(
            blueprint_editor::BlueprintDefinition::new(cell_id::SystemIdGenerator.generate()),
            blueprint_editor::LibraryRequirements::<cell_project::ProjectDomainAssetReference> {
                host_kind: blueprint_editor::LibraryHostKind::Utility,
                bindings: Default::default(),
            },
        );
        let bytes = blueprint_editor::library_document::encode_library(&library).unwrap();
        let outcome = app.project_controller.handle(
            "project",
            ProjectExplorerAction::ImportFiles {
                destination_key: project.to_string(),
                files: vec![eui_components::ProjectExplorerImportFile {
                    name: "Declarations.blueprint_library".into(),
                    bytes,
                }],
            },
        );
        settle(&mut app, Some(outcome));
    } else {
        let result = pollster::block_on(session.execute_command(
            cell_project::ProjectCommand::CreateAsset {
                parent: cell_project::ProjectEntryRef::Project { id: project },
                name: "Declarations.blueprint_library".into(),
                kind: blueprint_editor::library_document::library_asset_kind(),
            },
            "fixture library".into(),
        ))
        .unwrap();
        assert_eq!(result.status, cell_project::ProjectCommandStatus::Applied);
        let outcome = app
            .project_controller
            .consume_automation_result(project, generation, result);
        settle(&mut app, Some(outcome));
    }
    let asset = session
        .current_catalog()
        .unwrap()
        .assets
        .values()
        .find(|a| a.kind == blueprint_editor::library_document::library_asset_kind())
        .unwrap()
        .id;
    app.handle_browser_action(ProjectBrowserAction::Explorer {
        source_id: "project".into(),
        action: ProjectExplorerAction::OpenPinned {
            key: asset.to_string(),
        },
    });
    // The existing graph surface intentionally reports no graph; declaration reads
    // are independently authorized and must not fabricate one to satisfy that surface.
    while app.project_controller.has_pending_operation() {
        let outcome = app
            .project_controller
            .complete_pending_for_test(Default::default());
        if let Some(code) = &outcome.error_code {
            assert!(
                zero_graph
                    && matches!(
                        code,
                        crate::project_controller::ProjectControllerErrorCode::Session(
                            cell_project::ProjectSessionErrorCode::NotFound
                        )
                    ),
                "{outcome:?}"
            );
        }
        app.apply_project_outcome(outcome);
        pump(&mut app);
    }
    show(&mut app);
    (temp, app, asset)
}
fn create_member(app: &mut CellEditor, asset: db::AssetId, category: usize, label: &str) {
    let select_id = id(app, "member-category");
    select(app, select_id, category);
    let before = author(app, asset);
    let session = app.project_controller.automation_session().unwrap();
    let history = session.history_state().unwrap();
    let field = id(app, "member-name");
    semantic(app, field, SemanticsAction::SetValue(label.into()));
    assert_eq!(
        author(app, asset),
        before,
        "field Draft cannot mutate the Library"
    );
    let submit = id(app, "member-apply");
    semantic(app, submit, SemanticsAction::Activate);
    wait(app);
    assert_eq!(
        session.history_state().unwrap().undo_len,
        history.undo_len + 1,
        "{}",
        app.behavior_reuse.status
    );
    assert_eq!(
        author(app, asset).document.revision,
        before.document.revision + 1
    );
    let confirmed = author(app, asset);
    semantic(app, submit, SemanticsAction::Activate);
    wait(app);
    assert_eq!(
        author(app, asset),
        confirmed,
        "retired declaration button cannot submit again"
    );
    assert_eq!(
        session.history_state().unwrap().undo_len,
        history.undo_len + 1
    );
}
#[test]
fn zero_graph_library_types_and_first_function_use_real_definition_without_fake_graph() {
    let (temp, mut app, asset) = library_fixture(true);
    let before = author(&app, asset);
    let definition = blueprint_editor::library_document::decode_library(&before.document.bytes)
        .unwrap()
        .definition;
    assert!(definition.graphs.is_empty());
    assert_eq!(
        app.behavior_reuse.form.as_ref().unwrap().context().graph,
        None
    );
    let selector = id(&mut app, "member-category");
    assert!(
        app.declarative
            .runtime()
            .scene()
            .with_widget(selector, |w| w
                .as_any()
                .downcast_ref::<Select>()
                .unwrap()
                .options()[2]
                .is_disabled())
            .unwrap()
    );
    let name = id(&mut app, "member-name");
    semantic(
        &mut app,
        name,
        SemanticsAction::SetValue("CancelledFunction".into()),
    );
    let cancel = id(&mut app, "member-cancel");
    semantic(&mut app, cancel, SemanticsAction::Activate);
    wait(&mut app);
    assert_eq!(
        author(&app, asset),
        before,
        "cancel must leave the zero-graph definition unchanged"
    );
    create_member(&mut app, asset, 3, "Numbers");
    let typed =
        blueprint_editor::library_document::decode_library(&author(&app, asset).document.bytes)
            .unwrap();
    assert!(typed.definition.graphs.is_empty());
    assert_eq!(typed.definition.id, definition.id);
    assert_eq!(typed.definition.types.len(), 1);
    create_member(&mut app, asset, 0, "FirstFunction");
    assert!(
        app.behavior_reuse
            .form
            .as_ref()
            .unwrap()
            .context()
            .graph
            .is_some()
    );
    library_roundtrip(temp, app, asset);
}
#[test]
fn ordinary_library_gui_function_task_type_and_graph_local_confirm_once_and_reopen() {
    let (temp, mut app, asset) = library_fixture(false);
    let original =
        blueprint_editor::library_document::decode_library(&author(&app, asset).document.bytes)
            .unwrap()
            .definition
            .id;
    for (category, label) in [
        (0, "LibraryFunction"),
        (1, "LibraryTask"),
        (3, "LibraryArray"),
        (2, "LibraryLocal"),
        (6, "LibraryVariable"),
    ] {
        create_member(&mut app, asset, category, label);
    }
    let doc =
        blueprint_editor::library_document::decode_library(&author(&app, asset).document.bytes)
            .unwrap();
    assert_eq!(doc.definition.id, original);
    assert!(
        doc.definition
            .interfaces
            .iter()
            .any(|i| i.kind == blueprint_editor::InterfaceKind::Function)
    );
    assert!(
        doc.definition
            .interfaces
            .iter()
            .any(|i| i.kind == blueprint_editor::InterfaceKind::Task)
    );
    assert_eq!(doc.definition.types.len(), 1);
    assert!(
        doc.definition
            .variables
            .iter()
            .any(|v| v.name == "LibraryVariable")
    );
    assert!(
        doc.definition
            .graphs
            .iter()
            .any(|g| g.locals.iter().any(|l| l.name == "LibraryLocal"))
    );
    library_roundtrip(temp, app, asset);
}
fn library_roundtrip(temp: tempfile::TempDir, mut app: CellEditor, asset: db::AssetId) {
    let outcome = app.project_controller.save_project();
    settle(&mut app, Some(outcome));
    wait(&mut app);
    let saved = author(&app, asset);
    assert!(!saved.document.dirty);
    drop(app);
    let provider = cell_project::DesktopProjectStoreProvider::new();
    let session = pollster::block_on(
        crate::project_controller::document_project::open_v3_session(
            &provider,
            cell_project::ProjectLocator::DesktopPath(temp.path().join("blueprint.cell")),
            cell_project::ProjectAccessMode::ReadOnly,
        ),
    )
    .unwrap();
    session
        .register_domain_adapter(std::sync::Arc::new(
            blueprint_editor::BlueprintLibraryProjectAdapter::new(),
        ))
        .unwrap();
    let reopened = pollster::block_on(session.read_author_document(
        cell_project::ProjectAuthorDocumentRequest {
            project: session.manifest().project_id,
            asset,
            expected_project_revision: session.current_project_revision().unwrap(),
            max_bytes: 32 * 1024 * 1024,
        },
        Default::default(),
    ))
    .unwrap();
    assert_eq!(reopened.document.bytes, saved.document.bytes);
    assert!(!reopened.document.dirty);
}

#[test]
fn declaration_library_reuses_qualified_definition_and_hidden_projection_keeps_draft() {
    let (_temporary, mut app, asset) = library_fixture(true);
    show(&mut app);
    let (context, source) = app.library_declaration_projection(false).unwrap().unwrap();
    for _ in 0..3 {
        let (current, definition) = app.library_declaration_projection(false).unwrap().unwrap();
        assert_eq!(current, context);
        assert!(
            std::sync::Arc::ptr_eq(&source, &definition),
            "stable qualified library reads must share the parsed definition"
        );
    }
    let before = author(&app, asset);
    app.behavior_reuse.library_name = "retained local draft".into();
    app.sync_behavior_form();
    let field = id(&mut app, "library-name");
    let (region, _, _) = app.tool_view_owner("behavior-reuse").unwrap();
    app.with_workbench_mut(|workbench| workbench.set_region_visible(region, false));
    app.declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(field, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap()
                .set_text_silent("deferred hidden field")
        });
    for _ in 0..2 {
        app.declarative
            .runtime_mut()
            .scene_mut()
            .update(SIZE, Default::default());
    }
    for _ in 0..3 {
        app.poll_behavior_reuse();
        let frame = app
            .declarative
            .runtime_mut()
            .scene_mut()
            .update(SIZE, Default::default());
        assert_eq!(frame.timings.layout_passes, 0);
        assert!(!frame.mesh_changed);
        app.declarative
            .runtime()
            .scene()
            .with_widget(field, |widget| {
                assert_eq!(
                    widget
                        .as_any()
                        .downcast_ref::<eui::TextInput>()
                        .unwrap()
                        .text(),
                    "deferred hidden field"
                )
            })
            .unwrap();
    }
    app.with_workbench_mut(|workbench| workbench.set_region_visible(region, true));
    app.poll_behavior_reuse();
    assert_eq!(id(&mut app, "library-name"), field);
    app.declarative
        .runtime()
        .scene()
        .with_widget(field, |widget| {
            assert_eq!(
                widget
                    .as_any()
                    .downcast_ref::<eui::TextInput>()
                    .unwrap()
                    .text(),
                "retained local draft"
            )
        })
        .unwrap();
    let after = author(&app, asset);
    assert_eq!(after.document.bytes, before.document.bytes);
    assert_eq!(after.document.revision, before.document.revision);
    assert_eq!(after.project_revision, before.project_revision);
}
