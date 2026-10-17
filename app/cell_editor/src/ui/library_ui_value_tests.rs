//! Actual Project author commands, the production SDK/Runtime UI adapter, and
//! current UI events. No custom Host proof or substituted output is involved.
use super::blueprint_tests::{open, settle};
use super::ui_behavior_tests as ui_test;
use super::*;
use crate::automation::{RuntimeIntent, RuntimeUiAction, RuntimeUiScalar};
use crate::blueprint_actions::BlueprintEditKind;
use blueprint_editor::{NodeId, NodeTemplate};
use cell_blueprint_function::{CallablePortRole, derive_port_id};
use cell_semantics::SemanticValue;
use ui_editor_frontend::author_view::UiAuthorSurface;

fn create_call(app: &mut CellEditor, id: &str, binding: blueprint_editor::BindingId) -> NodeId {
    create_bound_call(app, "org.cell.ui_value", id, binding)
}
pub(super) fn create_bound_call(
    app: &mut CellEditor,
    library: &str,
    id: &str,
    binding: blueprint_editor::BindingId,
) -> NodeId {
    let entry = crate::builtin_function_libraries::catalog()
        .iter()
        .find(|entry| entry.library.id == library && entry.reference.identity.function_id == id)
        .unwrap()
        .clone();
    let before = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|node| node.id)
        .collect::<Vec<_>>();
    ui_test::edit(
        app,
        BlueprintEditKind::CreateLibraryCall {
            entry,
            position: Vec2::new(300., 150.),
        },
    );
    let node = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|node| !before.contains(&node.id))
        .unwrap()
        .id;
    ui_test::edit(
        app,
        BlueprintEditKind::SetProperty {
            node,
            name: "blueprint.library_context".into(),
            value: blueprint_editor::function_library::context_value(binding),
        },
    );
    node
}
pub(super) fn create_print(app: &mut CellEditor) -> NodeId {
    let old = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|n| n.id)
        .collect::<Vec<_>>();
    ui_test::edit(
        app,
        BlueprintEditKind::Create {
            template: NodeTemplate::PrintString,
            position: Vec2::new(650., 150.),
        },
    );
    app.project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|n| !old.contains(&n.id))
        .unwrap()
        .id
}
pub(super) fn pin(app: &CellEditor, node: NodeId, key: &str) -> blueprint_editor::BlueprintPinId {
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    let node = snapshot.document.node(node).unwrap();
    (0..node.pin_count())
        .find(|i| node.pin(*i).is_some_and(|p| p.id == key))
        .and_then(|i| node.pin_id(i))
        .unwrap_or_else(|| panic!("missing {key}"))
}
pub(super) fn connect(app: &mut CellEditor, from: NodeId, out: &str, to: NodeId, input: &str) {
    let from_pin = pin(app, from, out);
    let to_pin = pin(app, to, input);
    ui_test::edit(
        app,
        BlueprintEditKind::Connect {
            from_node: from,
            from_pin,
            to_node: to,
            to_pin,
        },
    );
}
fn values(app: &CellEditor, sliders: &[ui_editor::UiNodeId]) -> Vec<f64> {
    let shared = app.application_run_ui.shared.borrow();
    let live = shared.as_ref().unwrap();
    let owner = live.run.root_owner();
    sliders
        .iter()
        .map(|node| live.host.driver(owner).unwrap().get_number(*node).unwrap())
        .collect()
}
fn fixture() -> (
    tempfile::TempDir,
    CellEditor,
    db::AssetId,
    Vec<ui_editor::UiNodeId>,
) {
    let (temporary, app, asset, sliders, _, _) = fixture_with_pending_sum(false);
    (temporary, app, asset, sliders)
}
fn fixture_with_pending_sum(
    sum: bool,
) -> (
    tempfile::TempDir,
    CellEditor,
    db::AssetId,
    Vec<ui_editor::UiNodeId>,
    NodeId,
    NodeId,
) {
    let (temporary, mut app, asset) = ui_test::empty_ui();
    app.project_controller
        .hold_background_publication_for_test(true);
    for tag in ["Button", "Slider", "Slider"] {
        let outcome = app.project_controller.ui_create_widget(tag, None);
        settle(&mut app, Some(outcome));
    }
    ui_test::place_widget(&mut app, "Button", 20.);
    ui_test::place_widget(&mut app, "Slider", 100.);
    let sliders = app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .nodes
        .values()
        .filter(|node| node.tag == "Slider")
        .map(|node| node.id)
        .collect::<Vec<_>>();
    assert_eq!(sliders.len(), 2);
    let second = sliders[1];
    let mut slot = *app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .layout(second)
        .unwrap();
    let ui_editor::layout_document::StoredSlot::Overlay { item, .. } = &mut slot else {
        panic!("Overlay fixture")
    };
    item.margin[0] = 20.;
    item.margin[1] = 200.;
    let outcome = app.project_controller.ui_set_layouts(vec![(second, slot)]);
    settle(&mut app, Some(outcome));
    let click = ui_test::ensure_event(&mut app, asset, "Button", "ui.activate");
    let changed = ui_test::ensure_event(&mut app, asset, "Slider", "ui.value_changed");
    let doc = app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap();
    let attachment = doc.attachment.as_ref().unwrap();
    let binding = *attachment
        .slot
        .targets
        .iter()
        .find(|(_, target)| target.node() == sliders[0])
        .unwrap()
        .0;
    app.set_ui_author_surface(UiAuthorSurface::Logic).unwrap();
    settle(&mut app, None);
    let write = create_call(&mut app, "write_number", binding);
    let read = create_call(&mut app, "read_number", binding);
    let entry = crate::builtin_function_libraries::ui_value::registered();
    let namespace = entry.spec().namespace;
    let input =
        derive_port_id(namespace, "write_number", CallablePortRole::Input, "value").unwrap();
    ui_test::edit(
        &mut app,
        BlueprintEditKind::SetProperty {
            node: write,
            name: "blueprint.library_input".into(),
            value: blueprint_editor::function_library::override_value(
                input,
                SemanticValue::Number(0.75),
            ),
        },
    );
    let output = derive_port_id(namespace, "read_number", CallablePortRole::Output, "value")
        .unwrap()
        .to_string();
    let print = create_print(&mut app);
    connect(&mut app, click, "then", write, "exec");
    connect(&mut app, write, "then", print, "exec");
    connect(&mut app, read, &output, print, "value");
    let print = create_print(&mut app);
    connect(&mut app, changed, "then", print, "exec");
    if sum {
        let before = app
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .nodes
            .iter()
            .map(|n| n.id)
            .collect::<Vec<_>>();
        ui_test::edit(
            &mut app,
            BlueprintEditKind::Create {
                template: NodeTemplate::Add,
                position: Vec2::new(500., 300.),
            },
        );
        let add = app
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .nodes
            .iter()
            .find(|n| !before.contains(&n.id))
            .unwrap()
            .id;
        connect(&mut app, read, &output, add, "a");
        connect(&mut app, read, &output, add, "b");
        connect(&mut app, add, "result", print, "value");
    } else {
        connect(&mut app, read, &output, print, "value");
    }
    (temporary, app, asset, sliders, read, print)
}

