//! Current-format GUI confirmation projects author text without starting/remounting a run.
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
use crate::ui::blueprint_property_v4_tests::{
    assert_canvas_label, buffer, confirm, draft, text_control,
};
use crate::ui::blueprint_tests::{fixture, settle};
use crate::ui::*;
use blueprint_editor::{NodeId, NodeProperty, NodeTemplate};
use cell_semantics::SemanticValue;

fn edit(app: &mut CellEditor, kind: BlueprintEditKind) {
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(BlueprintEditAction { context, kind });
    settle(app, None);
}

fn setup(app: &mut CellEditor) -> (NodeId, NodeId) {
    let before = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|n| n.id)
        .collect::<Vec<_>>();
    let begin = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .author_definition
        .as_ref()
        .unwrap()
        .handlers
        .iter()
        .find(|h| h.host_event == "blueprint.ready")
        .unwrap()
        .entry;
    edit(
        app,
        BlueprintEditKind::Create {
            template: NodeTemplate::PrintString,
            position: Vec2::new(320., 100.),
        },
    );
    let graph = &app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document;
    let print = graph
        .nodes
        .iter()
        .find(|n| !before.contains(&n.id))
        .unwrap()
        .id;
    let from_pin = graph.node(begin).unwrap().pin_id(0).unwrap();
    let to_pin = graph.node(print).unwrap().pin_id(0).unwrap();
    edit(
        app,
        BlueprintEditKind::Connect {
            from_node: begin,
            from_pin,
            to_node: print,
            to_pin,
        },
    );
    select(app, print);
    let graph = &app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document;
    assert_eq!((graph.nodes.len(), graph.connections.len()), (2, 1));
    let saved = app.project_controller.save_project();
    settle(app, Some(saved));
    assert!(!app.project_controller.blueprint_snapshot().unwrap().dirty);
    (begin, print)
}

fn select(app: &mut CellEditor, node: NodeId) {
    let selected = app.project_controller.blueprint_select_node(Some(node));
    settle(app, Some(selected));
}

fn author(app: &CellEditor) -> (Vec<u8>, u64, bool) {
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    (
        serde_json::to_vec(snapshot.author_definition.as_deref().unwrap()).unwrap(),
        snapshot.document_revision,
        snapshot.dirty,
    )
}

#[test]
fn p6_inspector_cancel_and_confirm_project_current_text_before_save_or_run() {
    let (_temporary, mut app, _) = fixture();
    let (begin, print) = setup(&mut app);
    assert_canvas_label(&mut app, print, "Hello Cell");
    let before = author(&app);
    let input = text_control(&mut app);
    draft(&mut app, input, "P6-CANCELLED");
    assert_eq!(author(&app), before);
    assert_canvas_label(&mut app, print, "Hello Cell");
    select(&mut app, begin);
    select(&mut app, print);
    let input = text_control(&mut app);
    assert_eq!(buffer(&app, input).0, "Hello Cell");
    assert_eq!(author(&app), before);
    draft(&mut app, input, "P6Web42");
    confirm(&mut app, input, "P6Web42");
    assert!(app.project_controller.blueprint_snapshot().unwrap().dirty);
    assert_eq!(
        app.project_controller
            .blueprint_snapshot()
            .unwrap()
            .document_revision,
        before.1 + 1
    );
    assert!(
        app.blueprint_views
            .inspector_snapshot()
            .unwrap()
            .pending
            .is_none(),
        "check only after the real property receipt arrived"
    );
    assert_eq!(buffer(&app, input).0, "P6Web42");
    for _ in 0..3 {
        assert_canvas_label(&mut app, print, "P6Web42");
    }
    app.handle_blueprint_command("blueprint-save");
    settle(&mut app, None);
    assert!(!app.project_controller.blueprint_snapshot().unwrap().dirty);
    assert_canvas_label(&mut app, print, "P6Web42");
}

#[test]
fn p6_confirmed_other_property_preserves_focused_draft_and_original_lease() {
    let (_temporary, mut app, _) = fixture();
    let (_, print) = setup(&mut app);
    let input = text_control(&mut app);
    draft(&mut app, input, "P6-FOCUSED-DRAFT");
    let draft_before = buffer(&app, input);
    assert_eq!(
        app.declarative.runtime().scene().focused_widget(),
        Some(input)
    );
    assert_eq!(draft_before.0, "P6-FOCUSED-DRAFT");
    edit(
        &mut app,
        BlueprintEditKind::SetProperty {
            node: print,
            name: "blueprint.duration".into(),
            value: SemanticValue::Number(3.),
        },
    );
    let confirmed = author(&app);
    assert_eq!(
        app.declarative.runtime().scene().focused_widget(),
        Some(input)
    );
    assert_eq!(buffer(&app, input), draft_before);
    assert!(
        app.inspector_host
            .blueprint
            .has_unconfirmed_draft(app.declarative.runtime().scene())
    );
    assert_canvas_label(&mut app, print, "Hello Cell");
    confirm(&mut app, input, "P6-FOCUSED-DRAFT");
    assert_eq!(
        author(&app),
        confirmed,
        "an old field lease must not be rebased onto the confirmed property"
    );
    assert_eq!(buffer(&app, input).0, "P6-FOCUSED-DRAFT");
    let NodeProperty::PrintString(settings) = &app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .node(print)
        .unwrap()
        .property
    else {
        panic!("Print String property");
    };
    assert_eq!(settings.duration, 3.);
    assert_eq!(settings.text, "Hello Cell");
}
