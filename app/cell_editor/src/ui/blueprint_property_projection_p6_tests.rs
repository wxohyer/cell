//! Current-format GUI confirmation projects author text without starting/remounting a run.
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
use crate::ui::blueprint_tests::{fixture, settle};
use crate::ui::*;
use blueprint_editor::{NodeId, NodeProperty, NodeTemplate};
use cell_semantics::SemanticValue;

const SIZE: Vec2 = Vec2::new(1440., 1000.);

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
    app.handle_blueprint_command("blueprint-save");
    settle(app, None);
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

fn text_control(app: &mut CellEditor) -> WidgetId {
    let scene = app.declarative.runtime().scene();
    app.inspector_host
        .blueprint
        .outputs_mut()
        .into_iter()
        .find_map(|output| {
            let label = output.id("blueprint-row-label")?;
            scene
                .with_widget(label, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<eui::Label>()
                        .is_some_and(|label| label.text() == "文本")
                })
                .unwrap_or(false)
                .then(|| output.id("blueprint-row-text").unwrap())
        })
        .expect("Print String Inspector text control")
}

fn buffer(app: &CellEditor, input: WidgetId) -> (String, usize) {
    app.declarative
        .runtime()
        .scene()
        .with_widget(input, |widget| {
            let input = widget.as_any().downcast_ref::<eui::TextInput>().unwrap();
            (input.text().to_owned(), input.cursor())
        })
        .unwrap()
}

fn draft(app: &mut CellEditor, input: WidgetId, value: &str) {
    app.declarative
        .runtime_mut()
        .scene_mut()
        .request_focus(input);
    let frame = app.update(&Default::default(), SIZE);
    app.process_frame(frame, SIZE);
    app.declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(input, |widget| {
            let input = widget
                .as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap();
            input.set_text(value);
            input.set_cursor(2);
        });
    let mut frame = eui::UiFrame::default();
    frame.actions.push(
        eui::UiAction::new(input, eui::UiActionKind::ValueChanged)
            .with_value(eui::UiActionValue::Text(value.into())),
    );
    app.process_frame(frame, SIZE);
}

fn confirm(app: &mut CellEditor, input: WidgetId, value: &str) {
    let mut frame = eui::UiFrame::default();
    frame.actions.push(
        eui::UiAction::new(input, eui::UiActionKind::Submitted)
            .with_value(eui::UiActionValue::Text(value.into())),
    );
    app.process_frame(frame, SIZE);
    settle(app, None);
}

fn assert_canvas_label(app: &mut CellEditor, print: NodeId, expected: &str) {
    let frame = app.update(&Default::default(), SIZE);
    let output = app.process_frame(frame, SIZE);
    assert!(
        app.application_run_ui.shared.borrow().is_none(),
        "no Run/Stop refresh workaround"
    );
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    let node = snapshot.document.node(print).unwrap();
    assert_eq!(node.property.display_value(), expected);
    let geometry = app.blueprint_views.canvas_geometry().unwrap();
    let field = blueprint_editor_frontend::blueprint_paint::BlueprintPaint::value_rect(
        node,
        node.position,
        geometry.origin,
        geometry.scale,
    )
    .unwrap();
    let inside = |glyph: &&cell_graphics::GlyphQuad| {
        let center = (glyph.min + glyph.max) * 0.5;
        center.x >= field.min.x
            && center.x <= field.max.x
            && center.y >= field.min.y
            && center.y <= field.max.y
    };
    let actual: Vec<_> = output.mesh.glyphs.iter().filter(inside).copied().collect();
    let font = app.declarative.runtime().scene().font_atlas();
    let images = app.declarative.runtime().scene().image_atlas();
    let mut font = font.borrow_mut();
    let images = images.borrow();
    let mut paint = eui::Renderer::new(&mut font, Some(&images));
    paint.push_clip(geometry.bounds);
    blueprint_editor_frontend::blueprint_paint::BlueprintPaint::draw_node(
        &mut paint,
        &snapshot.document,
        geometry.bounds,
        node,
        true,
        node.position,
        (geometry.origin, geometry.scale),
    );
    let reference = paint.into_mesh();
    let expected: Vec<_> = reference.glyphs.iter().filter(inside).copied().collect();
    assert!(
        !expected.is_empty(),
        "the on-node text must be in the visible canvas"
    );
    assert_eq!(
        actual.len(),
        expected.len(),
        "Canvas must paint the confirmed field, not an older mesh"
    );
    for (actual, expected) in actual.iter().zip(&expected) {
        for (a, b) in [
            (actual.min, expected.min),
            (actual.max, expected.max),
            (actual.uv_min, expected.uv_min),
            (actual.uv_max, expected.uv_max),
        ] {
            assert!(
                (a - b).length() < 0.02,
                "Canvas glyph differs: {actual:?} != {expected:?}"
            );
        }
        assert_eq!(actual.color, expected.color);
    }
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
