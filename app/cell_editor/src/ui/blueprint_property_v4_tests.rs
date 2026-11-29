//! 第四版独立验收：普通 Reference 项目属性草稿、正式确认与真实保存冷重开。
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
use crate::command::ProjectSelection;
use crate::project_controller::ProjectAssetTemplate;
use crate::ui::blueprint_tests::{create_asset, open, settle};
use crate::ui::*;
use blueprint_editor::{NodeId, NodeProperty, NodeTemplate};
use cell_semantics::SemanticValue;
use eui_winit::PlatformKind;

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
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        if let Some(outcome) = app.project_controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            app.apply_project_outcome(outcome);
        }
        let frame = app.update(&Default::default(), SIZE);
        app.process_frame(frame, SIZE);
        let scene = app.declarative.runtime().scene();
        let mut labels = Vec::new();
        let found = app
            .inspector_host
            .blueprint
            .outputs_mut()
            .into_iter()
            .find_map(|output| {
                let label = output.id("blueprint-row-label")?;
                let label = scene
                    .with_widget(label, |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<eui::Label>()
                            .map(|label| label.text().to_owned())
                    })
                    .flatten()?;
                labels.push(label.clone());
                (label == "文本").then(|| output.id("blueprint-row-text").unwrap())
            });
        if let Some(control) = found {
            return control;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "Print String Inspector text control: labels={labels:?}, selected={:?}, inspector={:?}",
            app.project_controller.blueprint_selected_nodes(),
            app.blueprint_views
                .inspector_snapshot()
                .map(|snapshot| (snapshot.context, snapshot.node))
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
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

fn product_app(temporary: &tempfile::TempDir, state: &str) -> CellEditor {
    let mut app =
        CellEditor::new_with_platform(PlatformCapabilities::for_platform(PlatformKind::Windows));
    app.project_controller
        .set_product_user_state_provider_for_test(temporary.path().join(state));
    app
}

fn fixture() -> (tempfile::TempDir, CellEditor, db::AssetId) {
    let temporary = tempfile::Builder::new()
        .prefix("reference-property-v4-")
        .tempdir()
        .unwrap();
    let mut app = product_app(&temporary, "user-state");
    let outcome = app
        .project_controller
        .create_project(ProjectSelection::NativePath(
            temporary
                .path()
                .join("Blueprint.cell")
                .to_string_lossy()
                .into_owned(),
        ));
    settle(&mut app, Some(outcome));
    assert!(
        temporary
            .path()
            .join("Blueprint.cell")
            .join(cell_project::publication::PROJECT_HEAD_PATH)
            .exists(),
        "must create current reference publication"
    );
    let asset = create_asset(&mut app, ProjectAssetTemplate::Blueprint);
    open(&mut app, asset);
    assert!(
        app.project_controller
            .blueprint_snapshot()
            .unwrap()
            .edit_cursor
            .is_some()
    );
    (temporary, app, asset)
}

#[test]
fn reference_property_v4_inspector_draft_cancel_confirm_once_history_and_cold_continue() {
    let (temporary, mut app, asset) = fixture();
    let (begin, print) = setup(&mut app);
    assert!(
        app.project_controller
            .blueprint_selected_nodes()
            .contains(&print),
        "SaveAll must preserve explicit Inspector selection"
    );
    let before = author(&app);
    let cursor = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .edit_cursor
        .unwrap()
        .seq;
    eprintln!(
        "V4 text control selected={:?}",
        app.project_controller.blueprint_selected_nodes()
    );
    let input = text_control(&mut app);
    draft(&mut app, input, "V4-CANCELLED");
    assert_eq!(author(&app), before);
    assert_eq!(
        app.project_controller
            .blueprint_snapshot()
            .unwrap()
            .edit_cursor
            .unwrap()
            .seq,
        cursor
    );
    select(&mut app, begin);
    select(&mut app, print);
    eprintln!(
        "V4 text control selected={:?}",
        app.project_controller.blueprint_selected_nodes()
    );
    let input = text_control(&mut app);
    assert_eq!(buffer(&app, input).0, "Hello Cell");
    draft(&mut app, input, "V4 confirmed");
    confirm(&mut app, input, "V4 confirmed");
    assert_eq!(
        app.project_controller
            .blueprint_snapshot()
            .unwrap()
            .edit_cursor
            .unwrap()
            .seq,
        cursor + 1
    );
    assert_canvas_label(&mut app, print, "V4 confirmed");
    let confirmed = author(&app).0;
    // 输入框先正式移焦到画布；全局历史不能被输入框的本地 Undo 接收。
    let canvas = app.blueprint_views.canvas_geometry().unwrap().widget;
    app.declarative
        .runtime_mut()
        .scene_mut()
        .request_focus(canvas);
    let frame = app.update(&Default::default(), SIZE);
    app.process_frame(frame, SIZE);
    assert_eq!(
        app.declarative.runtime().scene().focused_widget(),
        Some(canvas)
    );
    // 同字段、同原值比较 GUI 确认与无窗口语义命令的完整作者结果。
    app.handle_blueprint_command("blueprint-undo");
    settle(&mut app, None);
    assert_eq!(
        author(&app).0,
        before.0,
        "global Undo must restore author bytes before command equivalence"
    );
    edit(
        &mut app,
        BlueprintEditKind::SetProperty {
            node: print,
            name: "blueprint.text".into(),
            value: SemanticValue::Text("V4 confirmed".into()),
        },
    );
    assert_eq!(author(&app).0, confirmed);
    app.handle_blueprint_command("blueprint-undo");
    settle(&mut app, None);
    assert_eq!(author(&app).0, before.0);
    app.handle_blueprint_command("blueprint-redo");
    settle(&mut app, None);
    assert_eq!(author(&app).0, confirmed);
    let outcome = app.project_controller.save_project();
    settle(&mut app, Some(outcome));
    let outcome = app.project_controller.close_project();
    settle(&mut app, Some(outcome));
    drop(app);
    let mut cold = product_app(&temporary, "cold-state");
    let outcome = cold
        .project_controller
        .open_project(ProjectSelection::NativePath(
            temporary
                .path()
                .join("Blueprint.cell")
                .to_string_lossy()
                .into_owned(),
        ));
    settle(&mut cold, Some(outcome));
    open(&mut cold, asset);
    assert_eq!(author(&cold).0, confirmed);
    select(&mut cold, print);
    eprintln!(
        "V4 cold text control selected={:?}",
        cold.project_controller.blueprint_selected_nodes()
    );
    let input = text_control(&mut cold);
    draft(&mut cold, input, "V4 cold continued");
    confirm(&mut cold, input, "V4 cold continued");
    assert_canvas_label(&mut cold, print, "V4 cold continued");
    let continued = author(&cold).0;
    let outcome = cold.project_controller.save_project();
    settle(&mut cold, Some(outcome));
    let outcome = cold.project_controller.close_project();
    settle(&mut cold, Some(outcome));
    drop(cold);
    let mut cold = product_app(&temporary, "second-cold-state");
    let outcome = cold
        .project_controller
        .open_project(ProjectSelection::NativePath(
            temporary
                .path()
                .join("Blueprint.cell")
                .to_string_lossy()
                .into_owned(),
        ));
    settle(&mut cold, Some(outcome));
    open(&mut cold, asset);
    assert_eq!(author(&cold).0, continued);
    assert!(!cold.project_controller.blueprint_snapshot().unwrap().dirty);
    assert_eq!(
        cold.project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(begin)
            .unwrap()
            .id,
        begin
    );
}

#[test]
fn reference_property_v4_bool_twice_without_reselection_recovers_editable_inspector() {
    let (_temporary, mut app, _) = fixture();
    edit(
        &mut app,
        BlueprintEditKind::Create {
            template: NodeTemplate::Boolean,
            position: Vec2::new(250., 100.),
        },
    );
    let node = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|node| node.template == NodeTemplate::Boolean)
        .unwrap()
        .id;
    select(&mut app, node);
    for value in [false, true] {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let control = loop {
            if let Some(outcome) = app.project_controller.poll_async() {
                assert!(outcome.error_code.is_none(), "{outcome:?}");
                app.apply_project_outcome(outcome);
            }
            let frame = app.update(&Default::default(), SIZE);
            app.process_frame(frame, SIZE);
            let scene = app.declarative.runtime().scene();
            let control = app
                .inspector_host
                .blueprint
                .outputs_mut()
                .into_iter()
                .find_map(|row| {
                    let label = row.id("blueprint-row-label")?;
                    scene
                        .with_widget(label, |widget| {
                            widget
                                .as_any()
                                .downcast_ref::<eui::Label>()
                                .is_some_and(|label| label.text() == "值")
                        })
                        .unwrap_or(false)
                        .then(|| row.id("blueprint-row-boolean").unwrap())
                });
            if let Some(control) = control {
                break control;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "same-node Bool Inspector must recover editable fields after actual capability receipt"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        };
        let seq = app
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .edit_cursor
            .unwrap()
            .seq;
        let mut frame = eui::UiFrame::default();
        frame.actions.push(
            eui::UiAction::new(control, eui::UiActionKind::ValueChanged)
                .with_value(eui::UiActionValue::Bool(value)),
        );
        app.process_frame(frame, SIZE);
        settle(&mut app, None);
        assert_eq!(
            app.project_controller
                .blueprint_snapshot()
                .unwrap()
                .edit_cursor
                .unwrap()
                .seq,
            seq + 1
        );
        assert!(
            matches!(app.project_controller.blueprint_snapshot().unwrap().document.node(node).unwrap().property, NodeProperty::Boolean(actual) if actual == value)
        );
        assert_eq!(
            app.project_controller.blueprint_selected_nodes(),
            vec![node]
        );
    }
}
