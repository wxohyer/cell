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

fn flush_document_recovery(app: &CellEditor) {
    let session = app.project_controller.automation_session().unwrap();
    if let Some(documents) = session.document_session() {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            match pollster::block_on(documents.flush_document_recovery()) {
                Ok(_) => break,
                Err(error)
                    if error.code() == cell_project::ProjectSessionErrorCode::Busy
                        && std::time::Instant::now() < deadline =>
                {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                Err(error) => panic!("fixture recovery failed: {error}"),
            }
        }
    }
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
    app.select_blueprint_nodes_from_ui(vec![node], Some(node));
    settle(app, None);
    assert_eq!(app.project_controller.blueprint_selected_node(), Some(node));
    assert!(app.tool_view_visible("properties"));
}

fn open_author_document(app: &mut CellEditor, asset: db::AssetId) {
    let project = app.project_controller.current_project_id().unwrap();
    let opened = app.project_controller.open_document(project, asset);
    settle(app, Some(opened));
}

fn author(app: &CellEditor) -> (Vec<u8>, u64, bool) {
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    (
        serde_json::to_vec(snapshot.author_definition.as_deref().unwrap()).unwrap(),
        snapshot.document_revision,
        snapshot.dirty,
    )
}

pub(super) fn text_control(app: &mut CellEditor) -> WidgetId {
    inspector_controls(app, "文本", ["blueprint-row-text"])[0]
}

