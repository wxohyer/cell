//! 独立普通项目验收：只走默认 Provider、正式作品命令及全新 Session。
use super::*;
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
use blueprint_editor::NodeTemplate;
use math::Vec2;
use std::time::Instant;

fn settle(controller: &mut ProjectController, initial: ProjectControllerOutcome) {
    assert!(initial.error_code.is_none(), "{initial:?}");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(outcome) = controller.poll_async() {
            let retrying_cursor_read = matches!(
                outcome.error_code,
                Some(ProjectControllerErrorCode::Session(
                    ProjectSessionErrorCode::Busy
                ))
            ) && !outcome.discard_submitted_edit
                && outcome
                    .status
                    .starts_with("project session edit cursor failed")
                && controller.has_pending_author_operation();
            assert!(
                outcome.error_code.is_none() || retrying_cursor_read,
                "{outcome:?}"
            );
        }
        if !controller.has_pending_operation()
            && !controller.has_pending_publication()
            && (controller.active_document().is_none() || controller.blueprint_snapshot().is_some())
        {
            return;
        }
        assert!(Instant::now() < deadline, "property v4 settle timed out");
        std::thread::yield_now();
    }
}

fn fixture() -> (tempfile::TempDir, ProjectController, AssetId) {
    let temporary = tempfile::Builder::new()
        .prefix("reference-property-v4-")
        .tempdir()
        .unwrap();
    let mut controller = ProjectController::new();
    controller.set_product_user_state_provider_for_test(temporary.path().join("user-state"));
    let initial = controller.create_project(ProjectSelection::NativePath(
        temporary
            .path()
            .join("Node.cell")
            .to_string_lossy()
            .into_owned(),
    ));
    settle(&mut controller, initial);
    assert!(
        temporary
            .path()
            .join("Node.cell")
            .join(cell_project::publication::PROJECT_HEAD_PATH)
            .exists(),
        "fixture must use reference publication"
    );
    let initial = controller.create_asset(None, ProjectAssetTemplate::Blueprint);
    settle(&mut controller, initial);
    let asset = controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .find(|(_, _, kind)| *kind == EditorKind::Blueprint)
        .unwrap()
        .0;
    let initial = controller.open_document(controller.current_project_id().unwrap(), asset);
    settle(&mut controller, initial);
    assert!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .edit_cursor
            .is_some()
    );
    (temporary, controller, asset)
}

fn edit(controller: &mut ProjectController, kind: BlueprintEditKind) {
    let context = controller.blueprint_edit_context().unwrap();
    let initial = controller.apply_blueprint_edit(BlueprintEditAction { context, kind });
    settle(controller, initial);
}

