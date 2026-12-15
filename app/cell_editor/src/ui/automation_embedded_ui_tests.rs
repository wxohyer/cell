//! Real socket input for the owning UI asset's retained Logic Inspector.
use super::super::blueprint_tests::{fixture, open, settle};
use super::*;
use crate::automation::{Automation, Request};
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
use std::sync::{Arc, mpsc};
use std::time::Duration;
const SIZE: Vec2 = Vec2::new(1440., 1000.);
fn frame(app: &mut CellEditor) {
    let frame = app.update(&Default::default(), SIZE);
    app.process_frame(frame, SIZE);
}
fn exchange(app: &mut CellEditor, request: Request) -> Reply {
    exchange_with_frame_demand(app, request).0
}
fn exchange_with_frame_demand(app: &mut CellEditor, request: Request) -> (Reply, bool) {
    let instance = app.automation.as_ref().unwrap().instance().clone();
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        sender
            .send(crate::automation::request(&instance, request))
            .unwrap();
    });
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut needs_frame = false;
    loop {
        needs_frame |= app.service_host_work();
        if let Ok(reply) = receiver.try_recv() {
            return (reply, needs_frame);
        }
        assert!(
            Instant::now() < deadline,
            "Inspector socket did not respond"
        );
        std::thread::yield_now();
    }
}
fn finish(app: &mut CellEditor, operation: &str) -> Reply {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let receipt = match exchange(
            app,
            Request::Operation {
                operation: operation.into(),
            },
        ) {
            Ok(receipt) => receipt,
            Err(error) if error.code == "busy" => {
                // Same read-only retry policy as operation.wait: keep the
                // original operation ID and deadline; never resubmit input.
                assert!(Instant::now() < deadline, "Inspector read stayed busy");
                std::thread::yield_now();
                continue;
            }
            Err(error) => return Err(error),
        };
        match receipt["receipt"]["state"].as_str() {
            Some("completed") => return Ok(receipt["receipt"]["result"].clone()),
            Some("failed") => {
                return Err(serde_json::from_value(receipt["receipt"]["error"].clone()).unwrap());
            }
            Some("pending") => {}
            other => panic!("unexpected Inspector receipt {other:?}: {receipt}"),
        }
        assert!(
            Instant::now() < deadline,
            "Inspector operation stayed pending: {receipt}"
        );
        std::thread::yield_now();
    }
}
fn stage(app: &mut CellEditor, request: Request) -> String {
    let (started, mut needs_frame) = exchange_with_frame_demand(app, request);
    let started = started.unwrap();
    let operation = started["operation"].as_str().unwrap().to_owned();
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let (receipt, requested) = exchange_with_frame_demand(
            app,
            Request::Operation {
                operation: operation.clone(),
            },
        );
        needs_frame |= requested;
        let receipt = match receipt {
            Ok(receipt) => receipt,
            Err(error) if error.code == "busy" => {
                assert!(
                    Instant::now() < deadline,
                    "Inspector pending read stayed busy"
                );
                std::thread::yield_now();
                continue;
            }
            Err(error) => panic!("Inspector pending read failed: {error:?}"),
        };
        assert_eq!(receipt["receipt"]["state"], "pending", "{receipt}");
        if app.automation_editor_ui.pending.is_some() {
            assert!(
                needs_frame,
                "staging real Inspector work must wake one normal host frame"
            );
            return operation;
        }
        assert!(
            Instant::now() < deadline,
            "Inspector did not reach Host pending"
        );
        std::thread::yield_now();
    }
}
fn observe(app: &mut CellEditor) -> serde_json::Value {
    let context = edit_context_to_ui(app.project_controller.blueprint_edit_context().unwrap());
    let operation = stage(
        app,
        Request::EditorUiObserve {
            context,
            expected_generation: None,
        },
    );
    let pending = app.automation_editor_ui.pending.as_ref().unwrap();
    let admission = pending.source.request_deadline().unwrap();
    assert_eq!(
        pending.expires, admission,
        "Host must not restart admission after authorization"
    );
    frame(app);
    let observation = finish(app, &operation).unwrap();
    assert!(
        app.automation_editor_ui
            .observation
            .as_ref()
            .unwrap()
            .expires
            > admission,
        "the captured observation has an independent lease after admission"
    );
    exchange(app, Request::OperationAck { operation }).unwrap();
    observation
}
fn authority(
    app: &CellEditor,
) -> (
    cell_project::ProjectAuthorDocument,
    cell_project::ProjectHistoryState,
    Option<cell_project::ProjectEditCursor>,
) {
    let asset = app.project_controller.active_document().unwrap().0;
    let session = app.project_controller.automation_session().unwrap();
    (
        super::super::ui_behavior_tests::author(app, asset),
        inspector_document_history(app),
        session.author_cursor().unwrap(),
    )
}
fn isolated(name: &str) -> bool {
    if std::env::var("CELL_EMBEDDED_INSPECTOR_CHILD").as_deref() == Ok(name) {
        return false;
    }
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .arg(format!("ui::automation_editor_ui::embedded_tests::{name}"))
        .args(["--exact", "--test-threads=1", "--nocapture"])
        .env("CELL_EMBEDDED_INSPECTOR_CHILD", name)
        .env("CELL_EDITOR_AUTOMATION_WRITE", "1")
        .status()
        .unwrap();
    assert!(
        status.success(),
        "isolated embedded Inspector test failed: {name}"
    );
    true
}
fn fixture_call() -> (tempfile::TempDir, CellEditor, blueprint_editor::NodeId) {
    let (directory, mut app, _) = fixture();
    let project = app.project_controller.current_project_id().unwrap();
    let (_, revision, _) = app.project_controller.application_run_source().unwrap();
    let outcome = app.project_controller.import_function_package(
        crate::function_package_picker::SelectedFunctionPackage {
            project,
            revision,
            destination: cell_project::ProjectEntryRef::Project { id: project },
            name: "InspectorProbe.cellfn".into(),
            bytes: include_bytes!(
                "../../../../blueprint_function_wasm/fixtures/function-library-probe.cellfn"
            )
            .to_vec(),
        },
    );
    settle(&mut app, Some(outcome));
    app.refresh_function_catalog().unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    while app.function_libraries.is_pending() {
        app.function_libraries.poll();
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    let entry = app
        .function_libraries
        .catalog()
        .into_iter()
        .find(|entry| entry.reference.identity.function_id == "fail")
        .unwrap();

    // Package-backed calls require a resolved resource dependency. Import the
    // complete UI through the document session before exercising the Inspector.
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    let asset = SystemIdGenerator.generate();
    let adapter = ui_editor::UiProjectAdapter::new();
    let mut layout = adapter
        .decode_layout(&adapter.create_layout_document(asset).unwrap())
        .unwrap();
    let definition = layout
        .attachment
        .as_mut()
        .unwrap()
        .inline_definition_mut()
        .unwrap();
    let graph = definition.main_event_graph.unwrap();
    let node =
        blueprint_editor::function_library::create_call(definition, graph, entry, [200., 150.])
            .unwrap();
    let command = cell_project::ProjectCommand::ImportDocumentResources {
        resources: vec![cell_project::ProjectDocumentResourceImport {
            asset: db::AssetImport {
                id: asset,
                kind: db::AssetKind::Custom("ui".into()),
                path: db::AssetPath::new("Inspector.eui").unwrap(),
                display_name: "Inspector".into(),
                tags: Default::default(),
                message: "Embedded Inspector fixture".into(),
                bytes: adapter.encode_layout(&layout).unwrap(),
            },
            revision: SystemIdGenerator.generate(),
            blobs: vec![],
        }],
    };
    let source = app.project_controller.automation_session().unwrap();
    let session = source.document_session().unwrap();
    let binding = app.project_controller.automation_generation();
    let receipt = pollster::block_on(session.execute_project_command(
        session.current_revision().unwrap(),
        SystemIdGenerator.generate(),
        command,
    ))
    .unwrap();
    assert_eq!(receipt.status, cell_project::ProjectCommandStatus::Applied);
    let outcome = app
        .project_controller
        .consume_automation_result(project, binding, receipt);
    settle(&mut app, Some(outcome));
    open(&mut app, asset);
    let snapshot = app.project_controller.ui_snapshot().unwrap();
    let intent = ui_editor_frontend::author_view::UiEventHandlerIntent {
        project: snapshot.project,
        asset,
        project_revision: snapshot.project_revision,
        root: snapshot.document.as_ref().unwrap().root,
        revision: snapshot.document_revision,
        target: None,
        host_event: "ui.mount".into(),
        action: ui_editor_frontend::author_view::UiEventHandlerAction::Ensure,
    };
    let outcome = app.project_controller.ui_ensure_event_handler(&intent);
    settle(&mut app, Some(outcome));
    app.set_ui_author_surface(ui_editor_frontend::author_view::UiAuthorSurface::Logic)
        .unwrap();
    settle(&mut app, None);
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    assert!(matches!(
        snapshot.document.node(node).unwrap().property,
        blueprint_editor::NodeProperty::LibraryCall(_)
    ));
    let outcome = app.project_controller.blueprint_select_node(None);
    settle(&mut app, Some(outcome));
    // Establish a published baseline before testing read-only input effects.
    // Otherwise the normal quiet-time save of fixture setup can legitimately
    // change revision/dirty or make the original input Busy during the test.
    let saved = app.project_controller.save_project();
    settle(&mut app, Some(saved));
    assert!(!app.project_controller.blueprint_snapshot().unwrap().dirty);
    assert_eq!(
        app.project_controller.active_document(),
        Some((asset, EditorKind::Ui))
    );
    // The bridge can observe only a mounted Inspector. The Logic surface
    // may still have the member list selected after the setup publication.
    app.inspector_owner = InspectorOwner::Editor;
    app.show_blueprint_sidebar_view("properties");
    app.select_inspector_tab();
    frame(&mut app);
    assert!(app.tool_view_visible("properties"));
    app.automation = Some(Automation::start(Arc::new(|| {})).unwrap());
    (directory, app, node)
}
fn selection_request(app: &CellEditor, node: blueprint_editor::NodeId) -> Request {
    let context = edit_context_to_ui(app.project_controller.blueprint_edit_context().unwrap());
    // The mounted graph already resolves the owning document's library sources.
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(snapshot.project, context.project);
    assert_eq!(snapshot.asset, context.asset);
    assert_eq!(snapshot.graph, context.graph);
    assert_eq!(snapshot.project_revision, context.project_revision);
    assert_eq!(snapshot.document_revision, context.document_revision);
    let selected = snapshot.document.node(node).unwrap();
    let target =
        blueprint_editor::node_semantic_ref(snapshot.asset.into_raw(), snapshot.graph, selected.id);
    assert_eq!(
        blueprint_editor::parse_node_target(&target),
        Some((context.asset.into_raw(), context.graph, node))
    );
    Request::EditorUiSelectNode { context, target }
}
fn select(app: &mut CellEditor, node: blueprint_editor::NodeId) {
    let geometry = app
        .blueprint_views
        .canvas_geometry()
        .expect("actual mounted Logic canvas");
    let canvas_access = app.declarative.runtime().scene().with_widget_bounded(
        geometry.widget,
        SemanticsLimits::default(),
        |_| (),
    );
    assert!(
        canvas_access.is_ok(),
        "the actual Logic canvas parent path must support bounded traversal: {canvas_access:?}"
    );
    let before = authority(app);
    let before_selection = app.project_controller.blueprint_selected_node();
    let request = selection_request(app, node);
    let operation = stage(app, request);
    assert_eq!(
        app.project_controller.blueprint_selected_node(),
        before_selection
    );
    frame(app);
    assert!(
        matches!(
            app.automation_editor_ui.pending.as_ref().unwrap().phase,
            Phase::Finished(_)
        ),
        "selection must settle after its normal frame render, without a second OS redraw"
    );
    assert_eq!(finish(app, &operation).unwrap()["status"], "selected");
    assert_eq!(app.project_controller.blueprint_selected_node(), Some(node));
    assert_eq!(authority(app), before);
}

#[test]
fn scene_logic_bridge_select_and_observe_use_bounded_formal_owner_canvas() {
    if isolated("scene_logic_bridge_select_and_observe_use_bounded_formal_owner_canvas") {
        return;
    }
    let (_directory, mut app, asset, node) =
        super::super::library_scene_animator_tests::fixture(false);
    frame(&mut app);
    app.automation = Some(Automation::start(Arc::new(|| {})).unwrap());
    let before = authority(&app);
    assert!(!app.blueprint_views.semantics_interaction_blocked(
        app.declarative.runtime().scene(),
        SemanticsLimits::default(),
    ));
    let geometry = app.blueprint_views.canvas_geometry().unwrap();
    assert!(
        app.declarative
            .runtime()
            .scene()
            .with_widget_bounded(
                geometry.widget,
                SemanticsLimits {
                    scanned_children: 0,
                    ..SemanticsLimits::default()
                },
                |_| (),
            )
            .is_err(),
        "Scene traversal must retain the original structural budget"
    );
    select(&mut app, node);
    let observation = observe(&mut app);
    assert_eq!(
        observation["context"]["asset"],
        serde_json::to_value(asset).unwrap()
    );
    assert_eq!(authority(&app), before);
    let context = edit_context_to_ui(app.project_controller.blueprint_edit_context().unwrap());
    let mut foreign = selection_request(&app, node);
    if let Request::EditorUiSelectNode { target, .. } = &mut foreign {
        use cell_id::{IdGeneratorExt, SystemIdGenerator};
        *target = blueprint_editor::node_semantic_ref(
            SystemIdGenerator.generate::<db::AssetId>().into_raw(),
            app.project_controller
                .blueprint_edit_context()
                .unwrap()
                .graph,
            node,
        );
    }
    assert_eq!(
        exchange(&mut app, foreign).unwrap_err().code,
        "invalid_target"
    );
    let started = exchange(
        &mut app,
        Request::View {
            intent: crate::automation::ViewIntent::SetMode {
                asset,
                mode: crate::automation::EditorMode::Design,
            },
        },
    )
    .unwrap();
    finish(&mut app, started["operation"].as_str().unwrap()).unwrap();
    frame(&mut app);
    assert!(
        app.editor_ui_scope(&context).is_err(),
        "leaving Logic retires Inspector access"
    );
    assert_eq!(authority(&app), before);
}

fn perform_request(
    observation: &serde_json::Value,
    target: WidgetId,
    action: EditorUiAction,
) -> Request {
    Request::EditorUiPerform {
        context: serde_json::from_value(observation["context"].clone()).unwrap(),
        expected_generation: observation["generation"].as_str().unwrap().into(),
        target,
        action,
    }
}
fn mode_choice(observation: &serde_json::Value) -> (WidgetId, String) {
    let option = observation["options"]
        .as_array()
        .unwrap()
        .iter()
        .find(|option| option["label"] == "捕获业务错误")
        .unwrap();
    (
        serde_json::from_value(option["owner"].clone()).unwrap(),
        option["key"].as_str().unwrap().into(),
    )
}
fn button(observation: &serde_json::Value, label: &str) -> WidgetId {
    let node = observation["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["label"] == label)
        .unwrap();
    serde_json::from_value(node["target"].clone()).unwrap()
}

#[test]
fn embedded_ui_inspector_uses_owning_authority_and_confirms_one_command() {
    if isolated("embedded_ui_inspector_uses_owning_authority_and_confirms_one_command") {
        return;
    }
    let (_directory, mut app, node) = fixture_call();
    select(&mut app, node);
    let before = authority(&app);
    let history = inspector_document_history(&app);
    let revision = app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document_revision;
    let observation = observe(&mut app);
    let (choice, key) = mode_choice(&observation);
    let operation = stage(
        &mut app,
        perform_request(&observation, choice, EditorUiAction::Focus),
    );
    frame(&mut app);
    assert_eq!(
        finish(&mut app, &operation).unwrap()["status"],
        "ui_consumed"
    );
    assert_eq!(authority(&app), before);
    let observation = observe(&mut app);
    let operation = stage(
        &mut app,
        perform_request(
            &observation,
            choice,
            EditorUiAction::SetValue { value: key },
        ),
    );
    frame(&mut app);
    finish(&mut app, &operation).unwrap();
    assert!(
        app.inspector_host
            .blueprint
            .has_unconfirmed_draft(app.declarative.runtime().scene())
    );
    assert_eq!(
        authority(&app),
        before,
        "UI Layout and attachment remain authoritatively unchanged during Draft"
    );
    let draft = observe(&mut app);
    let operation = stage(
        &mut app,
        perform_request(&draft, button(&draft, "取消"), EditorUiAction::Activate),
    );
    frame(&mut app);
    finish(&mut app, &operation).unwrap();
    assert_eq!(authority(&app), before);
    let observation = observe(&mut app);
    let (choice, key) = mode_choice(&observation);
    let operation = stage(
        &mut app,
        perform_request(
            &observation,
            choice,
            EditorUiAction::SetValue { value: key },
        ),
    );
    frame(&mut app);
    finish(&mut app, &operation).unwrap();
    let draft = observe(&mut app);
    let operation = stage(
        &mut app,
        perform_request(&draft, button(&draft, "确认模式"), EditorUiAction::Activate),
    );
    frame(&mut app);
    assert_eq!(
        finish(&mut app, &operation).unwrap()["author_acceptance"],
        "not_reported"
    );
    settle(&mut app, None);
    let after = app.project_controller.ui_snapshot().unwrap();
    assert_eq!(after.document_revision, revision + 1);
    let next = inspector_document_history(&app);
    assert_eq!(next.undo_len, history.undo_len + 1);
    let graph = app.project_controller.blueprint_snapshot().unwrap();
    let blueprint_editor::NodeProperty::LibraryCall(call) =
        &graph.document.node(node).unwrap().property
    else {
        panic!()
    };
    assert_eq!(
        call.error_mode,
        blueprint_editor::LibraryErrorMode::CaptureBusiness
    );
    assert_ne!(authority(&app), before);
    assert_eq!(
        finish(&mut app, &operation).unwrap()["status"],
        "ui_consumed"
    );
}
#[test]
fn embedded_ui_layout_and_selection_switch_retire_the_original_lease() {
    if isolated("embedded_ui_layout_and_selection_switch_retire_the_original_lease") {
        return;
    }
    let (_directory, mut app, node) = fixture_call();
    let initial_graph = app.project_controller.blueprint_graph_target().unwrap();
    let other_graph = super::super::graph_navigation_tests::create_empty_graph(&mut app);
    app.project_controller
        .select_blueprint_graph_target(initial_graph);
    app.refresh_scene_ui();
    settle(&mut app, None);
    let saved = app.project_controller.save_project();
    settle(&mut app, Some(saved));
    select(&mut app, node);
    let before = authority(&app);
    let old = observe(&mut app);
    let (choice, _) = mode_choice(&old);
    let queued = stage(
        &mut app,
        perform_request(&old, choice, EditorUiAction::Focus),
    );
    app.set_ui_author_surface(ui_editor_frontend::author_view::UiAuthorSurface::Layout)
        .unwrap();
    settle(&mut app, None);
    assert!(
        finish(&mut app, &queued).is_err(),
        "a staged old Logic action must fail at consumption after Layout switch"
    );
    assert!(app.editor_ui_view_origin().is_err());
    assert!(
        app.editor_ui_readback(old["generation"].as_str().unwrap())
            .is_err()
    );
    let started = exchange(
        &mut app,
        perform_request(&old, choice, EditorUiAction::Focus),
    );
    if let Ok(value) = started {
        assert!(finish(&mut app, value["operation"].as_str().unwrap()).is_err());
    }
    assert_eq!(authority(&app), before);
    app.set_ui_author_surface(ui_editor_frontend::author_view::UiAuthorSurface::Logic)
        .unwrap();
    settle(&mut app, None);
    select(&mut app, node);
    let old = observe(&mut app);
    let (choice, _) = mode_choice(&old);
    let outcome = app.project_controller.blueprint_select_node(None);
    settle(&mut app, Some(outcome));
    assert!(
        app.editor_ui_readback(old["generation"].as_str().unwrap())
            .is_err()
    );
    let started = exchange(
        &mut app,
        perform_request(&old, choice, EditorUiAction::Focus),
    );
    if let Ok(value) = started {
        assert!(finish(&mut app, value["operation"].as_str().unwrap()).is_err());
    }
    assert_eq!(authority(&app), before);
    select(&mut app, node);
    let old = observe(&mut app);
    let (choice, _) = mode_choice(&old);
    assert!(
        app.project_controller
            .select_blueprint_graph_target(other_graph)
    );
    app.refresh_scene_ui();
    settle(&mut app, None);
    assert!(
        app.editor_ui_readback(old["generation"].as_str().unwrap())
            .is_err()
    );
    let started = exchange(
        &mut app,
        perform_request(&old, choice, EditorUiAction::Focus),
    );
    if let Ok(value) = started {
        assert!(finish(&mut app, value["operation"].as_str().unwrap()).is_err());
    }
    assert_eq!(
        authority(&app),
        before,
        "graph navigation cannot change the owning UI document"
    );
}

fn fixture_bound_call() -> (
    tempfile::TempDir,
    CellEditor,
    blueprint_editor::NodeId,
    blueprint_editor::BindingId,
) {
    let (directory, mut app, _) = fixture_call();
    let outcome = app.project_controller.ui_create_widget("Slider", None);
    settle(&mut app, Some(outcome));
    let snapshot = app.project_controller.ui_snapshot().unwrap();
    let widget = snapshot
        .document
        .as_ref()
        .unwrap()
        .nodes
        .values()
        .find(|n| n.tag == "Slider")
        .unwrap()
        .id;
    let context = app.project_controller.blueprint_edit_context().unwrap();
    let outcome = app.project_controller.apply_behavior_author_request(
        context,
        cell_semantics::SemanticActionRequest {
            request_id: cell_id::IdGeneratorExt::generate(&mut cell_id::SystemIdGenerator),
            target: blueprint_editor::graph_semantic_ref(context.asset.into_raw(), context.graph),
            operation: "behavior.local_reference_create".parse().unwrap(),
            arguments: std::collections::BTreeMap::from([
                (
                    "behavior.name".parse().unwrap(),
                    cell_semantics::SemanticValue::Text("验收 Slider".into()),
                ),
                (
                    "behavior.target".parse().unwrap(),
                    cell_semantics::SemanticValue::Reference(Box::new(ui_editor::widget_ref(
                        context.asset,
                        widget,
                    ))),
                ),
                (
                    "blueprint.position_x".parse().unwrap(),
                    cell_semantics::SemanticValue::Number(10.),
                ),
                (
                    "blueprint.position_y".parse().unwrap(),
                    cell_semantics::SemanticValue::Number(20.),
                ),
            ]),
            expected_revision: Some(context.document_revision),
            dry_run: false,
        },
        "添加局部目标引用",
    );
    settle(&mut app, Some(outcome));
    let entry = crate::builtin_function_libraries::catalog()
        .iter()
        .find(|entry| {
            entry.library.id == "org.cell.ui_value"
                && entry.reference.identity.function_id == "read_number"
        })
        .unwrap()
        .clone();
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(BlueprintEditAction {
        context,
        kind: BlueprintEditKind::CreateLibraryCall {
            entry,
            position: Vec2::new(200., 150.),
        },
    });
    settle(&mut app, None);
    let node=app.project_controller.blueprint_snapshot().unwrap().document.nodes.iter().find(|node|matches!(&node.property,blueprint_editor::NodeProperty::LibraryCall(call) if call.function_id=="read_number")).unwrap().id;
    let outcome = app.project_controller.blueprint_select_node(None);
    settle(&mut app, Some(outcome));
    let saved = app.project_controller.save_project();
    settle(&mut app, Some(saved));
    select(&mut app, node);
    let binding = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .author_definition
        .as_ref()
        .unwrap()
        .bindings
        .iter()
        .find(|binding| binding.name == "验收 Slider")
        .unwrap()
        .id;
    (directory, app, node, binding)
}

#[test]
fn embedded_ui_bound_library_selector_consumes_real_select_and_one_command() {
    if isolated("embedded_ui_bound_library_selector_consumes_real_select_and_one_command") {
        return;
    }
    let (_directory, mut app, node, _) = fixture_bound_call();
    let context = app.project_controller.blueprint_edit_context().unwrap();
    let before_author = super::super::ui_behavior_tests::author(&app, context.asset);
    let before = ui_editor::UiProjectAdapter::new()
        .decode_layout(&before_author.document.bytes)
        .unwrap();
    let before_revision = before_author.document.revision;
    let before_cursor = app
        .project_controller
        .automation_session()
        .unwrap()
        .author_cursor()
        .unwrap()
        .unwrap();
    let before_history = inspector_document_history(&app);
    let observation = observe(&mut app);
    let option = observation["options"]
        .as_array()
        .unwrap()
        .iter()
        .find(|option| {
            option["label"]
                .as_str()
                .is_some_and(|label| label == "验收 Slider")
        })
        .unwrap();
    let target: WidgetId = serde_json::from_value(option["owner"].clone()).unwrap();
    let key = option["key"].as_str().unwrap().to_owned();
    assert_eq!(
        option["selected"], false,
        "the fixture must request an actual binding change: {option}"
    );
    assert!(key.starts_with("declaration/"));
    assert!(observation["nodes"].as_array().unwrap().iter().any(|node| {
        node["target"] == option["owner"]
            && node["role"] == "ComboBox"
            && node["actions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|action| action == "set_value")
    }));
    let operation = stage(
        &mut app,
        perform_request(
            &observation,
            target,
            EditorUiAction::SetValue { value: key },
        ),
    );
    assert_eq!(
        super::super::ui_behavior_tests::author(&app, context.asset),
        before_author
    );
    frame(&mut app);
    assert_eq!(
        finish(&mut app, &operation).unwrap()["status"],
        "ui_consumed"
    );
    settle(&mut app, None);
    let after_author = super::super::ui_behavior_tests::author(&app, context.asset);
    let after = ui_editor::UiProjectAdapter::new()
        .decode_layout(&after_author.document.bytes)
        .unwrap();
    assert_eq!(after_author.document.revision, before_revision + 1);
    assert!(after_author.document.dirty);
    assert_eq!(
        app.project_controller
            .blueprint_edit_context()
            .unwrap()
            .document_revision,
        after_author.document.revision
    );
    let after_cursor = app
        .project_controller
        .automation_session()
        .unwrap()
        .author_cursor()
        .unwrap()
        .unwrap();
    assert_eq!(after_cursor.session, before_cursor.session);
    assert_eq!(after_cursor.seq, before_cursor.seq + 1);
    let history = inspector_document_history(&app);
    assert_eq!(history.undo_len, before_history.undo_len + 1);
    let mut expected = before.clone();
    let binding = before
        .attachment
        .as_ref()
        .unwrap()
        .inline_definition()
        .unwrap()
        .bindings
        .iter()
        .find(|b| b.name == "验收 Slider")
        .unwrap()
        .id;
    let definition = expected
        .attachment
        .as_mut()
        .unwrap()
        .inline_definition_mut()
        .unwrap();
    let blueprint_editor::GraphTarget::Definition { graph, .. } = context.graph;
    let call = definition
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data
        .nodes
        .iter_mut()
        .find(|n| n.id == node)
        .unwrap();
    let blueprint_editor::NodeProperty::LibraryCall(call) = &mut call.property else {
        panic!()
    };
    call.context_target = Some(
        serde_json::from_value(serde_json::json!({
            "kind":"binding", "binding":binding,
        }))
        .unwrap(),
    );
    assert_eq!(
        &after, &expected,
        "the exact owning UI body differs only at this declared context target; layout, slot, graph topology and pins survive"
    );
    assert!(
        app.editor_ui_readback(observation["generation"].as_str().unwrap())
            .is_err()
    );
    // The Layout cache may lag while Logic is active. Crossing the real author
    // surface must refresh it from the same Session before it can be edited.
    let logic_observation = observe(&mut app);
    app.set_ui_author_surface(ui_editor_frontend::author_view::UiAuthorSurface::Layout)
        .unwrap();
    settle(&mut app, None);
    let layout = app.project_controller.ui_snapshot().unwrap();
    assert_eq!(
        layout.document_revision, after_author.document.revision,
        "the newly active Layout source must be current"
    );
    assert_eq!(
        layout.document.as_ref().unwrap(),
        &expected,
        "Layout may not reactivate the stale pre-binding author body"
    );
    assert_eq!(
        super::super::ui_behavior_tests::author(&app, context.asset),
        after_author
    );
    assert!(
        app.editor_ui_readback(logic_observation["generation"].as_str().unwrap())
            .is_err()
    );
}

#[test]
fn embedded_ui_pending_blueprint_command_finishes_into_current_layout() {
    if isolated("embedded_ui_pending_blueprint_command_finishes_into_current_layout") {
        return;
    }
    let (_directory, mut app, node, binding) = fixture_bound_call();
    let context = app.project_controller.blueprint_edit_context().unwrap();
    let before = authority(&app);
    let old = observe(&mut app);
    // Keep the original command in flight until the destination view is active.
    let release = app.project_controller.pause_writer_for_test();
    app.apply_blueprint_action(BlueprintEditAction {
        context,
        kind: BlueprintEditKind::SetProperty {
            node,
            name: "blueprint.library_context".into(),
            value: blueprint_editor::function_library::context_value(binding),
        },
    });
    assert!(
        app.project_controller.has_pending_author_operation(),
        "the original formal command must still be pending at surface transition"
    );
    app.set_ui_author_surface(ui_editor_frontend::author_view::UiAuthorSurface::Layout)
        .unwrap();
    assert_eq!(authority(&app), before);
    release.send(()).unwrap();
    settle(&mut app, None);
    let after = authority(&app);
    assert_eq!(after.0.document.revision, before.0.document.revision + 1);
    assert_eq!(after.1.undo_len, before.1.undo_len + 1);
    assert_eq!(after.2.unwrap().session, before.2.unwrap().session);
    assert_eq!(after.2.unwrap().seq, before.2.unwrap().seq + 1);
    let canonical = ui_editor::UiProjectAdapter::new()
        .decode_layout(&after.0.document.bytes)
        .unwrap();
    let mut expected = ui_editor::UiProjectAdapter::new()
        .decode_layout(&before.0.document.bytes)
        .unwrap();
    let blueprint_editor::GraphTarget::Definition { graph, .. } = context.graph;
    let call = expected
        .attachment
        .as_mut()
        .unwrap()
        .inline_definition_mut()
        .unwrap()
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data
        .nodes
        .iter_mut()
        .find(|n| n.id == node)
        .unwrap();
    let blueprint_editor::NodeProperty::LibraryCall(call) = &mut call.property else {
        panic!()
    };
    call.context_target = Some(
        serde_json::from_value(serde_json::json!({"kind":"binding","binding":binding})).unwrap(),
    );
    assert_eq!(
        canonical, expected,
        "the accepted late command must preserve the complete owning UI body"
    );
    let layout = app.project_controller.ui_snapshot().unwrap();
    assert_eq!(layout.document_revision, after.0.document.revision);
    assert_eq!(layout.document.as_ref().unwrap(), &canonical);
    assert!(
        app.editor_ui_readback(old["generation"].as_str().unwrap())
            .is_err()
    );
}
