//! A/B/F contracts through real author Commands, actual EUI input and the live VM.
use super::*;
use cell_id::IdGeneratorExt;
use eui::Widget;

#[derive(Clone, Debug, PartialEq)]
struct ScreenItem {
    text: String,
    color: Option<math::Color32>,
    remaining: Option<f32>,
}
fn ui_screen(app: &CellEditor) -> Vec<ScreenItem> {
    app.declarative
        .runtime()
        .scene()
        .with_widget(app.ids.ui_test_layer, |widget| {
            widget
                .as_any()
                .downcast_ref::<crate::ui_test_layer::UiTestLayer>()
                .unwrap()
                .screen_messages()
                .items()
                .iter()
                .map(|item| ScreenItem {
                    text: item.content().into(),
                    color: item.text_color(),
                    remaining: item.remaining(),
                })
                .collect()
        })
        .unwrap()
}
fn once_screen(app: &CellEditor) -> Vec<ScreenItem> {
    let id = app
        .declarative
        .output()
        .id("single-event-messages")
        .unwrap();
    app.declarative
        .runtime()
        .scene()
        .with_widget(id, |widget| {
            widget
                .as_any()
                .downcast_ref::<crate::blueprint_messages::BlueprintMessages>()
                .unwrap()
                .message
                .items()
                .iter()
                .map(|item| ScreenItem {
                    text: item.content().into(),
                    color: item.text_color(),
                    remaining: item.remaining(),
                })
                .collect()
        })
        .unwrap()
}
fn log_count(app: &CellEditor, marker: &str) -> usize {
    app.run_output
        .entries()
        .iter()
        .filter(|record| record.kind == RunOutputKind::Print && record.text == marker)
        .count()
}
fn property(app: &mut CellEditor, node: NodeId, name: &str, value: SemanticValue) {
    edit(
        app,
        BlueprintEditKind::SetProperty {
            node,
            name: name.into(),
            value,
        },
    );
}
fn configure_print(
    app: &mut CellEditor,
    print: NodeId,
    marker: &str,
    screen: bool,
    log: bool,
    duration: f64,
) {
    for (name, value) in [
        ("blueprint.value", SemanticValue::Text(marker.into())),
        ("blueprint.print_to_screen", SemanticValue::Bool(screen)),
        ("blueprint.print_to_log", SemanticValue::Bool(log)),
        ("blueprint.duration", SemanticValue::Number(duration)),
    ] {
        property(app, print, name, value);
    }
}
fn start_once(app: &mut CellEditor, entry: NodeId) {
    let context = app.project_controller.blueprint_edit_context().unwrap();
    let ready = completion(app);
    app.trigger_event_once(crate::blueprint_surface::EventOnceRequest {
        context,
        node: entry,
    })
    .unwrap();
    await_prepared(app, ready);
}
fn await_once_cleanup(app: &mut CellEditor) {
    for _ in 0..24 {
        if app.application_run_ui.shared.borrow().is_none() {
            break;
        }
        frame(app);
    }
    assert!(
        app.application_run_ui.shared.borrow().is_none(),
        "{}",
        app.application_run_ui.status
    );
    assert!(app.application_run_ui.event_once_started.is_none());
    assert!(app.application_run_ui.view.is_none());
    assert!(app.application_run_ui.ui_test_window.is_none());
    assert!(!has_exclusive_body(app));
}

#[test]
fn t20_continuous_print_four_flag_combinations_route_to_independent_targets() {
    let (_temporary, mut app, ui) = empty_ui();
    controls(&mut app, ui);
    let print = click_print(&app);
    for (screen, log) in [(false, false), (true, false), (false, true), (true, true)] {
        let marker = format!("F持续-{screen}-{log}");
        configure_print(&mut app, print, &marker, screen, log, 3.);
        let before = author(&app, ui);
        let history = session(&app).history_state().unwrap();
        let dock = dock_snapshot(&app);
        start_current_ui(&mut app);
        perform(&mut app, "Button", RuntimeUiAction::Activate);
        let screen_items = ui_screen(&app);
        assert_eq!(
            screen_items
                .iter()
                .filter(|item| item.text == marker)
                .count(),
            usize::from(screen)
        );
        assert_eq!(log_count(&app, &marker), usize::from(log));
        assert!(once_screen(&app).iter().all(|item| item.text != marker));
        assert_eq!(dock_snapshot(&app), dock);
        assert_eq!(author(&app, ui), before);
        toolbar_activate(&mut app, PrimaryAction::UiTestStop);
        settle(&mut app, None);
        assert!(
            ui_screen(&app).is_empty(),
            "stopping destroys only the run's Screen target"
        );
        assert_eq!(log_count(&app, &marker), usize::from(log));
        assert_eq!(session(&app).history_state().unwrap(), history);
        assert_eq!(author(&app, ui), before);
        assert_main_is_unset(&app);
    }
}