fn graph(controller: &ProjectController) -> serde_json::Value {
    serde_json::to_value(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .to_graph_data()
            .unwrap(),
    )
    .unwrap()
}
fn create(
    controller: &mut ProjectController,
    template: NodeTemplate,
) -> blueprint_editor::BlueprintNode {
    let before: Vec<_> = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|n| n.id)
        .collect();
    edit(
        controller,
        BlueprintEditKind::Create {
            template,
            position: Vec2::new(300., 200.),
        },
    );
    controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|n| !before.contains(&n.id))
        .unwrap()
        .clone()
}
fn property(
    node: blueprint_editor::NodeId,
    name: &str,
    value: cell_semantics::SemanticValue,
) -> BlueprintEditKind {
    BlueprintEditKind::SetProperty {
        node,
        name: name.into(),
        value,
    }
}
fn rejected(controller: &mut ProjectController, action: BlueprintEditAction) {
    let before = graph(controller);
    let snapshot = controller.blueprint_snapshot().unwrap().clone();
    let initial = controller.apply_blueprint_edit(action);
    let mut denied = initial.error_code.is_some();
    let deadline = Instant::now() + Duration::from_secs(30);
    while controller.has_pending_operation() {
        if let Some(outcome) = controller.poll_async() {
            denied |= outcome.error_code.is_some();
        }
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert!(denied, "invalid property must return definite denial");
    assert_eq!(graph(controller), before);
    let after = controller.blueprint_snapshot().unwrap();
    assert_eq!(after.edit_cursor, snapshot.edit_cursor);
    assert_eq!(after.document_revision, snapshot.document_revision);
    assert_eq!(after.dirty, snapshot.dirty);
}
#[test]
fn reference_property_v4_constants_parameters_rejections_history_save_cold_identity() {
    use cell_semantics::SemanticValue::{Integer, Number, Text};
    let (temporary, mut controller, asset) = fixture();
    let project = controller.current_project_id().unwrap();
    let float = create(&mut controller, NodeTemplate::Float);
    let format = create(&mut controller, NodeTemplate::FormatText);
    let before = graph(&controller);
    let stale = controller.blueprint_edit_context().unwrap();
    let seq = controller
        .blueprint_snapshot()
        .unwrap()
        .edit_cursor
        .unwrap()
        .seq;
    edit(
        &mut controller,
        property(float.id, "blueprint.value", Number(12.5)),
    );
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(float.id)
            .unwrap()
            .property
            .display_value(),
        "12.5"
    );
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .edit_cursor
            .unwrap()
            .seq,
        seq + 1
    );
    let successful = graph(&controller);
    let stable = controller.blueprint_snapshot().unwrap().clone();
    edit(
        &mut controller,
        property(float.id, "blueprint.value", Number(12.5)),
    );
    assert_eq!(graph(&controller), successful);
    assert_eq!(
        controller.blueprint_snapshot().unwrap().edit_cursor,
        stable.edit_cursor,
        "equivalent accepted value is zero transaction"
    );
    assert_eq!(
        controller.blueprint_snapshot().unwrap().document_revision,
        stable.document_revision
    );

    for kind in [
        property(float.id, "blueprint.value", Text("wrong".into())),
        property(format.id, "blueprint.arguments", Number(1.5)),
        property(format.id, "blueprint.arguments", Integer(9)),
    ] {
        let context = controller.blueprint_edit_context().unwrap();
        rejected(&mut controller, BlueprintEditAction { context, kind });
    }
    rejected(
        &mut controller,
        BlueprintEditAction {
            context: stale,
            kind: property(float.id, "blueprint.value", Number(99.)),
        },
    );
    assert_eq!(graph(&controller), successful);
    let outcome = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
    settle(&mut controller, outcome);
    assert_eq!(graph(&controller), before);
    let outcome = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Redo);
    settle(&mut controller, outcome);
    assert_eq!(graph(&controller), successful);
    edit(
        &mut controller,
        property(format.id, "blueprint.arguments", Integer(3)),
    );
    let expanded = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .node(format.id)
        .unwrap()
        .clone();
    assert_eq!(expanded.format_text_arguments, 3);
    assert_eq!(expanded.pin_id(0), format.pin_id(0));
    let outcome = controller.save_project();
    settle(&mut controller, outcome);
    let saved = graph(&controller);
    let outcome = controller.close_project();
    settle(&mut controller, outcome);
    drop(controller);
    let mut cold = ProjectController::new();
    cold.set_product_user_state_provider_for_test(temporary.path().join("cold-user-state"));
    let outcome = cold.open_project(ProjectSelection::NativePath(
        temporary
            .path()
            .join("Node.cell")
            .to_string_lossy()
            .into_owned(),
    ));
    settle(&mut cold, outcome);
    let outcome = cold.open_document(project, asset);
    settle(&mut cold, outcome);
    assert_eq!(graph(&cold), saved);
    assert!(!cold.blueprint_snapshot().unwrap().dirty);
    assert_eq!(
        cold.blueprint_snapshot()
            .unwrap()
            .document
            .node(float.id)
            .unwrap()
            .pin_id(0),
        float.pin_id(0)
    );
    assert_eq!(
        cold.blueprint_snapshot()
            .unwrap()
            .document
            .node(format.id)
            .unwrap()
            .pin_id(0),
        expanded.pin_id(0)
    );
    edit(
        &mut cold,
        property(float.id, "blueprint.value", Number(-8.25)),
    );
    assert_eq!(
        cold.blueprint_snapshot()
            .unwrap()
            .document
            .node(float.id)
            .unwrap()
            .property
            .display_value(),
        "-8.25"
    );
    let outcome = cold.save_project();
    settle(&mut cold, outcome);
    let readonly_expected = graph(&cold);
    let outcome = cold.close_project();
    settle(&mut cold, outcome);
    drop(cold);
    let mut reader = ProjectController::new();
    reader.set_product_user_state_provider_for_test(temporary.path().join("reader-user-state"));
    let outcome = reader.open_project_path_with_access(
        &temporary.path().join("Node.cell"),
        "只读打开",
        ProjectAccessMode::ReadOnly,
    );
    settle(&mut reader, outcome);
    let outcome = reader.open_document(project, asset);
    settle(&mut reader, outcome);
    let context = reader.blueprint_edit_context().unwrap();
    rejected(
        &mut reader,
        BlueprintEditAction {
            context,
            kind: property(float.id, "blueprint.value", Number(999.)),
        },
    );
    assert_eq!(graph(&reader), readonly_expected);
}