fn inspector_controls<const N: usize>(
    app: &mut CellEditor,
    row_label: &str,
    ids: [&str; N],
) -> [WidgetId; N] {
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
                (label == row_label).then(|| ids.map(|id| output.id(id).unwrap()))
            });
        if let Some(control) = found {
            return control;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "Inspector {row_label} controls: labels={labels:?}, selected={:?}, inspector={:?}",
            app.project_controller.blueprint_selected_nodes(),
            app.blueprint_views
                .inspector_snapshot()
                .map(|snapshot| (snapshot.context, snapshot.node))
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

#[test]
fn reference_property_v4_print_color_uses_picker_and_shared_rgba_command() {
    use blueprint_editor::author_commands::BlueprintAuthorPlan;
    use blueprint_editor::{BehaviorAttachment, BlueprintProgramDocument, NodeData};
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use cell_project::{
        ProjectCommand, ProjectCommandStatus, ProjectCreateRequest, ProjectDocumentInitialState,
        ProjectLifecycleCommands, ProjectLocator,
    };
    use cell_semantics::{SemanticActionRequest, SemanticName};

    let temporary = tempfile::Builder::new()
        .prefix("print-color-")
        .tempdir()
        .unwrap();
    let path = temporary.path().join("Blueprint.cell");
    let asset: db::AssetId = SystemIdGenerator.generate();
    let print = SystemIdGenerator.generate();
    let mut behavior = blueprint_editor::behavior::deterministic_initial_behavior(asset.into_raw());
    let graph = &mut behavior.definition.graphs[0];
    graph.data.push_node(
        NodeData::new(print, NodeTemplate::PrintString),
        [320., 100.],
    );
    let main = graph.id;
    let program = BlueprintProgramDocument::new(
        BehaviorAttachment::from_inline(SystemIdGenerator.generate(), behavior),
        main,
    );
    let provider = cell_project::DesktopProjectStoreProvider::with_user_state_root(
        temporary.path().join("fixture-state"),
    );
    crate::session_api::configure_product_provider(&provider).unwrap();
    let initialized = pollster::block_on(
        ProjectLifecycleCommands::trusted_local(&provider).create_document_project(
            ProjectCreateRequest {
                name: "Print Color".into(),
                locator: Some(ProjectLocator::DesktopPath(path.clone())),
            },
            ProjectDocumentInitialState {
                main: Some(asset),
                assets: vec![db::AssetImport {
                    id: asset,
                    kind: db::AssetKind::Blueprint,
                    path: db::AssetPath::new("Print.bp").unwrap(),
                    display_name: "Print".into(),
                    tags: Default::default(),
                    message: "Print color fixture".into(),
                    bytes: blueprint_editor::encode_program(&program).unwrap(),
                }],
            },
        ),
    )
    .unwrap();
    drop(initialized);
    let path = path.to_string_lossy().into_owned();
    let mut app = product_app(&temporary, "user-state");
    let opened = app
        .project_controller
        .open_project(ProjectSelection::NativePath(path.clone()));
    settle(&mut app, Some(opened));
    open_author_document(&mut app, asset);
    select(&mut app, print);
    let before = author(&app);
    let [picker] = inspector_controls(&mut app, "颜色", ["blueprint-row-color"]);
    let color_action = |app: &mut CellEditor, kind, rgba| {
        let mut action = eui::UiAction::new(picker, kind);
        if let Some(rgba) = rgba {
            action = action.with_value(eui::UiActionValue::Color { rgba, source: None });
        }
        let mut frame = eui::UiFrame::default();
        frame.actions.push(action);
        app.process_frame(frame, SIZE);
    };
    let cyan = [0, 168, 255, 255];
    let set_draft = |app: &mut CellEditor, rgba| {
        color_action(app, eui::UiActionKind::Opened, None);
        color_action(app, eui::UiActionKind::EditStarted, Some(cyan));
        color_action(app, eui::UiActionKind::ValueChanged, Some(rgba));
    };
    set_draft(&mut app, [26, 51, 76, 102]);
    assert_eq!(author(&app), before);
    color_action(&mut app, eui::UiActionKind::EditCancelled, Some(cyan));
    color_action(&mut app, eui::UiActionKind::Closed, None);
    assert_eq!(author(&app), before);
    let selected = [63, 127, 191, 95];
    set_draft(&mut app, selected);
    assert_eq!(author(&app), before);
    color_action(&mut app, eui::UiActionKind::EditConfirmed, Some(selected));
    color_action(&mut app, eui::UiActionKind::Closed, None);
    settle(&mut app, None);

    let color = |app: &CellEditor| {
        let snapshot = app.project_controller.blueprint_snapshot().unwrap();
        let NodeProperty::PrintString(settings) = &snapshot.document.node(print).unwrap().property
        else {
            panic!("expected Print String settings")
        };
        settings.color.rgba()
    };
    let rgba = selected.map(|channel| f32::from(channel) / 255.);
    assert_eq!(color(&app), rgba);
    let confirmed = author(&app);
    assert_eq!(confirmed.1, before.1 + 1);

    let session = app.project_controller.automation_session().unwrap();
    let documents = session
        .document_session()
        .expect("current document project");
    let deliver = |app: &mut CellEditor, result: cell_project::ProjectCommandResult| {
        assert_eq!(result.status, ProjectCommandStatus::AcceptedInSession);
        let project = app.project_controller.current_project_id().unwrap();
        let generation = app.project_controller.automation_generation();
        let outcome = app
            .project_controller
            .consume_automation_result(project, generation, result);
        settle(app, Some(outcome));
    };
    let history = |app: &mut CellEditor, command| {
        flush_document_recovery(app);
        let baseline = documents.current_open_document(asset).unwrap().baseline;
        let receipt =
            pollster::block_on(documents.execute_document_command(baseline, command)).unwrap();
        let history = receipt.result.history.clone();
        deliver(app, receipt.result);
        history
    };
    let undone = history(&mut app, ProjectCommand::Undo);
    assert_eq!((undone.undo_len, undone.redo_len), (0, 1));
    assert_eq!(
        color(&app),
        [0., 0.66, 1., 1.],
        "Undo must restore the current color"
    );
    assert_eq!(author(&app).0, before.0);
    flush_document_recovery(&app);
    let base = app.project_controller.blueprint_snapshot().unwrap();
    let plan = BlueprintAuthorPlan::from_kind_for_graph(
        asset,
        base.graph,
        &base.document,
        BlueprintEditKind::SetProperty {
            node: print,
            name: "blueprint.text_color".into(),
            value: SemanticValue::List(
                rgba.into_iter()
                    .map(|v| SemanticValue::Number(f64::from(v)))
                    .collect(),
            ),
        },
    )
    .unwrap()
    .unwrap();
    let baseline = documents.current_open_document(asset).unwrap().baseline;
    let prepared = pollster::block_on(documents.prepare_document_command(
        baseline,
        SystemIdGenerator.generate(),
        ProjectCommand::ApplySemanticAction {
            asset,
            request: SemanticActionRequest {
                request_id: SystemIdGenerator.generate(),
                target: plan.target,
                operation: SemanticName::new(plan.operation).unwrap(),
                arguments: plan.arguments,
                expected_revision: Some(base.document_revision),
                dry_run: false,
            },
        },
    ))
    .unwrap();
    let accepted = pollster::block_on(documents.apply_prepared_document_command(prepared)).unwrap();
    deliver(&mut app, accepted.result);
    assert_eq!(author(&app).0, confirmed.0);
    history(&mut app, ProjectCommand::Undo);
    assert_eq!(author(&app).0, before.0);
    let redone = history(&mut app, ProjectCommand::Redo);
    assert_eq!((redone.undo_len, redone.redo_len), (1, 0));
    assert_eq!(author(&app).0, confirmed.0);
    drop(session);

    flush_document_recovery(&app);
    let saved = app.project_controller.save_project();
    settle(&mut app, Some(saved));
    let closed = app.project_controller.close_project();
    settle(&mut app, Some(closed));
    drop(app);
    let mut cold = product_app(&temporary, "print-color-cold-state");
    let opened = cold
        .project_controller
        .open_project(ProjectSelection::NativePath(path));
    settle(&mut cold, Some(opened));
    open_author_document(&mut cold, asset);
    assert_eq!(author(&cold).0, confirmed.0);
    assert_eq!(color(&cold), rgba);
}

pub(super) fn buffer(app: &CellEditor, input: WidgetId) -> (String, usize) {
    app.declarative
        .runtime()
        .scene()
        .with_widget(input, |widget| {
            let input = widget.as_any().downcast_ref::<eui::TextInput>().unwrap();
            (input.text().to_owned(), input.cursor())
        })
        .unwrap()
}

pub(super) fn draft(app: &mut CellEditor, input: WidgetId, value: &str) {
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

pub(super) fn confirm(app: &mut CellEditor, input: WidgetId, value: &str) {
    let mut frame = eui::UiFrame::default();
    frame.actions.push(
        eui::UiAction::new(input, eui::UiActionKind::Submitted)
            .with_value(eui::UiActionValue::Text(value.into())),
    );
    app.process_frame(frame, SIZE);
    settle(app, None);
}

pub(super) fn assert_canvas_label(app: &mut CellEditor, print: NodeId, expected: &str) {
    let frame = app.update(&Default::default(), SIZE);
    let output = app.process_frame(frame, SIZE);
    assert!(
        app.application_run_ui.shared.borrow().is_none(),
        "no Run/Stop refresh workaround"
    );
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    // Only the execution pin is connected. The canvas folds Print String's
    // optional inputs without changing the authored height.
    let mut drawn = snapshot.document.node(print).unwrap().clone();
    assert_eq!(drawn.template, NodeTemplate::PrintString);
    drawn.size.y = blueprint_editor_frontend::blueprint_paint::BlueprintPaint::print_height(
        true,
        drawn.size.y,
    );
    let node = &drawn;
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
        // draw_node uses the standalone dark theme. The host paints value
        // text with the active workbench palette.
        assert_eq!(actual.color, app.declarative.theme().palette.text);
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
fn blueprint_inspector_parameter_header_preserves_host_text_draft_until_escape() {
    use input::{UiInputCollector, UiInputCommand, UiInputKey};

    let (_temporary, mut app, _) = fixture();
    flush_document_recovery(&app);
    edit(
        &mut app,
        BlueprintEditKind::Create {
            template: NodeTemplate::PrintString,
            position: Vec2::new(320., 100.),
        },
    );
    let print = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|node| node.template == NodeTemplate::PrintString)
        .unwrap()
        .id;
    app.inspector_owner = InspectorOwner::Editor;
    select(&mut app, print);
    let field = text_control(&mut app);
    let before = author(&app);
    let cursor = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .edit_cursor
        .unwrap();
    let group = app
        .declarative
        .output()
        .id("blueprint-inspector-parameter")
        .unwrap();
    let scene = app.declarative.runtime().scene();
    let group_point = scene
        .with_widget(group, |widget| widget.bounds().min + Vec2::new(15., 14.))
        .unwrap();
    let field_point = scene
        .with_widget(field, |widget| {
            (widget.bounds().min + widget.bounds().max) * 0.5
        })
        .unwrap();
    let expanded = |app: &CellEditor| {
        app.declarative
            .runtime()
            .scene()
            .with_widget(group, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::Collapse>()
                    .unwrap()
                    .item("parameters")
                    .unwrap()
                    .is_expanded()
            })
            .unwrap()
    };
    let step = |app: &mut CellEditor, input: &mut UiInputCollector| {
        let frame = app.update(&input.next_frame_with_delta(None, 1. / 60.), SIZE);
        app.process_frame(frame, SIZE);
    };
    let click = |app: &mut CellEditor, input: &mut UiInputCollector, point| {
        input.pointer_moved(point);
        input.primary_pressed();
        step(app, input);
        input.primary_released();
        step(app, input);
    };
    let mut input = UiInputCollector::default();
    for same_batch in [false, true] {
        click(&mut app, &mut input, field_point);
        assert_eq!(
            app.declarative.runtime().scene().focused_widget(),
            Some(field),
            "field {field_point:?} must be visible and focusable"
        );
        input.command(UiInputCommand::SelectAll);
        input.insert_text("hold");
        if same_batch {
            input.pointer_moved(group_point);
            input.primary_pressed();
            input.primary_released();
            step(&mut app, &mut input);
        } else {
            step(&mut app, &mut input);
            assert_eq!(buffer(&app, field).0, "hold");
            click(&mut app, &mut input, group_point);
        }
        assert!(expanded(&app), "same batch: {same_batch}");
        assert_eq!(
            app.declarative.runtime().scene().focused_widget(),
            Some(field),
            "same batch: {same_batch}"
        );
        assert_eq!(buffer(&app, field).0, "hold");
        assert!(!app.project_controller.has_pending_author_operation());
        assert_eq!(author(&app), before);
        assert_eq!(
            app.project_controller
                .blueprint_snapshot()
                .unwrap()
                .edit_cursor,
            Some(cursor)
        );

        input.key_input(UiInputKey::Escape, true, false);
        step(&mut app, &mut input);
        input.key_input(UiInputKey::Escape, false, false);
        step(&mut app, &mut input);
        assert_eq!(buffer(&app, field).0, "Hello Cell");
    }
    // 同批内的两个正常点击分别生效，第二次按下不会覆盖第一次的原生展开状态。
    for _ in 0..2 {
        input.pointer_moved(group_point);
        input.primary_pressed();
        input.primary_released();
    }
    step(&mut app, &mut input);
    assert!(expanded(&app));
    click(&mut app, &mut input, group_point);
    assert!(!expanded(&app));
    assert_eq!(author(&app), before);
    assert_eq!(
        app.project_controller
            .blueprint_snapshot()
            .unwrap()
            .edit_cursor,
        Some(cursor)
    );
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