#[test]
fn t20_one_shot_print_four_flag_combinations_route_without_fullscreen_or_a_test_window() {
    let (_temporary, mut app, ui) = empty_ui();
    let controls = controls(&mut app, ui);
    let print = click_print(&app);
    for (screen, log) in [(false, false), (true, false), (false, true), (true, true)] {
        let marker = format!("F单次-{screen}-{log}");
        configure_print(&mut app, print, &marker, screen, log, 3.);
        let before = author(&app, ui);
        let history = session(&app).history_state().unwrap();
        let dock = dock_snapshot(&app);
        start_once(&mut app, controls.click);
        await_once_cleanup(&mut app);
        assert_eq!(
            once_screen(&app)
                .iter()
                .filter(|item| item.text == marker)
                .count(),
            usize::from(screen)
        );
        assert_eq!(log_count(&app, &marker), usize::from(log));
        assert!(ui_screen(&app).is_empty());
        assert_eq!(dock_snapshot(&app), dock);
        assert_eq!(author(&app, ui), before);
        assert_eq!(session(&app).history_state().unwrap(), history);
        assert_main_is_unset(&app);
    }
}

fn rgba_print(app: &mut CellEditor, ui: db::AssetId) -> (NodeId, NodeId) {
    let events = controls(app, ui);
    let print = click_print(app);
    let color = create_node(app, NodeTemplate::Color);
    property(
        app,
        color,
        "blueprint.value",
        SemanticValue::List(
            [0.25, 0.5, 0.75, 0.5]
                .into_iter()
                .map(SemanticValue::Number)
                .collect(),
        ),
    );
    connect(app, color, 0, print, 4);
    (events.click, print)
}
#[test]
fn t20_continuous_screen_preserves_rgba_and_zero_or_positive_duration_without_log() {
    let (_temporary, mut app, ui) = empty_ui();
    let (_, print) = rgba_print(&mut app, ui);
    let expected = Some(math::Color32::from_rgba_unmultiplied(64, 128, 191, 128));
    for (duration, marker) in [(0., "F屏幕常驻"), (2., "F屏幕到期")] {
        configure_print(&mut app, print, marker, true, false, duration);
        let before = author(&app, ui);
        start_current_ui(&mut app);
        perform(&mut app, "Button", RuntimeUiAction::Activate);
        let item = ui_screen(&app)
            .into_iter()
            .find(|item| item.text == marker)
            .unwrap();
        assert_eq!(item.color, expected);
        assert_eq!(item.remaining.is_none(), duration == 0.);
        for _ in 0..25 {
            frame(&mut app);
        }
        assert_eq!(
            ui_screen(&app).iter().any(|item| item.text == marker),
            duration == 0.
        );
        assert_eq!(log_count(&app, marker), 0);
        toolbar_activate(&mut app, PrimaryAction::UiTestStop);
        settle(&mut app, None);
        assert_eq!(author(&app, ui), before);
    }
}
#[test]
fn t21_once_screen_lifetime_is_independent_of_the_destroyed_temporary_vm() {
    let (_temporary, mut app, ui) = empty_ui();
    let (entry, print) = rgba_print(&mut app, ui);
    let expected = Some(math::Color32::from_rgba_unmultiplied(64, 128, 191, 128));
    for (duration, marker) in [(0., "F单次常驻"), (2., "F单次到期")] {
        configure_print(&mut app, print, marker, true, false, duration);
        let before = author(&app, ui);
        start_once(&mut app, entry);
        await_once_cleanup(&mut app);
        let item = once_screen(&app)
            .into_iter()
            .find(|item| item.text == marker)
            .unwrap();
        assert_eq!(item.color, expected);
        assert_eq!(item.remaining.is_none(), duration == 0.);
        for _ in 0..25 {
            frame(&mut app);
        }
        assert_eq!(
            once_screen(&app).iter().any(|item| item.text == marker),
            duration == 0.
        );
        assert_eq!(log_count(&app, marker), 0);
        assert_eq!(author(&app, ui), before);
    }
}