#[test]
fn real_ui_bound_library_reads_writes_only_bound_slider_and_revoke_keeps_complete_author() {
    let (_temporary, mut app, asset, sliders) = fixture();
    let before = ui_test::author(&app, asset);
    let session = app.project_controller.application_run_source().unwrap().0;
    let history = session.history_state().unwrap();
    let cursor = session.author_cursor().unwrap();
    ui_test::start_current_ui(&mut app);
    let initial = values(&app, &sliders);
    let (run, _) = ui_test::identity(&app);
    ui_test::perform(
        &mut app,
        "Slider",
        RuntimeUiAction::SetValue {
            value: RuntimeUiScalar::Number(0.25),
        },
    );
    assert_eq!(ui_test::print_texts(&app), ["0.25"]);
    ui_test::perform(&mut app, "Button", RuntimeUiAction::Activate);
    assert_eq!(ui_test::print_texts(&app), ["0.25", "0.75"]);
    assert_eq!(
        values(&app, &sliders),
        [0.75, initial[1]],
        "SDK write must use exact BindingId, not the other numeric widget"
    );
    assert_eq!(ui_test::author(&app, asset), before);
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(session.author_cursor().unwrap(), cursor);
    let generation = app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .host
        .ui_value_snapshot(run, cell_runtime::RunState::Running)
        .unwrap()
        .generation;
    app.automation_runtime_intent(
        "revoke original bound UI grant".into(),
        RuntimeIntent::RevokeUiValue {
            run,
            expected_grant_generation: generation,
        },
    )
    .unwrap();
    ui_test::perform(&mut app, "Button", RuntimeUiAction::Activate);
    let shared = app.application_run_ui.shared.borrow();
    let live = shared.as_ref().unwrap();
    let observation = live.run.observe();
    assert!(
        observation
            .diagnostics
            .iter()
            .any(|error| error.message.contains("cell.builtin.ui_value_revoked"))
    );
    drop(shared);
    assert_eq!(values(&app, &sliders), [0.75, initial[1]]);
    assert_eq!(ui_test::print_texts(&app), ["0.25", "0.75"]);
    assert_eq!(ui_test::author(&app, asset), before);
    app.stop_application_run();
    ui_test::frame(&mut app);
    assert_eq!(ui_test::author(&app, asset), before);
    ui_test::start_current_ui(&mut app);
    let (next, _) = ui_test::identity(&app);
    assert_ne!(next, run);
    assert!(
        app.automation_runtime_intent(
            "late original grant must not retarget".into(),
            RuntimeIntent::RevokeUiValue {
                run,
                expected_grant_generation: generation
            }
        )
        .is_err()
    );
    let fresh = app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .host
        .ui_value_snapshot(next, cell_runtime::RunState::Running)
        .unwrap();
    assert_eq!(fresh.generation, 1);
    assert!(fresh.enabled);
    ui_test::perform(&mut app, "Button", RuntimeUiAction::Activate);
    assert_eq!(values(&app, &sliders)[0], 0.75);
    assert_eq!(ui_test::author(&app, asset), before);
}