#[test]
fn reference_property_v4_format_arguments_topology_preserves_survivors_and_history() {
    use cell_semantics::SemanticValue::Integer;
    let (_temporary, mut controller, _) = fixture();
    let text = create(&mut controller, NodeTemplate::String);
    let format = create(&mut controller, NodeTemplate::FormatText);
    edit(
        &mut controller,
        BlueprintEditKind::Connect {
            from_node: text.id,
            from_pin: text.pin_id(0).unwrap(),
            to_node: format.id,
            to_pin: format.pin_id(1).unwrap(),
        },
    );
    let one = graph(&controller);
    edit(
        &mut controller,
        property(format.id, "blueprint.arguments", Integer(3)),
    );
    let expanded = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .node(format.id)
        .unwrap()
        .clone();
    assert_eq!(expanded.pin_id(0), format.pin_id(0));
    assert_eq!(expanded.pin_id(1), format.pin_id(1));
    assert_eq!(expanded.pin_id(4), format.pin_id(2));
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .connections
            .len(),
        1
    );
    edit(
        &mut controller,
        BlueprintEditKind::Connect {
            from_node: text.id,
            from_pin: text.pin_id(0).unwrap(),
            to_node: format.id,
            to_pin: expanded.pin_id(3).unwrap(),
        },
    );
    let connected = graph(&controller);
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .connections
            .len(),
        2
    );
    edit(
        &mut controller,
        property(format.id, "blueprint.arguments", Integer(1)),
    );
    let contracted = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .node(format.id)
        .unwrap();
    assert_eq!(contracted.pin_id(0), format.pin_id(0));
    assert_eq!(contracted.pin_id(1), format.pin_id(1));
    assert_eq!(contracted.pin_id(2), format.pin_id(2));
    assert_eq!(
        graph(&controller),
        one,
        "removed argument edge alone is cleaned with contraction"
    );
    let outcome = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
    settle(&mut controller, outcome);
    assert_eq!(
        graph(&controller),
        connected,
        "undo restores removed pins and exact edge identities"
    );
    let outcome = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Redo);
    settle(&mut controller, outcome);
    assert_eq!(graph(&controller), one);
}

#[test]
fn reference_property_v4_comparison_uses_typed_reducer_and_survives_cold_reopen() {
    let (temporary, mut controller, asset) = fixture();
    let project = controller.current_project_id().unwrap();
    let node = create(&mut controller, NodeTemplate::Compare);
    let initial = graph(&controller);
    edit(
        &mut controller,
        property(
            node.id,
            "blueprint.comparison",
            cell_semantics::SemanticValue::Text("greater_equal".into()),
        ),
    );
    assert!(matches!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node.id)
            .unwrap()
            .property,
        blueprint_editor::NodeProperty::Comparison(blueprint_editor::CompareMode::GreaterEqual)
    ));
    let changed = graph(&controller);
    let outcome = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
    settle(&mut controller, outcome);
    assert_eq!(graph(&controller), initial);
    let outcome = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Redo);
    settle(&mut controller, outcome);
    assert_eq!(graph(&controller), changed);
    let outcome = controller.save_project();
    settle(&mut controller, outcome);
    let outcome = controller.close_project();
    settle(&mut controller, outcome);
    drop(controller);
    let mut cold = ProjectController::new();
    cold.set_product_user_state_provider_for_test(temporary.path().join("typed-cold-state"));
    let outcome = cold.open_project(ProjectSelection::NativePath(
        temporary
            .path()
            .join("Node.cell")
            .to_string_lossy()
            .into_owned(),
    ));
    settle(&mut cold, outcome);
    let outcome = cold.open_document(project, asset);
    settle(&mut cold, outcome);
    assert_eq!(graph(&cold), changed);
    let context = cold.blueprint_edit_context().unwrap();
    rejected(
        &mut cold,
        BlueprintEditAction {
            context,
            kind: property(
                node.id,
                "blueprint.comparison",
                cell_semantics::SemanticValue::Text("invalid".into()),
            ),
        },
    );
}