fn add_real_delay(app: &mut CellEditor, entry: NodeId, print: NodeId, duration: f64) {
    let delay = create_node(app, NodeTemplate::Delay);
    property(
        app,
        delay,
        "blueprint.value",
        SemanticValue::Number(duration),
    );
    connect(app, entry, 0, delay, 0);
    connect(app, delay, 2, print, 0);
}
#[test]
fn asynchronous_once_is_retained_until_real_completion_then_fully_cleaned() {
    let (_temporary, mut app, ui) = empty_ui();
    let events = controls(&mut app, ui);
    let print = click_print(&app);
    configure_print(&mut app, print, "F延迟完成", false, true, 1.);
    add_real_delay(&mut app, events.click, print, 0.5);
    let before = author(&app, ui);
    start_once(&mut app, events.click);
    assert!(app.application_run_ui.shared.borrow().is_some());
    assert_eq!(log_count(&app, "F延迟完成"), 0);
    await_once_cleanup(&mut app);
    assert_eq!(log_count(&app, "F延迟完成"), 1);
    assert_eq!(author(&app, ui), before);
}
#[test]
fn waiting_once_time_and_step_budget_boundaries_destroy_real_instances_and_keep_diagnostics() {
    for time_budget in [true, false] {
        let (_temporary, mut app, ui) = empty_ui();
        let events = controls(&mut app, ui);
        let print = click_print(&app);
        configure_print(&mut app, print, "F不应在预算后打印", false, false, 1.);
        add_real_delay(&mut app, events.click, print, 60.);
        let before = author(&app, ui);
        let history = session(&app).history_state().unwrap();
        start_once(&mut app, events.click);
        let owner = identity(&app).1.into();
        // The real VM is waiting. Seed only the tested boundary, avoiding a wall-clock sleep.
        if time_budget {
            app.application_run_ui.event_once_started =
                Some(web_time::Instant::now() - Duration::from_secs(11));
        } else {
            app.application_run_ui.event_once_steps = 1_000_000;
        }
        app.finish_event_once_if_ready();
        frame(&mut app);
        await_once_cleanup(&mut app);
        let expected = if time_budget { "10 秒" } else { "1000000 步" };
        assert!(app.run_output.entries().iter().any(|record|record.kind==RunOutputKind::Error && record.text.contains(expected)));
        assert_eq!(log_count(&app, "F不应在预算后打印"), 0);
        assert!(
            app.automation_runtime_intent(
                "budget retired owner".into(),
                RuntimeIntent::UiObserve { owner }
            )
            .is_err()
        );
        assert_eq!(author(&app, ui), before);
        assert_eq!(session(&app).history_state().unwrap(), history);
    }
}