#[test]
fn saved_bound_ui_reopens_in_a_new_editor_session_with_same_binding_and_no_runtime_grant() {
    let (temporary, mut app, asset, _) = fixture();
    let outcome = app.project_controller.save_project();
    settle(&mut app, Some(outcome));
    let saved = ui_test::author(&app, asset);
    assert!(!saved.document.dirty);
    drop(app);
    let mut reopened = CellEditor::new_with_platform(PlatformCapabilities::for_platform(
        eui_winit::PlatformKind::Windows,
    ));
    reopened
        .project_controller
        .set_user_state_root_for_test(temporary.path().join("reopen-user"));
    let outcome =
        reopened
            .project_controller
            .open_project(crate::command::ProjectSelection::NativePath(
                temporary
                    .path()
                    .join("behavior-test.cell")
                    .to_string_lossy()
                    .into_owned(),
            ));
    settle(&mut reopened, Some(outcome));
    open(&mut reopened, asset);
    assert!(reopened.application_run_ui.shared.borrow().is_none());
    assert_eq!(ui_test::author(&reopened, asset), saved);
    ui_test::start_current_ui(&mut reopened);
    ui_test::perform(&mut reopened, "Button", RuntimeUiAction::Activate);
    assert_eq!(ui_test::print_texts(&reopened), ["0.75"]);
    assert_eq!(ui_test::author(&reopened, asset), saved);
}

#[path = "library_ui_value_tests/query_revoke.rs"]
mod query_revoke;