#[test]
fn disabling_both_print_targets_keeps_actual_vm_fault_diagnostics_in_both_modes() {
    for once in [false, true] {
        let (_temporary, mut app, ui) = empty_ui();
        let events = controls(&mut app, ui);
        let print = click_print(&app);
        configure_print(&mut app, print, "F错误不算业务输出", false, false, 1.);
        let numerator = create_node(&mut app, NodeTemplate::Integer);
        property(
            &mut app,
            numerator,
            "blueprint.value",
            SemanticValue::Integer(1),
        );
        let denominator = create_node(&mut app, NodeTemplate::Integer);
        // Integer's real author default is 1, so explicitly create the zero divisor.
        property(
            &mut app,
            denominator,
            "blueprint.value",
            SemanticValue::Integer(0),
        );
        let divide = create_node(&mut app, NodeTemplate::Divide);
        connect(&mut app, numerator, 0, divide, 0);
        connect(&mut app, denominator, 0, divide, 1);
        let faulting_delay = create_node(&mut app, NodeTemplate::Delay);
        // A flow node must evaluate this input regardless of PrintString's flags.
        connect(&mut app, divide, 2, faulting_delay, 1);
        connect(&mut app, faulting_delay, 2, print, 0);
        let preface = create_node(&mut app, NodeTemplate::Delay);
        property(
            &mut app,
            preface,
            "blueprint.value",
            SemanticValue::Number(0.5),
        );
        connect(&mut app, events.click, 0, preface, 0);
        connect(&mut app, preface, 2, faulting_delay, 0);
        let before = author(&app, ui);
        let run;
        if once {
            start_once(&mut app, events.click);
            assert!(
                app.application_run_ui.shared.borrow().is_some(),
                "actual delayed VM must be installed before its fault"
            );
            run = identity(&app).0;
            await_once_cleanup(&mut app);
            assert!(
                app.application_run_ui.status.contains("诊断"),
                "{}",
                app.application_run_ui.status
            );
        } else {
            start_current_ui(&mut app);
            run = identity(&app).0;
            perform(&mut app, "Button", RuntimeUiAction::Activate);
            for _ in 0..12 {
                let has_diagnostics = app
                    .application_run_ui
                    .shared
                    .borrow()
                    .as_ref()
                    .unwrap()
                    .run
                    .observe()
                    .diagnostics_total
                    > 0;
                if has_diagnostics {
                    break;
                }
                frame(&mut app);
            }
            let observation = app
                .application_run_ui
                .shared
                .borrow()
                .as_ref()
                .unwrap()
                .run
                .observe();
            assert!(
                observation.diagnostics_total > 0,
                "real VM must emit a fault diagnostic"
            );
            assert!(!observation.diagnostics.is_empty());
            assert!(
                observation.diagnostics.iter().all(|diagnostic| {
                    app.run_output.entries().iter().any(|record| {
                        record.kind == RunOutputKind::Error
                            && record.run == Some(run)
                            && record.text.contains(&diagnostic.message)
                    })
                }),
                "actual VM diagnostics must reach the structured error target"
            );
        }
        let errors = app
            .run_output
            .entries()
            .iter()
            .filter(|record| record.kind == RunOutputKind::Error && record.run == Some(run))
            .collect::<Vec<_>>();
        assert!(
            !errors.is_empty(),
            "faults remain observable with both business targets disabled"
        );
        assert!(
            errors
                .iter()
                .any(|record| record.text.contains("division by zero")),
            "actual zero-divisor failure: {:?}",
            errors
        );
        assert_eq!(log_count(&app, "F错误不算业务输出"), 0);
        assert!(ui_screen(&app).is_empty());
        assert!(
            once_screen(&app)
                .iter()
                .all(|item| item.text != "F错误不算业务输出")
        );
        app.stop_application_run();
        frame(&mut app);
        assert_eq!(author(&app, ui), before);
    }
}

#[test]
fn shared_console_remains_interactive_during_exclusive_graph_trial_without_author_writes() {
    let (_temporary, mut app, ui) = empty_ui();
    controls(&mut app, ui);
    let before = author(&app, ui);
    let dock = dock_snapshot(&app);
    let graph = app.project_controller.blueprint_edit_context().unwrap();
    let ready = completion(&mut app);
    app.start_application_graph(graph).unwrap();
    await_prepared(&mut app, ready);
    assert!(has_exclusive_body(&app));
    assert!(app.execute_command_id("view.output-console"));
    frame(&mut app);
    let (_, _, container) = app.tool_view_owner("run-output").unwrap();
    assert_eq!(container, "run-output");
    let auxiliary = app
        .declarative
        .runtime()
        .scene()
        .with_widget(app.ids.workbench, |w| {
            w.as_any()
                .downcast_ref::<Workbench>()
                .unwrap()
                .exclusive_auxiliary_region()
        })
        .unwrap();
    assert!(auxiliary.is_some());
    fn active_contains(widget: &dyn eui::Widget, id: WidgetId) -> bool {
        if !widget.visibility().participates_in_layout() {
            return false;
        }
        if widget.id() == id {
            return true;
        }
        let mut found = false;
        widget.visit_children(&mut |child| found |= active_contains(child, id));
        found
    }
    let log = app.run_output.log_source();
    assert!(active_contains(
        app.declarative.runtime().scene().root(),
        log
    ));
    perform(&mut app, "Button", RuntimeUiAction::Activate);
    assert_eq!(log_count(&app, "按钮验证通过"), 1);
    assert!(app.execute_command_id("view.output-console"));
    frame(&mut app);
    assert!(!active_contains(
        app.declarative.runtime().scene().root(),
        log
    ));
    app.stop_application_run();
    settle(&mut app, None);
    assert!(!has_exclusive_body(&app));
    assert_eq!(log_count(&app, "按钮验证通过"), 1);
    assert_eq!(author(&app, ui), before);
    assert_eq!(dock_snapshot(&app), dock);
}

#[test]
fn host_resize_updates_mask_and_window_before_the_same_input_batch() {
    let (_temporary, mut app, ui) = empty_ui();
    controls(&mut app, ui);
    // Setup uses accepted author Commands. poll_async may later publish them
    // through the independent autosave lane, including while Run/resize is idle.
    // Finish one formal Save before the baseline so this test measures resize,
    // rather than comparing an unpublished snapshot across that publication.
    let saved = app.project_controller.save_project();
    settle(&mut app, Some(saved));
    assert!(!app.project_controller.has_pending_publication());
    let before = author(&app, ui);
    assert!(!before.document.dirty);
    assert!(before.saved_revision.is_some());
    let source = session(&app);
    let history = source.history_state().unwrap();
    let cursor = source.author_cursor().unwrap();
    #[cfg(feature = "memory-authoring-test")]
    assert!(cursor.is_some());
    start_current_ui(&mut app);
    for size in [Vec2::new(1750., 1150.), Vec2::new(600., 400.)] {
        let position = size - Vec2::new(5., 5.);
        let mut collector = input::UiInputCollector::default();
        collector.pointer_moved(position);
        collector.primary_pressed();
        let frame = app.update(&collector.next_frame_with_delta(None, 0.1), size);
        let layer = app
            .declarative
            .runtime()
            .scene()
            .with_widget(app.ids.ui_test_layer, |w| {
                let layer = w
                    .as_any()
                    .downcast_ref::<crate::ui_test_layer::UiTestLayer>()
                    .unwrap();
                let window = layer.window().unwrap();
                (w.bounds(), window.bounds(), window.close_button_bounds())
            })
            .unwrap();
        assert_eq!(layer.0.max, size);
        assert!(layer.1.max.x <= size.x && layer.1.max.y <= size.y);
        assert!(layer.2.min.x >= 0. && layer.2.min.y >= layer.0.min.y);
        assert!(layer.2.max.x <= size.x && layer.2.max.y <= size.y);
        assert!(
            app.declarative
                .runtime()
                .scene()
                .overlay_manager()
                .topmost_blocking(position)
                .is_some()
        );
        app.process_frame(frame, size);
        assert_eq!(author(&app, ui), before);
        assert_eq!(source.history_state().unwrap(), history);
        assert_eq!(source.author_cursor().unwrap(), cursor);
        assert!(app.ui_behavior_test_running());
    }
    app.stop_application_run();
    settle(&mut app, None);
    assert_eq!(author(&app, ui), before);
    assert_eq!(source.history_state().unwrap(), history);
    assert_eq!(source.author_cursor().unwrap(), cursor);
}

fn connect_named(app: &mut CellEditor, from: NodeId, from_name: &str, to: NodeId, to_name: &str) {
    let graph = &app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document;
    let from_index = graph
        .node(from)
        .unwrap()
        .pins()
        .iter()
        .position(|pin| {
            pin.id == from_name && pin.direction == blueprint_editor::PinDirection::Output
        })
        .expect("formal source output");
    let to_index = graph
        .node(to)
        .unwrap()
        .pins()
        .iter()
        .position(|pin| pin.id == to_name && pin.direction == blueprint_editor::PinDirection::Input)
        .expect("formal target input");
    connect(app, from, from_index, to, to_index);
}
fn formal_host_nodes(
    app: &mut CellEditor,
    operation: ::blueprint::HostOperation,
    widget: Option<ui_editor::UiNodeId>,
) -> Vec<NodeId> {
    let context = app.project_controller.blueprint_edit_context().unwrap();
    let before = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|node| node.id)
        .collect::<Vec<_>>();
    let mut arguments = std::collections::BTreeMap::from([(
        "behavior.operation".parse().unwrap(),
        SemanticValue::Text(operation.identifier().into()),
    )]);
    if let Some(widget) = widget {
        arguments.insert(
            "behavior.target".parse().unwrap(),
            SemanticValue::Reference(Box::new(ui_editor::widget_ref(context.asset, widget))),
        );
    }
    let outcome = app.project_controller.apply_behavior_author_request(
        context,
        cell_semantics::SemanticActionRequest {
            request_id: cell_id::SystemIdGenerator.generate(),
            target: blueprint_editor::graph_semantic_ref(context.asset.into_raw(), context.graph),
            operation: "behavior.host_node_create".parse().unwrap(),
            arguments,
            expected_revision: Some(context.document_revision),
            dry_run: false,
        },
        "联合验收：真实控件宿主操作",
    );
    settle(app, Some(outcome));
    app.project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .filter(|node| !before.contains(&node.id))
        .map(|node| node.id)
        .collect()
}

/// The VM changes the temporary model first, then evaluates the lazy getter at Print.
/// Reading author text/value instead would produce a different result.
fn widget_reader_chain(
    app: &mut CellEditor,
    ui: db::AssetId,
    value: bool,
    runtime_marker: &str,
) -> (NodeId, NodeId, ui_editor::UiNodeId) {
    let events = controls(app, ui);
    let tag = if value { "Slider" } else { "Button" };
    let widget = app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .nodes
        .values()
        .find(|node| node.tag == tag)
        .unwrap()
        .id;
    if !value {
        let outcome = app.project_controller.ui_set_properties(vec![
            ui_editor::author_commands::UiPropertyEdit {
                node: widget,
                property: "text".into(),
                value: SemanticValue::Text("AUTHOR-T07-MUST-NOT-BE-PRINTED".into()),
            },
        ]);
        settle(app, Some(outcome));
    }
    let getter_operation = if value {
        ::blueprint::HostOperation::UiGetValue
    } else {
        ::blueprint::HostOperation::UiGetText
    };
    let getter_nodes = formal_host_nodes(app, getter_operation, Some(widget));
    let graph = &app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document;
    let reference = *getter_nodes
        .iter()
        .find(|id| graph.node(**id).unwrap().template == NodeTemplate::GetBinding)
        .unwrap();
    let getter = *getter_nodes
        .iter()
        .find(|id| graph.node(**id).unwrap().template == NodeTemplate::HostQuery)
        .unwrap();
    let setter_operation = if value {
        ::blueprint::HostOperation::UiSetValue
    } else {
        ::blueprint::HostOperation::UiSetText
    };
    let setter = formal_host_nodes(app, setter_operation, None)[0];
    let literal = create_node(
        app,
        if value {
            NodeTemplate::Float
        } else {
            NodeTemplate::String
        },
    );
    property(
        app,
        literal,
        "blueprint.value",
        if value {
            SemanticValue::Number(0.375)
        } else {
            SemanticValue::Text(runtime_marker.into())
        },
    );
    let print = click_print(app);
    configure_print(
        app,
        print,
        "STATIC-PRINT-LITERAL-MUST-NOT-BE-USED",
        false,
        true,
        1.,
    );
    connect_named(app, reference, "out", setter, "target");
    connect_named(app, literal, "value", setter, "value");
    // The original click->Print execution edge is replaced by the same formal Connect command.
    connect_named(app, events.click, "then", setter, "exec");
    connect_named(app, setter, "then", print, "exec");
    connect_named(app, getter, "value", print, "value");
    (events.click, print, widget)
}

#[test]
fn t07_event_once_get_text_and_get_value_read_real_temporary_model_then_release_owner() {
    for value in [false, true] {
        let (_temporary, mut app, ui) = empty_ui();
        let marker = if value { "0.375" } else { "T07-TEMPORARY-TEXT" };
        let (entry, print, _) = widget_reader_chain(&mut app, ui, value, marker);
        let before = author(&app, ui);
        let history = session(&app).history_state().unwrap();
        let dock = dock_snapshot(&app);
        start_once(&mut app, entry);
        await_once_cleanup(&mut app);
        assert_eq!(log_count(&app, marker), 1);
        // The immediate chain can finish while preparation frames are consumed.
        // Its real VM output retains the exact Run/Owner that has now retired.
        let output = app
            .run_output
            .entries()
            .iter()
            .find(|record| record.kind == RunOutputKind::Print && record.text == marker)
            .unwrap();
        let owner = output
            .owner
            .expect("real getter output must retain its invocation owner");
        assert_eq!(output.run, Some(owner.run));
        let retired = owner.into();
        assert_eq!(log_count(&app, "AUTHOR-T07-MUST-NOT-BE-PRINTED"), 0);
        assert_eq!(log_count(&app, "STATIC-PRINT-LITERAL-MUST-NOT-BE-USED"), 0);
        assert!(once_screen(&app).is_empty());
        assert!(ui_screen(&app).is_empty());
        assert!(
            app.automation_runtime_intent(
                "retired T07 getter owner".into(),
                RuntimeIntent::UiObserve { owner: retired }
            )
            .is_err()
        );
        assert_eq!(author(&app, ui), before);
        assert_eq!(session(&app).history_state().unwrap(), history);
        assert_eq!(dock_snapshot(&app), dock);
        assert_main_is_unset(&app);
        assert!(
            app.run_output
                .entries()
                .iter()
                .filter(|record| record.text == marker)
                .all(|record| record.origin.asset == Some(ui)
                    && record
                        .source
                        .as_ref()
                        .is_some_and(|source| source.node == Some(print)))
        );
    }
}

#[test]
fn t07_getter_then_actual_vm_fault_keeps_output_and_cleans_temporary_host() {
    let (_temporary, mut app, ui) = empty_ui();
    let marker = "T07-GETTER-BEFORE-FAULT";
    let (entry, print, _) = widget_reader_chain(&mut app, ui, false, marker);
    let numerator = create_node(&mut app, NodeTemplate::Integer);
    let denominator = create_node(&mut app, NodeTemplate::Integer);
    property(
        &mut app,
        numerator,
        "blueprint.value",
        SemanticValue::Integer(1),
    );
    property(
        &mut app,
        denominator,
        "blueprint.value",
        SemanticValue::Integer(0),
    );
    let divide = create_node(&mut app, NodeTemplate::Divide);
    let fault_print = create_node(&mut app, NodeTemplate::PrintString);
    configure_print(
        &mut app,
        fault_print,
        "T07-FAULT-MUST-NOT-PRINT",
        false,
        false,
        1.,
    );
    connect(&mut app, numerator, 0, divide, 0);
    connect(&mut app, denominator, 0, divide, 1);
    let faulting_delay = create_node(&mut app, NodeTemplate::Delay);
    connect_named(&mut app, print, "then", faulting_delay, "exec");
    connect_named(&mut app, divide, "result", faulting_delay, "duration");
    connect_named(&mut app, faulting_delay, "completed", fault_print, "exec");
    let before = author(&app, ui);
    let history = session(&app).history_state().unwrap();
    start_once(&mut app, entry);
    await_once_cleanup(&mut app);
    assert_eq!(
        log_count(&app, marker),
        1,
        "the real getter executes before the deliberate arithmetic fault"
    );
    assert_eq!(log_count(&app, "T07-FAULT-MUST-NOT-PRINT"), 0);
    assert!(
        app.run_output
            .entries()
            .iter()
            .any(|record| record.kind == RunOutputKind::Error)
    );
    assert_eq!(author(&app, ui), before);
    assert_eq!(session(&app).history_state().unwrap(), history);
}

#[test]
fn t17_same_named_controls_in_two_ui_resources_keep_private_binding_and_runtime_values_separate() {
    let (_temporary, mut app, ui_a) = empty_ui();
    let (entry_a, _, widget_a) = widget_reader_chain(&mut app, ui_a, false, "T17-RUNTIME-A");
    let outcome = app.project_controller.ui_set_properties(vec![
        ui_editor::author_commands::UiPropertyEdit {
            node: widget_a,
            property: "name".into(),
            value: SemanticValue::Text("SameControl".into()),
        },
    ]);
    settle(&mut app, Some(outcome));
    let ui_b = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, ui_b);
    let (entry_b, _, widget_b) = widget_reader_chain(&mut app, ui_b, false, "T17-RUNTIME-B");
    let outcome = app.project_controller.ui_set_properties(vec![
        ui_editor::author_commands::UiPropertyEdit {
            node: widget_b,
            property: "name".into(),
            value: SemanticValue::Text("SameControl".into()),
        },
    ]);
    settle(&mut app, Some(outcome));
    assert_ne!(widget_a, widget_b);
    // The durable foreign-target probe must reach domain validation, not the unpublished gate.
    let saved = app.project_controller.save_project();
    settle(&mut app, Some(saved));
    assert!(!app.project_controller.has_pending_publication());
    let before_a = author(&app, ui_a);
    let before_b = author(&app, ui_b);
    let history = session(&app).history_state().unwrap();
    let context = app.project_controller.blueprint_edit_context().unwrap();
    let rejected = pollster::block_on(session(&app).execute_command_at_revision(
        cell_project::ProjectCommand::ApplySemanticAction {
            asset: ui_b,
            request: cell_semantics::SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: blueprint_editor::graph_semantic_ref(ui_b.into_raw(), context.graph),
                operation: "behavior.host_node_create".parse().unwrap(),
                arguments: std::collections::BTreeMap::from([
                    (
                        "behavior.operation".parse().unwrap(),
                        SemanticValue::Text("ui.get_text".into()),
                    ),
                    (
                        "behavior.target".parse().unwrap(),
                        SemanticValue::Reference(Box::new(ui_editor::widget_ref(ui_a, widget_a))),
                    ),
                ]),
                expected_revision: Some(context.document_revision),
                dry_run: false,
            },
        },
        "T17 reject same-named foreign UI control".into(),
        context.project_revision,
    ));
    let reason = match rejected {
        Err(error) => error.to_string(),
        Ok(result) => {
            assert_eq!(
                result.status,
                cell_project::ProjectCommandStatus::Rejected,
                "foreign target must be rejected by the actual domain: {result:?}"
            );
            result
                .diagnostics
                .iter()
                .map(|diagnostic| diagnostic.message.as_str())
                .collect::<Vec<_>>()
                .join("; ")
        }
    }
    .to_ascii_lowercase();
    assert!(
        reason.contains("foreign")
            || reason.contains("owning")
            || reason.contains("another")
            || reason.contains("owner"),
        "rejection must identify the ownership boundary, not merely a transient Busy/Unsupported result: {reason}"
    );
    assert_eq!(author(&app, ui_a), before_a);
    assert_eq!(author(&app, ui_b), before_b);
    assert_eq!(session(&app).history_state().unwrap(), history);
    for (ui, entry, marker, expected_count) in [
        (ui_a, entry_a, "T17-RUNTIME-A", 1),
        (ui_b, entry_b, "T17-RUNTIME-B", 1),
        (ui_a, entry_a, "T17-RUNTIME-A", 2),
    ] {
        open(&mut app, ui);
        app.set_ui_author_surface(UiAuthorSurface::Logic).unwrap();
        settle(&mut app, None);
        start_once(&mut app, entry);
        await_once_cleanup(&mut app);
        assert_eq!(log_count(&app, marker), expected_count);
        assert_eq!(author(&app, ui_a), before_a);
        assert_eq!(author(&app, ui_b), before_b);
        assert!(
            app.run_output
                .entries()
                .iter()
                .filter(|record| record.text == marker)
                .all(|record| record.origin.asset == Some(ui))
        );
    }
    assert_eq!(session(&app).history_state().unwrap(), history);
    assert_main_is_unset(&app);
}

#[test]
fn t16_control_rename_and_reparent_keep_binding_identity_and_getter_execution() {
    let (_temporary, mut app, ui) = empty_ui();
    let marker = "T16-ORIGINAL-WIDGET-RUNTIME";
    let (entry, _, widget) = widget_reader_chain(&mut app, ui, false, marker);
    let document = app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .clone();
    let targets = document.attachment.as_ref().unwrap().slot.targets.clone();
    let node_ids = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|node| node.id)
        .collect::<Vec<_>>();
    let outcome = app.project_controller.ui_set_properties(vec![
        ui_editor::author_commands::UiPropertyEdit {
            node: widget,
            property: "name".into(),
            value: SemanticValue::Text("RenamedControl".into()),
        },
    ]);
    settle(&mut app, Some(outcome));
    let outcome = app
        .project_controller
        .ui_create_widget("OverlayPanel", None);
    settle(&mut app, Some(outcome));
    let container = app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .nodes
        .values()
        .find(|node| node.tag == "OverlayPanel" && node.id != document.root)
        .unwrap()
        .id;
    let outcome = app
        .project_controller
        .ui_reparent_node(widget, container, 0, true);
    settle(&mut app, Some(outcome));
    let after = app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap();
    assert_eq!(after.nodes[&widget].name, "RenamedControl");
    assert_eq!(after.parent_of(widget), Some(container));
    assert_eq!(after.attachment.as_ref().unwrap().slot.targets, targets);
    assert_eq!(
        app.project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .nodes
            .iter()
            .map(|node| node.id)
            .collect::<Vec<_>>(),
        node_ids
    );
    let before_run = author(&app, ui);
    let history = session(&app).history_state().unwrap();
    start_once(&mut app, entry);
    await_once_cleanup(&mut app);
    assert_eq!(log_count(&app, marker), 1);
    assert_eq!(author(&app, ui), before_run);
    assert_eq!(session(&app).history_state().unwrap(), history);
}
