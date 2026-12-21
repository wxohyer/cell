use super::*;
use crate::blueprint_actions::BlueprintEditContext;
use blueprint_editor::{BlueprintEditor, NodeTemplate};
use cell_semantics::SemanticValue;
use eui::{FontAtlas, Theme, UiValue};
use math::Vec2;
use std::{collections::BTreeMap, sync::Arc};

fn fixture() -> (
    BlueprintViews,
    DeclarativeUi,
    BlueprintNodeInspector,
    Arc<BlueprintEditor>,
    blueprint_editor::NodeId,
    BlueprintEditContext,
) {
    fixture_for(NodeTemplate::Boolean)
}

pub(super) fn fixture_for(
    template: NodeTemplate,
) -> (
    BlueprintViews,
    DeclarativeUi,
    BlueprintNodeInspector,
    Arc<BlueprintEditor>,
    blueprint_editor::NodeId,
    BlueprintEditContext,
) {
    let views = BlueprintViews::new();
    let mut factories = eui::WidgetFactoryRegistry::new();
    views.register_factories(&mut factories).unwrap();
    let xml = format!(
        "<TabView id=\"test-tabs\" selected-key=\"blueprint\">{}</TabView>",
        crate::INSPECTOR_TEMPLATE
    );
    let mut ui = DeclarativeUi::new_with_theme(
        &xml,
        crate::INSPECTOR_STYLES,
        &factories,
        BTreeMap::<String, UiValue>::new(),
        Theme::default(),
        FontAtlas::default(),
    )
    .unwrap();
    let mut graph = BlueprintEditor::new();
    let node = graph.add_node(template, Vec2::new(10., 10.));
    let graph = Arc::new(graph);
    let context = BlueprintEditContext {
        graph: if template == NodeTemplate::InputEvent {
            // The paired event fixture installs its matching declarations below.
            crate::test_support::current_graph(&BlueprintEditor::new())
        } else {
            crate::test_support::current_graph(&graph)
        },
        project: ProjectId::from_bytes([1; 16]).unwrap(),
        asset: AssetId::from_bytes([2; 16]).unwrap(),
        project_revision: cell_project::ProjectRevision::new(1),
        document_revision: 1,
    };
    views.set_edit_context(Some(context), false, false);
    views.sync_author_snapshot(graph.clone(), context, Some(node), "ready".into());
    views.set_selections(&[node], Some(node));
    let mut rows = BlueprintNodeInspector::new(ui.output()).unwrap();
    rows.sync(&mut ui, &views).unwrap();
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(400., 600.), Default::default());
    (views, ui, rows, graph, node, context)
}

pub(super) fn control(rows: &mut BlueprintNodeInspector, field: &str, name: &str) -> WidgetId {
    let key = rows
        .current
        .iter()
        .find(|key| key.field == field)
        .unwrap()
        .clone();
    if name == "blueprint-row-number" {
        return rows.rows.number(&key).unwrap();
    }
    rows.rows.row(&key).unwrap().id(name).unwrap()
}

pub(super) fn group_action(
    rows: &BlueprintNodeInspector,
    group: usize,
    expanded: bool,
) -> UiAction {
    let key = GROUP_KEYS[group].to_owned();
    let kind = if expanded {
        UiActionKind::Expanded
    } else {
        UiActionKind::Collapsed
    };
    UiAction::new(rows.group_controls[group], kind).with_value(UiActionValue::Expansion {
        active_keys: expanded.then(|| key.clone()).into_iter().collect(),
        key,
    })
}

pub(super) fn settle_group_motion(ui: &mut DeclarativeUi) {
    for _ in 0..6 {
        ui.runtime_mut().scene_mut().update(
            Vec2::new(400., 600.),
            eui::UiInput {
                delta_seconds: 0.05,
                ..Default::default()
            },
        );
    }
}

fn bounds(ui: &DeclarativeUi, id: WidgetId) -> math::Rect {
    ui.runtime()
        .scene()
        .with_widget(id, |w| w.bounds())
        .unwrap()
}

fn click_group(ui: &mut DeclarativeUi, group: WidgetId) -> Vec<UiAction> {
    let header = bounds(ui, group).min + Vec2::new(28., 13.);
    let mut events = Vec::new();
    for down in [true, false] {
        events.extend(
            ui.runtime_mut()
                .scene_mut()
                .update(
                    Vec2::new(400., 600.),
                    eui::UiInput {
                        pointer: Some(eui::PointerState {
                            position: header,
                            pressed: down,
                            released: !down,
                        }),
                        pointer_pressed: down,
                        ..Default::default()
                    },
                )
                .actions,
        );
    }
    events
}

fn key_event_definition(
    graph: &BlueprintEditor,
    node: blueprint_editor::NodeId,
    context: BlueprintEditContext,
    binding: blueprint_editor::BlueprintInputEvent,
) -> Arc<blueprint_editor::BlueprintDefinition> {
    use blueprint_editor::{
        BlueprintDefinition, EventDeclaration, EventHandlerDeclaration, GraphDefinition,
        GraphTarget,
    };
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    let GraphTarget::Definition {
        definition,
        graph: graph_id,
    } = context.graph;
    let mut ids = SequenceIdGenerator::new(821_000);
    let mut definition = BlueprintDefinition::new(definition);
    definition.main_event_graph = Some(graph_id);
    definition.graphs.push(GraphDefinition {
        id: graph_id,
        name: "Events".into(),
        locals: Vec::new(),
        data: graph.to_graph_data().unwrap(),
    });
    let phases: &[_] = if graph
        .node(node)
        .is_some_and(|node| node.template == NodeTemplate::InputEvent)
    {
        &[
            blueprint_editor::BlueprintInputPhase::Pressed,
            blueprint_editor::BlueprintInputPhase::Released,
        ]
    } else {
        std::slice::from_ref(&binding.phase)
    };
    for &phase in phases {
        let binding = blueprint_editor::BlueprintInputEvent { phase, ..binding };
        let event = ids.generate();
        definition.events.push(EventDeclaration {
            id: event,
            name: binding.label(),
            host_event: Some(binding.host_event()),
            entry: Some(node),
            parameters: Vec::new(),
        });
        definition.handlers.push(EventHandlerDeclaration {
            id: ids.generate(),
            event,
            graph: graph_id,
            entry: node,
            host_event: binding.host_event(),
            target: None,
        });
    }
    Arc::new(definition)
}

#[test]
fn input_event_device_icons_follow_the_selected_binding_and_clear_without_a_node() {
    use blueprint_editor::{
        BlueprintGesture, BlueprintInput, BlueprintInputEvent, BlueprintInputPhase, BlueprintKey,
        BlueprintMouseButton,
    };
    use cell_icons::builtin::editor::{INPUT_GESTURE, INPUT_KEYBOARD, INPUT_MOUSE};

    let (views, mut ui, mut rows, graph, node, context) = fixture_for(NodeTemplate::InputEvent);
    let icon_id = ui.output().id("blueprint-inspector-icon").unwrap();
    let title_icon = |ui: &DeclarativeUi| {
        ui.runtime()
            .scene()
            .with_widget(icon_id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::Icon>()
                    .unwrap()
                    .icon_ref()
                    .cloned()
            })
            .unwrap()
    };
    let bindings = [
        (
            BlueprintInput::Keyboard(BlueprintKey::Enter),
            INPUT_KEYBOARD,
        ),
        (
            BlueprintInput::Mouse(BlueprintMouseButton::Primary),
            INPUT_MOUSE,
        ),
        (
            BlueprintInput::Gesture(BlueprintGesture::Pinch),
            INPUT_GESTURE,
        ),
    ];
    for (input, icon) in bindings {
        let definition = key_event_definition(
            &graph,
            node,
            context,
            BlueprintInputEvent {
                input,
                phase: BlueprintInputPhase::Pressed,
                modifiers: Default::default(),
            },
        );
        views
            .set_author_metadata_source(context, Some(definition), vec![], None)
            .unwrap();
        rows.sync(&mut ui, &views).unwrap();
        assert_eq!(title_icon(&ui), Some(icon.clone()));
        let choice = control(&mut rows, "input.key", "blueprint-row-choice");
        assert_eq!(
            ui.runtime()
                .scene()
                .with_widget(choice, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<eui::Select>()
                        .unwrap()
                        .selected_group_icon()
                        .cloned()
                })
                .unwrap(),
            Some(icon),
        );
    }
    views.set_selections(&[], None);
    rows.sync(&mut ui, &views).unwrap();
    assert_eq!(title_icon(&ui), None);
}

#[test]
fn input_key_dropdown_groups_filters_and_confirms_once_with_its_own_capability() {
    use crate::blueprint_availability::{BlueprintAvailability, BlueprintOperationState};
    use blueprint_editor::{
        BlueprintEditKind, BlueprintGesture, BlueprintInput, BlueprintInputEvent,
        BlueprintInputPhase, BlueprintKey,
    };
    use input::{UiInputCollector, UiInputKey};

    let (views, mut ui, mut rows, graph, node, context) = fixture_for(NodeTemplate::InputEvent);
    let definition = key_event_definition(
        &graph,
        node,
        context,
        BlueprintInputEvent {
            input: BlueprintInput::Keyboard(BlueprintKey::Enter),
            phase: BlueprintInputPhase::Released,
            modifiers: Default::default(),
        },
    );
    views
        .set_author_metadata_source(context, Some(definition), vec![], None)
        .unwrap();
    let grant = |enabled| {
        views.set_operation_availability(BlueprintAvailability {
            context: Some(context),
            operations: [(
                "blueprint.key_event_set_input".into(),
                BlueprintOperationState {
                    enabled,
                    reason: None,
                },
            )]
            .into(),
            ..Default::default()
        });
    };
    grant(false);
    rows.sync(&mut ui, &views).unwrap();
    let choice = control(&mut rows, "input.key", "blueprint-row-choice");
    let select = |ui: &DeclarativeUi, read: fn(&eui::Select) -> bool| {
        ui.runtime()
            .scene()
            .with_widget(choice, |widget| {
                read(widget.as_any().downcast_ref::<eui::Select>().unwrap())
            })
            .unwrap()
    };
    assert!(!select(&ui, eui::Select::is_enabled));

    grant(true);
    rows.sync(&mut ui, &views).unwrap();
    assert_eq!(
        control(&mut rows, "input.key", "blueprint-row-choice"),
        choice
    );
    assert!(select(&ui, |widget| {
        widget.is_enabled()
            && widget.show_search()
            && widget.popup_row_limit() == Some(8)
            && widget.option_groups()
                == [
                    eui::SelectGroup::new("mouse", "鼠标")
                        .with_icon_ref(cell_icons::builtin::editor::INPUT_MOUSE),
                    eui::SelectGroup::new("gesture", "手势")
                        .with_icon_ref(cell_icons::builtin::editor::INPUT_GESTURE),
                    eui::SelectGroup::new("keyboard", "键盘")
                        .with_icon_ref(cell_icons::builtin::editor::INPUT_KEYBOARD),
                ]
            && widget.options().len() == BlueprintInput::ALL.len()
            && BlueprintInput::ALL.iter().all(|input| {
                let group = match input {
                    BlueprintInput::Keyboard(_) => "keyboard",
                    BlueprintInput::Mouse(_) => "mouse",
                    BlueprintInput::Gesture(_) => "gesture",
                };
                widget
                    .options()
                    .iter()
                    .any(|option| option.label() == input.label() && option.group() == Some(group))
            })
            && widget
                .options()
                .iter()
                .any(|option| Some(option.value()) == widget.value() && option.label() == "Enter")
    }));
    settle_group_motion(&mut ui);
    ui.runtime_mut().focus_widget(choice);
    let mut input = UiInputCollector::default();
    let mut frame = |input: &mut UiInputCollector| {
        let output = ui.runtime_mut().update_with_input(
            Vec2::new(400., 600.),
            &input.next_frame_with_delta(None, 0.),
        );
        for action in &output.actions {
            rows.handle_action(action, &views, &mut ui);
        }
        output.actions
    };
    frame(&mut input);
    input.key_input(UiInputKey::Space, true, false);
    assert!(
        frame(&mut input)
            .iter()
            .any(|action| { action.source == choice && action.kind == UiActionKind::Opened })
    );
    input.key_input(UiInputKey::Space, false, false);
    input.insert_text("Space");
    input.key_input(UiInputKey::Escape, true, false);
    assert!(
        frame(&mut input)
            .iter()
            .any(|action| { action.source == choice && action.kind == UiActionKind::Closed })
    );
    assert!(views.take_edit_actions().is_empty());
    input.key_input(UiInputKey::Escape, false, false);
    input.key_input(UiInputKey::Space, true, false);
    frame(&mut input);
    input.key_input(UiInputKey::Space, false, false);
    input.insert_text("Pinch");
    frame(&mut input);
    assert!(views.take_edit_actions().is_empty());
    input.key_input(UiInputKey::Enter, true, false);
    frame(&mut input);
    let edits = views.take_edit_actions();
    assert_eq!(edits.len(), 1, "{edits:?}");
    assert_eq!(edits[0].context, context);
    assert_eq!(
        edits[0].kind,
        BlueprintEditKind::SetKeyEventInput {
            node,
            input: BlueprintInput::Gesture(BlueprintGesture::Pinch),
        }
    );
    assert_eq!(
        views.node_inspector_frame().unwrap().type_title,
        "InputEvent"
    );
}

#[test]
fn key_event_modifiers_show_author_values_and_confirm_one_checkbox_edit() {
    use crate::blueprint_availability::{BlueprintAvailability, BlueprintOperationState};
    use blueprint_editor::{
        BlueprintEditKind, BlueprintInput, BlueprintInputEvent, BlueprintInputModifiers,
        BlueprintInputPhase, BlueprintKey, KEY_EVENT_SET_MODIFIERS_ACTION,
    };
    use input::{UiInputCollector, UiInputKey};

    let (views, mut ui, mut rows, graph, node, context) = fixture_for(NodeTemplate::BeginPlay);
    let modifier_keys = [
        "input.modifier.command",
        "input.modifier.alt",
        "input.modifier.shift",
        "input.modifier.control",
    ];
    assert!(
        rows.current
            .iter()
            .all(|key| !key.field.starts_with("input."))
    );
    let modifiers = BlueprintInputModifiers {
        shift: true,
        ..Default::default()
    };
    let definition = key_event_definition(
        &graph,
        node,
        context,
        BlueprintInputEvent {
            input: BlueprintInput::Keyboard(BlueprintKey::Enter),
            phase: BlueprintInputPhase::Pressed,
            modifiers,
        },
    );
    views
        .set_author_metadata_source(context, Some(definition), vec![], None)
        .unwrap();
    let grant = |modifier_enabled, input_enabled| {
        views.set_operation_availability(BlueprintAvailability {
            context: Some(context),
            operations: [
                (KEY_EVENT_SET_MODIFIERS_ACTION, modifier_enabled),
                ("blueprint.key_event_set_input", input_enabled),
            ]
            .map(|(operation, enabled)| {
                (
                    operation.into(),
                    BlueprintOperationState {
                        enabled,
                        reason: None,
                    },
                )
            })
            .into(),
            ..Default::default()
        });
    };
    grant(false, true);
    rows.sync(&mut ui, &views).unwrap();
    assert_eq!(
        rows.current
            .iter()
            .filter_map(|key| {
                (rows.rows.group_for.get(key) == Some(&MODIFIERS_GROUP))
                    .then_some(key.field.as_str())
            })
            .collect::<Vec<_>>(),
        modifier_keys,
    );
    let controls = modifier_keys.map(|key| control(&mut rows, key, "blueprint-row-boolean"));
    let select = control(&mut rows, "input.key", "blueprint-row-choice");
    let checkboxes = |ui: &DeclarativeUi| {
        controls.map(|control| {
            ui.runtime()
                .scene()
                .with_widget(control, |widget| {
                    let checkbox = widget.as_any().downcast_ref::<eui::Checkbox>().unwrap();
                    (checkbox.is_checked(), checkbox.is_enabled())
                })
                .unwrap()
        })
    };
    assert_eq!(
        checkboxes(&ui),
        [
            (false, false),
            (false, false),
            (true, false),
            (false, false)
        ]
    );
    grant(true, false);
    rows.sync(&mut ui, &views).unwrap();
    assert_eq!(
        modifier_keys.map(|key| control(&mut rows, key, "blueprint-row-boolean")),
        controls,
    );
    assert_eq!(
        checkboxes(&ui),
        [(false, true), (false, true), (true, true), (false, true)]
    );
    assert_eq!(
        control(&mut rows, "input.key", "blueprint-row-choice"),
        select
    );
    assert_eq!(
        ui.runtime().scene().with_widget(select, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui::Select>()
                .unwrap()
                .is_enabled()
        }),
        Some(false)
    );

    views.set_edit_context(Some(context), true, false);
    rows.sync(&mut ui, &views).unwrap();
    assert!(checkboxes(&ui).iter().all(|(_, enabled)| !enabled));
    views.set_edit_context(Some(context), false, false);
    rows.sync(&mut ui, &views).unwrap();

    settle_group_motion(&mut ui);
    ui.runtime_mut().focus_widget(controls[0]);
    let mut input = UiInputCollector::default();
    for pressed in [true, false] {
        input.key_input(UiInputKey::Space, pressed, false);
        let output = ui.runtime_mut().update_with_input(
            Vec2::new(400., 600.),
            &input.next_frame_with_delta(None, 0.),
        );
        for action in &output.actions {
            rows.handle_action(action, &views, &mut ui);
        }
        if pressed {
            assert!(views.take_edit_actions().is_empty());
        }
    }
    let edits = views.take_edit_actions();
    assert_eq!(edits.len(), 1, "{edits:?}");
    assert_eq!(edits[0].context, context);
    assert_eq!(
        edits[0].kind,
        BlueprintEditKind::SetKeyEventModifiers {
            node,
            modifiers: BlueprintInputModifiers {
                command: true,
                ..modifiers
            },
        }
    );

    let mut graph = graph.as_ref().clone();
    let other = graph.add_node(NodeTemplate::Boolean, Vec2::new(40., 40.));
    views.sync_author_snapshot(Arc::new(graph), context, Some(node), String::new());
    views.set_selections(&[node, other], Some(node));
    rows.sync(&mut ui, &views).unwrap();
    assert!(checkboxes(&ui).iter().all(|(_, enabled)| !enabled));
    rows.handle_action(
        &UiAction::new(controls[0], UiActionKind::ValueChanged)
            .with_value(UiActionValue::Bool(true)),
        &views,
        &mut ui,
    );
    assert!(views.take_edit_actions().is_empty());
}

#[test]
fn collapse_headers_keep_the_native_layout_and_skip_closed_field_subscriptions() {
    let (views, mut ui, mut rows, graph, node, mut context) = fixture_for(NodeTemplate::Float);
    let palette = ui.theme().palette;
    for group in rows.group_controls {
        let style = ui
            .runtime()
            .scene()
            .with_widget(group, |widget| {
                *widget
                    .as_any()
                    .downcast_ref::<eui::Collapse>()
                    .unwrap()
                    .style()
            })
            .unwrap();
        assert_eq!(style.header_height, 30.);
        assert_eq!(style.header_padding, Vec2::new(10., 6.));
        assert_eq!(style.header_background, palette.field);
        assert_eq!(style.header_hover_background, palette.elevated);
        assert_eq!(
            style.body_background,
            math::Color32::from_rgba_unmultiplied(0, 0, 0, 0)
        );
        assert_eq!(style.body_padding, Vec2::ZERO);
    }
    let label = control(&mut rows, "value", "blueprint-row-label");
    let input = control(&mut rows, "value", "blueprint-row-text");
    assert!((24. ..=26.).contains(&bounds(&ui, input).height()));
    assert!(bounds(&ui, label).max.x <= bounds(&ui, input).min.x);

    let parameters = rows.group_controls[PARAMETERS_GROUP];
    let events = click_group(&mut ui, parameters);
    assert!(
        events
            .iter()
            .any(|action| action.source == parameters && action.kind == UiActionKind::Collapsed)
    );
    for action in &events {
        rows.handle_action(action, &views, &mut ui);
    }
    assert!(!rows.expanded[PARAMETERS_GROUP]);
    assert!(!rows.bindings.contains_key(&Field::Value));

    let title = control(&mut rows, "title", "blueprint-row-text");
    let before = rows.work();
    let mut changed = (*graph).clone();
    changed.node_mut(node).unwrap().property = blueprint_editor::NodeProperty::Float(3.);
    context.document_revision += 1;
    views.set_edit_context(Some(context), false, false);
    views.sync_author_snapshot(Arc::new(changed), context, Some(node), String::new());
    rows.sync(&mut ui, &views).unwrap();
    assert_eq!(rows.work(), before);
    assert_eq!(control(&mut rows, "title", "blueprint-row-text"), title);

    rows.handle_action(
        &group_action(&rows, PARAMETERS_GROUP, true),
        &views,
        &mut ui,
    );
    let shown = control(&mut rows, "value", "blueprint-row-text");
    assert_eq!(
        ui.runtime().scene().with_widget(shown, |w| w
            .as_any()
            .downcast_ref::<eui::TextInput>()
            .unwrap()
            .text()
            .to_owned()),
        Some("3".into())
    );
    rows.handle_action(&group_action(&rows, 0, false), &views, &mut ui);
    assert!(!rows.bindings.contains_key(&Field::Title));
    assert_eq!(control(&mut rows, "value", "blueprint-row-text"), shown);
    assert!(views.take_edit_actions().is_empty());
}

#[test]
fn advanced_collapse_keeps_text_and_ime_drafts_until_explicit_cancel() {
    let (views, mut ui, mut rows, graph, node, _) = fixture_for(NodeTemplate::PrintString);
    rows.handle_action(&group_action(&rows, ADVANCED_GROUP, true), &views, &mut ui);
    settle_group_motion(&mut ui);
    let x = control(&mut rows, "print.key", "blueprint-row-text");
    ui.runtime_mut().scene_mut().request_focus(x);
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(400., 600.), Default::default());
    ui.runtime_mut().scene_mut().with_widget_mut(x, |widget| {
        let input = widget
            .as_any_mut()
            .downcast_mut::<eui::TextInput>()
            .unwrap();
        input.set_text("123");
        input.update_interaction(eui::EventState {
            focus: true,
            text_edit: Some(eui::TextEditState {
                preedit: Some("拼音".into()),
                ..Default::default()
            }),
            ..Default::default()
        });
    });
    rows.sync(&mut ui, &views).unwrap();
    assert!(rows.has_unconfirmed_draft(ui.runtime().scene()));
    let events = click_group(&mut ui, rows.group_controls[ADVANCED_GROUP]);
    for action in &events {
        rows.handle_action(action, &views, &mut ui);
    }
    assert_eq!(ui.runtime().scene().focused_widget(), Some(x));
    assert!(views.take_edit_actions().is_empty());
    rows.handle_action(&group_action(&rows, ADVANCED_GROUP, false), &views, &mut ui);
    assert!(rows.expanded[ADVANCED_GROUP]);
    assert_eq!(rows.current.len(), 12);
    assert!(views.take_edit_actions().is_empty());
    assert_eq!(graph.node(node).unwrap().position.x, 10.);
    assert!(rows.cancel_focused_draft(&mut ui, &views));
    assert!(!rows.has_unconfirmed_draft(ui.runtime().scene()));
    rows.handle_action(&group_action(&rows, ADVANCED_GROUP, false), &views, &mut ui);
    assert_eq!(rows.current.len(), 7);
    assert!(views.take_edit_actions().is_empty());
}

#[test]
fn common_print_properties_stay_within_seven_and_advanced_toggle_is_view_only() {
    let (views, mut ui, mut rows, graph, node, context) = fixture_for(NodeTemplate::PrintString);
    assert_eq!(rows.current.len(), 7);
    assert!(rows.current.iter().all(|key| !matches!(
        key.field.as_str(),
        "position.x" | "position.y" | "size.width" | "size.height" | "print.key"
    )));
    assert!(rows.handle_action(&group_action(&rows, ADVANCED_GROUP, true), &views, &mut ui));
    assert_eq!(rows.current.len(), 12);
    assert!(views.take_edit_actions().is_empty());
    assert_eq!(views.inspector_snapshot().unwrap().fields.len(), 12);
    assert!(rows.handle_action(&group_action(&rows, ADVANCED_GROUP, false), &views, &mut ui));
    assert_eq!(rows.current.len(), 7);
    assert!(views.take_edit_actions().is_empty());
    assert!(rows.handle_action(&group_action(&rows, ADVANCED_GROUP, true), &views, &mut ui));
    views.set_selections(&[], None);
    rows.sync(&mut ui, &views).unwrap();
    views.sync_author_snapshot(graph, context, Some(node), "ready".into());
    views.set_selections(&[node], Some(node));
    rows.sync(&mut ui, &views).unwrap();
    assert_eq!(rows.current.len(), 7);
    assert!(!rows.expanded[ADVANCED_GROUP]);
}

#[test]
fn retained_reference_selector_uses_typed_declarations_and_rejects_text_or_stale_keys() {
    use blueprint_editor::{
        AuthorValue, BlueprintDefinition, GraphDefinition, GraphTarget, PinType,
        VariableDeclaration,
    };
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    let (views, mut ui, mut rows, graph, node, original) = fixture_for(NodeTemplate::GetVariable);
    let mut ids = SequenceIdGenerator::new(870_000);
    let mut definition = BlueprintDefinition::new(ids.generate());
    let graph_id = ids.generate();
    definition.graphs = vec![GraphDefinition {
        locals: Vec::new(),
        id: graph_id,
        name: "main".into(),
        data: graph.to_graph_data().unwrap(),
    }];
    let variable = ids.generate();
    definition.variables = vec![VariableDeclaration {
        id: variable,
        name: "count".into(),
        data_type: PinType::Integer,
        default: AuthorValue::Integer(0),
    }];
    let context = BlueprintEditContext {
        graph: GraphTarget::Definition {
            definition: definition.id,
            graph: graph_id,
        },
        ..original
    };
    views.set_edit_context(Some(context), false, false);
    views.sync_author_snapshot(graph.clone(), context, Some(node), String::new());
    let metadata = crate::inspector_metadata::BlueprintInspectorMetadata::new(
        context,
        Arc::new(definition),
        vec![],
    )
    .unwrap();
    views.set_author_metadata(Some(metadata.clone())).unwrap();
    rows.sync(&mut ui, &views).unwrap();
    let control = control(&mut rows, "symbol", "blueprint-row-choice");
    let keys = ui
        .runtime()
        .scene()
        .with_widget(control, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui::Select>()
                .unwrap()
                .options()
                .iter()
                .map(|option| (option.value().to_owned(), option.label().to_owned()))
                .collect::<Vec<_>>()
        })
        .unwrap();
    assert_eq!(keys.len(), 2);
    let count_key = &keys.iter().find(|(_, label)| label == "count").unwrap().0;
    assert_ne!(*count_key, variable.to_string());
    assert!(
        rows.handle_action(
            &UiAction::new(control, UiActionKind::Submitted)
                .with_value(UiActionValue::Text(variable.to_string())),
            &views,
            &mut ui
        )
    );
    assert!(views.take_edit_actions().is_empty());
    views.set_author_metadata(None).unwrap();
    views.set_author_metadata(Some(metadata)).unwrap();
    rows.sync(&mut ui, &views).unwrap();
    let stale = UiAction::new(control, UiActionKind::SelectionChanged).with_value(
        UiActionValue::Selection {
            index: 0,
            key: Some(UiSelectionKey::Text(count_key.clone())),
        },
    );
    assert!(rows.handle_action(&stale, &views, &mut ui));
    assert!(views.take_edit_actions().is_empty());
    let snapshot = views.inspector_snapshot().unwrap();
    let choice = &snapshot
        .choices
        .iter()
        .find(|(field, _)| *field == Field::Symbol)
        .unwrap()
        .1
        .iter()
        .find(|choice| choice.label == "count")
        .unwrap();
    assert!(rows.handle_action(
        &UiAction::new(control, UiActionKind::SelectionChanged).with_value(
            UiActionValue::Selection {
                index: 0,
                key: Some(UiSelectionKey::Text(choice.key.clone()))
            }
        ),
        &views,
        &mut ui
    ));
    let actions = views.take_edit_actions();
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].context, context);
    assert!(
        matches!(&actions[0].kind,blueprint_editor::BlueprintEditKind::SetProperty{value,..} if value==&choice.value)
    );
    assert!(matches!(
        graph.node(node).unwrap().property,
        blueprint_editor::NodeProperty::Variable(None)
    ));
}

#[test]
fn focused_unchanged_text_is_not_a_draft_but_text_and_ime_are() {
    let (views, mut ui, mut rows, _, _, _) = fixture();
    let title = control(&mut rows, "title", "blueprint-row-text");
    ui.runtime_mut().scene_mut().request_focus(title);
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(400., 600.), Default::default());
    assert!(!rows.has_unconfirmed_draft(ui.runtime().scene()));
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut(title, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap()
                .update_interaction(eui::EventState {
                    focus: true,
                    text_edit: Some(eui::TextEditState {
                        preedit: Some("拼音".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                })
        });
    assert!(rows.has_unconfirmed_draft(ui.runtime().scene()));
    assert!(rows.cancel_focused_draft(&mut ui, &views));
    assert!(!rows.has_unconfirmed_draft(ui.runtime().scene()));
    assert!(
        ui.runtime()
            .scene()
            .with_widget(title, |widget| widget
                .as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .preedit()
                .is_empty())
            .unwrap()
    );
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut(title, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap()
                .set_text("Changed")
        });
    assert!(rows.has_unconfirmed_draft(ui.runtime().scene()));
    rows.handle_action(
        &UiAction::new(title, UiActionKind::Submitted)
            .with_value(UiActionValue::Text("Changed".into())),
        &views,
        &mut ui,
    );
    assert!(
        !rows.has_unconfirmed_draft(ui.runtime().scene()),
        "unknown confirmed submission is not an unconfirmed buffer"
    );
}

#[test]
fn display_transition_cancels_unconfirmed_text_without_requesting_content_focus() {
    let (views, mut ui, mut rows, graph, node, _) = fixture_for(NodeTemplate::Float);
    let title = control(&mut rows, "title", "blueprint-row-text");
    ui.runtime_mut().scene_mut().request_focus(title);
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(400., 600.), Default::default());
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut(title, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap()
                .set_text("Unconfirmed");
        });
    rows.handle_action(
        &UiAction::new(title, UiActionKind::ValueChanged)
            .with_value(UiActionValue::Text("Unconfirmed".into())),
        &views,
        &mut ui,
    );
    assert!(rows.has_unconfirmed_draft(ui.runtime().scene()));
    let focused = ui.runtime().scene().focused_widget();
    let window_focused = ui.runtime().scene().is_window_focused();
    let author_title = graph.node(node).unwrap().title.clone();
    assert!(rows.cancel_focused_draft_for_transition(&mut ui, &views));
    assert!(!rows.has_unconfirmed_draft(ui.runtime().scene()));
    assert_eq!(ui.runtime().scene().focused_widget(), focused);
    assert_eq!(ui.runtime().scene().is_window_focused(), window_focused);
    assert_eq!(
        ui.runtime().scene().with_widget(title, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .text()
                .to_owned()
        }),
        Some(author_title),
    );
    assert!(views.take_edit_actions().is_empty());
    assert!(rows.draft_leases.is_empty());

    let size = Vec2::new(400., 600.);
    let frame = ui.runtime_mut().scene_mut().update_with_event(
        size,
        Default::default(),
        eui::UiEventKind::Text(eui::UiTextEvent {
            text: "后续".into(),
        }),
    );
    for action in &frame.actions {
        rows.handle_action(action, &views, &mut ui);
    }
    assert!(rows.has_unconfirmed_draft(ui.runtime().scene()));
    assert!(views.take_edit_actions().is_empty());

    let other = control(&mut rows, "value", "blueprint-row-text");
    ui.runtime_mut().scene_mut().request_focus(other);
    let frame = ui
        .runtime_mut()
        .scene_mut()
        .update(size, Default::default());
    for action in &frame.actions {
        rows.handle_action(action, &views, &mut ui);
    }
    assert!(
        matches!(views.take_edit_actions().as_slice(), [edit] if matches!(
            &edit.kind, blueprint_editor::BlueprintEditKind::SetProperty {
                node: target, name, value: SemanticValue::Text(value),
            } if *target == node && name == "blueprint.title" && value.ends_with("后续")
        ))
    );
}

#[test]
fn cancel_unconfirmed_text_restores_author_and_suppresses_only_the_cancelled_blur() {
    let (views, mut ui, mut rows, graph, node, _) = fixture_for(NodeTemplate::Float);
    let title = control(&mut rows, "title", "blueprint-row-text");
    let other = control(&mut rows, "value", "blueprint-row-text");
    ui.runtime_mut().scene_mut().request_focus(title);
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(400., 600.), Default::default());
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut(title, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap()
                .set_text("Unconfirmed")
        });
    rows.handle_action(
        &UiAction::new(title, UiActionKind::ValueChanged)
            .with_value(UiActionValue::Text("Unconfirmed".into())),
        &views,
        &mut ui,
    );
    assert!(rows.cancel_focused_draft(&mut ui, &views));
    assert!(rows.draft_leases.is_empty());
    assert!(views.take_edit_actions().is_empty());
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(title, |widget| widget
                .as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .text()
                .to_owned())
            .unwrap(),
        graph.node(node).unwrap().title
    );
    ui.runtime_mut().scene_mut().request_focus(other);
    let frame = ui
        .runtime_mut()
        .scene_mut()
        .update(Vec2::new(400., 600.), Default::default());
    assert!(
        !frame
            .actions
            .iter()
            .any(|action| action.source == title && action.kind == UiActionKind::Submitted)
    );
    assert!(views.take_edit_actions().is_empty());
}

#[test]
fn cancelling_text_preserves_unknown_submission_and_late_author_delivery() {
    let (views, mut ui, mut rows, graph, node, context) = fixture();
    let title = control(&mut rows, "title", "blueprint-row-text");
    ui.runtime_mut().scene_mut().request_focus(title);
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(400., 600.), Default::default());
    rows.handle_action(
        &UiAction::new(title, UiActionKind::Submitted)
            .with_value(UiActionValue::Text("Confirmed".into())),
        &views,
        &mut ui,
    );
    assert!(rows.cancel_focused_draft(&mut ui, &views));
    assert_eq!(
        views.inspector_snapshot().unwrap().pending,
        Some((Field::Title, "Confirmed".into()))
    );
    let edits = views.take_edit_actions();
    assert_eq!(
        edits.len(),
        1,
        "cancellation cannot drop an unknown or queued submission"
    );
    views.move_submission_result(&edits[0], true);
    assert!(rows.cancel_focused_draft(&mut ui, &views));
    assert!(views.inspector_snapshot().unwrap().pending.is_some());
    let mut delivered = (*graph).clone();
    delivered.node_mut(node).unwrap().title = "Confirmed".into();
    let after = BlueprintEditContext {
        document_revision: 2,
        project_revision: cell_project::ProjectRevision::new(2),
        ..context
    };
    views.set_edit_context(Some(after), false, false);
    views.sync_author_snapshot(Arc::new(delivered), after, Some(node), "Applied".into());
    rows.sync(&mut ui, &views).unwrap();
    assert!(views.inspector_snapshot().unwrap().pending.is_none());
    assert!(views.take_edit_actions().is_empty());
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(title, |widget| widget
                .as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .text()
                .to_owned())
            .unwrap(),
        "Confirmed"
    );
}

#[test]
fn declared_title_and_boolean_use_one_author_intent_each() {
    let (views, mut ui, mut rows, graph, node, _) = fixture();
    let title = control(&mut rows, "title", "blueprint-row-text");
    let enabled = control(&mut rows, "enabled", "blueprint-row-boolean");
    assert!(views.begin_rename(ui.runtime_mut().scene_mut()));
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(400., 600.), Default::default());
    assert_eq!(ui.runtime().scene().focused_widget(), Some(title));
    assert!(
        rows.handle_action(
            &UiAction::new(title, UiActionKind::Submitted)
                .with_value(UiActionValue::Text("Renamed".into())),
            &views,
            &mut ui,
        )
    );
    let edits = views.take_edit_actions();
    assert!(matches!(edits.as_slice(), [edit]
            if matches!(&edit.kind, blueprint_editor::BlueprintEditKind::SetProperty {
                node: target, name, value: SemanticValue::Text(value)
            } if *target == node && name == "blueprint.title" && value == "Renamed")));
    assert_eq!(
        graph.node(node).unwrap().title,
        NodeTemplate::Boolean.title()
    );
    // 第二次编辑不能越过尚未确认的作者命令。
    assert!(rows.handle_action(
        &UiAction::new(enabled, UiActionKind::ValueChanged).with_value(UiActionValue::Bool(false)),
        &views,
        &mut ui,
    ));
    assert!(views.take_edit_actions().is_empty());

    let (views, mut ui, mut rows, graph, node, _) = fixture();
    let enabled = control(&mut rows, "enabled", "blueprint-row-boolean");
    assert!(rows.handle_action(
        &UiAction::new(enabled, UiActionKind::ValueChanged).with_value(UiActionValue::Bool(false)),
        &views,
        &mut ui,
    ));
    let edits = views.take_edit_actions();
    assert!(matches!(edits.as_slice(), [edit]
            if matches!(&edit.kind, blueprint_editor::BlueprintEditKind::SetProperty {
                node: target, name, value: SemanticValue::Bool(false)
            } if *target == node && name == "blueprint.enabled")));
    assert!(graph.node(node).unwrap().enabled);
}

#[test]
fn graph_switch_never_retargets_an_old_inspector_source_before_or_after_reconcile() {
    let (views, mut ui, mut rows, graph, node, a) = fixture();
    let title = control(&mut rows, "title", "blueprint-row-text");
    let b = BlueprintEditContext {
        graph: blueprint_editor::GraphTarget::Definition {
            definition: blueprint_editor::DefinitionId::from_bytes([9; 16]).unwrap(),
            graph: blueprint_editor::GraphId::from_bytes([10; 16]).unwrap(),
        },
        ..a
    };
    views.set_edit_context(Some(b), false, false);
    views.sync_author_snapshot(graph, b, Some(node), "b".into());
    let action = UiAction::new(title, UiActionKind::Submitted)
        .with_value(UiActionValue::Text("old draft".into()));
    assert!(rows.handle_action(&action, &views, &mut ui));
    assert!(views.take_edit_actions().is_empty());
    rows.sync(&mut ui, &views).unwrap();
    assert_ne!(control(&mut rows, "title", "blueprint-row-text"), title);
    assert!(!rows.handle_action(&action, &views, &mut ui));
    assert!(views.take_edit_actions().is_empty());
}
#[test]
fn ordinary_author_revision_keeps_title_widget_and_edit_buffer() {
    let (views, mut ui, mut rows, graph, node, context) = fixture();
    let title = control(&mut rows, "title", "blueprint-row-text");
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut(title, |widget| {
            let input = widget
                .as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap();
            input.set_text("local draft");
            input.set_cursor(3);
        });
    ui.runtime_mut().scene_mut().request_focus(title);
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(400., 600.), Default::default());
    let newer = BlueprintEditContext {
        project_revision: cell_project::ProjectRevision::new(2),
        document_revision: 2,
        ..context
    };
    views.set_edit_context(Some(newer), false, false);
    views.sync_author_snapshot(graph, newer, Some(node), "updated".into());
    rows.sync(&mut ui, &views).unwrap();
    assert_eq!(control(&mut rows, "title", "blueprint-row-text"), title);
    let (text, cursor) = ui
        .runtime()
        .scene()
        .with_widget(title, |widget| {
            let input = widget.as_any().downcast_ref::<eui::TextInput>().unwrap();
            (input.text().to_owned(), input.cursor())
        })
        .unwrap();
    assert_eq!(text, "local draft");
    assert_eq!(cursor, 3);
}

#[test]
fn real_checkbox_pointer_emits_one_field_command() {
    let (views, mut ui, mut rows, graph, node, _) = fixture();
    let checkbox = control(&mut rows, "enabled", "blueprint-row-boolean");
    let rect = ui
        .runtime()
        .scene()
        .with_widget(checkbox, |w| w.bounds())
        .unwrap();
    assert!(rect.width() > 0. && rect.height() > 0.);
    let point = (rect.min + rect.max) * 0.5;
    for kind in [eui::PointerEventKind::Down, eui::PointerEventKind::Up] {
        let frame = ui.runtime_mut().scene_mut().update(
            Vec2::new(400., 600.),
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position: point,
                    pressed: kind == eui::PointerEventKind::Down,
                    released: kind == eui::PointerEventKind::Up,
                }),
                pointer_pressed: kind == eui::PointerEventKind::Down,
                ..Default::default()
            },
        );
        for action in &frame.actions {
            rows.handle_action(action, &views, &mut ui);
        }
    }
    let edits = views.take_edit_actions();
    assert!(matches!(edits.as_slice(), [edit]
            if matches!(&edit.kind, blueprint_editor::BlueprintEditKind::SetProperty {
                node: target, name, value: SemanticValue::Bool(false)
            } if *target == node && name == "blueprint.enabled")));
    assert!(graph.node(node).unwrap().enabled);
}

#[test]
fn real_title_input_submits_once_after_local_text_edit() {
    let (views, mut ui, mut rows, graph, node, _) = fixture();
    assert!(views.begin_rename(ui.runtime_mut().scene_mut()));
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(400., 600.), Default::default());
    let text_frame = ui.runtime_mut().scene_mut().update_with_event(
        Vec2::new(400., 600.),
        Default::default(),
        eui::UiEventKind::Text(eui::UiTextEvent {
            text: "Renamed".into(),
        }),
    );
    for action in &text_frame.actions {
        rows.handle_action(action, &views, &mut ui);
    }
    assert!(views.take_edit_actions().is_empty());
    let submit_frame = ui.runtime_mut().scene_mut().update_with_event(
        Vec2::new(400., 600.),
        Default::default(),
        eui::UiEventKind::Key(eui::UiKeyEvent {
            key: eui::UiKey::Enter,
            repeat_count: 1,
            modifiers: Default::default(),
        }),
    );
    for action in &submit_frame.actions {
        rows.handle_action(action, &views, &mut ui);
    }
    let edits = views.take_edit_actions();
    assert!(matches!(edits.as_slice(), [edit]
            if matches!(&edit.kind, blueprint_editor::BlueprintEditKind::SetProperty {
                node: target, name, value: SemanticValue::Text(value)
            } if *target == node && name == "blueprint.title" && value == "Renamed")));
    assert_eq!(
        graph.node(node).unwrap().title,
        NodeTemplate::Boolean.title()
    );
}

#[test]
fn boolean_pin_value_is_a_checkbox_and_invalid_title_is_not_submitted() {
    let (views, mut ui, mut rows, _, node, _) = fixture();
    let value = control(&mut rows, "value", "blueprint-row-boolean");
    assert!(rows.handle_action(
        &UiAction::new(value, UiActionKind::ValueChanged).with_value(UiActionValue::Bool(false)),
        &views,
        &mut ui,
    ));
    let edits = views.take_edit_actions();
    assert!(matches!(edits.as_slice(), [edit]
            if matches!(&edit.kind, blueprint_editor::BlueprintEditKind::SetProperty {
                node: target, name, value: SemanticValue::Bool(false)
            } if *target == node && name == "blueprint.value")));

    let (views, mut ui, mut rows, _, _, _) = fixture();
    let title = control(&mut rows, "title", "blueprint-row-text");
    assert!(rows.handle_action(
        &UiAction::new(title, UiActionKind::Submitted).with_value(UiActionValue::Text("  ".into())),
        &views,
        &mut ui,
    ));
    assert!(views.take_edit_actions().is_empty());
    assert!(
        ui.runtime()
            .scene()
            .with_widget(title, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::TextInput>()
                    .unwrap()
                    .error()
                    .is_some()
            })
            .unwrap()
    );
}

#[test]
fn text_draft_keeps_its_original_revision_and_rejects_a_late_submit() {
    let (views, mut ui, mut rows, graph, node, context) = fixture();
    let title = control(&mut rows, "title", "blueprint-row-text");
    assert!(
        rows.handle_action(
            &UiAction::new(title, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Text("local".into())),
            &views,
            &mut ui,
        )
    );
    ui.runtime_mut().scene_mut().request_focus(title);
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(400., 600.), Default::default());
    let newer = BlueprintEditContext {
        project_revision: cell_project::ProjectRevision::new(2),
        document_revision: 2,
        ..context
    };
    let mut changed = (*graph).clone();
    changed.node_mut(node).unwrap().title = "remote".into();
    views.set_edit_context(Some(newer), false, false);
    views.sync_author_snapshot(Arc::new(changed), newer, Some(node), "updated".into());
    rows.sync(&mut ui, &views).unwrap();
    assert!(
        rows.handle_action(
            &UiAction::new(title, UiActionKind::Submitted)
                .with_value(UiActionValue::Text("local".into())),
            &views,
            &mut ui,
        )
    );
    assert!(views.take_edit_actions().is_empty());
    assert!(
        ui.runtime()
            .scene()
            .with_widget(title, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::TextInput>()
                    .unwrap()
                    .error()
                    .is_some()
            })
            .unwrap()
    );
}

#[test]
fn command_context_ahead_of_author_snapshot_cannot_edit_old_fields() {
    let (views, mut ui, mut rows, _, _, context) = fixture();
    let enabled = control(&mut rows, "enabled", "blueprint-row-boolean");
    let newer = BlueprintEditContext {
        project_revision: cell_project::ProjectRevision::new(2),
        document_revision: 2,
        ..context
    };
    views.set_edit_context(Some(newer), false, false);
    assert!(!views.inspector_snapshot().unwrap().editable);
    assert!(rows.handle_action(
        &UiAction::new(enabled, UiActionKind::ValueChanged).with_value(UiActionValue::Bool(false)),
        &views,
        &mut ui,
    ));
    assert!(views.take_edit_actions().is_empty());
}

#[test]
fn theme_change_retains_field_identity_and_the_focused_text_buffer() {
    let (_, mut ui, mut rows, _, _, _) = fixture();
    let title = control(&mut rows, "title", "blueprint-row-text");
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut(title, |widget| {
            let input = widget
                .as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap();
            input.set_text("draft");
            input.set_cursor(2);
        });
    ui.runtime_mut().scene_mut().request_focus(title);
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(400., 600.), Default::default());
    let mut outputs = rows.outputs_mut();
    ui.set_theme_with_mounted_outputs(Theme::light(), &mut outputs)
        .unwrap();
    drop(outputs);
    let scroll = ui.output().id("blueprint-inspector-scroll").unwrap();
    assert_eq!(
        ui.runtime().scene().with_widget(scroll, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui::widgets::ScrollView>()
                .unwrap()
                .style()
                .background
        }),
        Some(Some(math::Color32::transparent())),
    );
    assert_eq!(control(&mut rows, "title", "blueprint-row-text"), title);
    let (text, cursor) = ui
        .runtime()
        .scene()
        .with_widget(title, |widget| {
            let input = widget.as_any().downcast_ref::<eui::TextInput>().unwrap();
            (input.text().to_owned(), input.cursor())
        })
        .unwrap();
    assert_eq!(text, "draft");
    assert_eq!(cursor, 2);
}

#[test]
fn removed_node_row_cannot_submit_into_a_new_selection() {
    let (views, mut ui, mut rows, graph, _, context) = fixture();
    let old_title = control(&mut rows, "title", "blueprint-row-text");
    let mut updated = (*graph).clone();
    let second = updated.add_node(NodeTemplate::Float, Vec2::new(20., 20.));
    views.sync_author_snapshot(Arc::new(updated), context, Some(second), "second".into());
    views.set_selections(&[second], Some(second));
    rows.sync(&mut ui, &views).unwrap();
    assert_ne!(control(&mut rows, "title", "blueprint-row-text"), old_title);
    assert!(
        !rows.handle_action(
            &UiAction::new(old_title, UiActionKind::Submitted)
                .with_value(UiActionValue::Text("stale".into())),
            &views,
            &mut ui,
        )
    );
    assert!(views.take_edit_actions().is_empty());
}

#[test]
fn horizontal_move_reads_only_visible_x_and_keeps_every_control_mounted() {
    let (views, mut ui, mut inspector, graph, node, mut context) = fixture_for(NodeTemplate::Float);
    let mut graph = (*graph).clone();
    for expanded in [false, true] {
        if expanded {
            inspector.handle_action(
                &group_action(&inspector, ADVANCED_GROUP, true),
                &views,
                &mut ui,
            );
            // 在折叠区展开和行挂载结束后测量，避免把首次布局记到 X 的更新。
            settle_group_motion(&mut ui);
        }
        let y_id = expanded.then(|| control(&mut inspector, "position.y", "blueprint-row-number"));
        let title = control(&mut inspector, "title", "blueprint-row-text");
        let before = inspector.work();
        let writes = inspector.widget_writes;
        let layouts = inspector.layout_requests;
        graph.node_mut(node).unwrap().position.x += 30.;
        context.project_revision =
            cell_project::ProjectRevision::new(context.project_revision.value() + 1);
        context.document_revision += 1;
        views.set_edit_context(Some(context), false, false);
        views.sync_author_snapshot(
            Arc::new(graph.clone()),
            context,
            Some(node),
            "move accepted".into(),
        );
        inspector.sync(&mut ui, &views).unwrap();
        let after = inspector.work();
        assert_eq!(after.values - before.values, u64::from(expanded));
        assert_eq!(inspector.widget_writes - writes, u64::from(expanded));
        assert_eq!(inspector.layout_requests, layouts);
        assert_eq!(
            (after.reconciles, after.rows_created, after.rows_removed),
            (before.reconciles, before.rows_created, before.rows_removed)
        );
        assert_eq!(
            control(&mut inspector, "title", "blueprint-row-text"),
            title
        );
        if let Some(id) = y_id {
            assert_eq!(
                control(&mut inspector, "position.y", "blueprint-row-number"),
                id
            );
        }
    }
}

#[test]
fn inspector_tracks_width_independently_and_renaming_keeps_the_type_heading() {
    let (views, mut ui, mut inspector, graph, node, mut context) =
        fixture_for(NodeTemplate::PrintString);
    inspector.handle_action(
        &group_action(&inspector, ADVANCED_GROUP, true),
        &views,
        &mut ui,
    );
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(400., 600.), Default::default());
    let width = control(&mut inspector, "size.width", "blueprint-row-number");
    let height = control(&mut inspector, "size.height", "blueprint-row-number");
    let before = inspector.work();
    let writes = inspector.widget_writes;
    let mut graph = (*graph).clone();
    graph.node_mut(node).unwrap().size.x = 301.5;
    context.document_revision += 1;
    views.set_edit_context(Some(context), false, false);
    views.sync_author_snapshot(Arc::new(graph.clone()), context, Some(node), String::new());
    inspector.sync(&mut ui, &views).unwrap();
    assert_eq!(inspector.work().values - before.values, 1);
    assert_eq!(inspector.widget_writes - writes, 1);
    assert_eq!(
        control(&mut inspector, "size.width", "blueprint-row-number"),
        width
    );
    assert_eq!(
        control(&mut inspector, "size.height", "blueprint-row-number"),
        height
    );
    assert_eq!(
        ui.runtime().scene().with_widget(width, |w| {
            w.as_any()
                .downcast_ref::<eui::InputNumber>()
                .unwrap()
                .value()
        }),
        Some(301.5)
    );
    graph.node_mut(node).unwrap().title = "运行反馈".into();
    context.document_revision += 1;
    views.set_edit_context(Some(context), false, false);
    views.sync_author_snapshot(Arc::new(graph), context, Some(node), String::new());
    inspector.sync(&mut ui, &views).unwrap();
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(inspector.title, |w| {
                w.as_any()
                    .downcast_ref::<eui::Label>()
                    .unwrap()
                    .text()
                    .to_owned()
            })
            .as_deref(),
        Some("Print String")
    );
}

#[test]
fn equivalent_coordinate_input_finishes_without_a_command_or_pending_draft() {
    let (views, mut ui, mut inspector, _, _, _) = fixture();
    inspector.handle_action(
        &group_action(&inspector, ADVANCED_GROUP, true),
        &views,
        &mut ui,
    );
    let x = control(&mut inspector, "position.x", "blueprint-row-number");
    for kind in [UiActionKind::EditStarted, UiActionKind::EditConfirmed] {
        inspector.handle_action(
            &UiAction::new(x, kind).with_value(UiActionValue::Number(10.)),
            &views,
            &mut ui,
        );
    }
    inspector.sync(&mut ui, &views).unwrap();
    assert!(views.take_edit_actions().is_empty());
    assert!(inspector.submitted.is_none());
    assert!(!inspector.has_unconfirmed_draft(ui.runtime().scene()));
    assert!(
        ui.runtime()
            .scene()
            .with_widget(x, |w| {
                w.as_any()
                    .downcast_ref::<eui::InputNumber>()
                    .unwrap()
                    .value()
                    == 10.
            })
            .unwrap()
    );
}

#[test]
fn focused_clean_value_tracks_an_accepted_change_but_an_old_control_cannot_submit_before_sync() {
    let (views, mut ui, mut inspector, graph, node, context) = fixture_for(NodeTemplate::Float);
    let value = control(&mut inspector, "value", "blueprint-row-text");
    ui.runtime_mut().scene_mut().request_focus(value);
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(400., 600.), Default::default());
    let mut edited = (*graph).clone();
    edited.node_mut(node).unwrap().property = blueprint_editor::NodeProperty::Float(7.5);
    let next = BlueprintEditContext {
        project_revision: cell_project::ProjectRevision::new(2),
        document_revision: 2,
        ..context
    };
    views.set_edit_context(Some(next), false, false);
    views.sync_author_snapshot(Arc::new(edited), next, Some(node), "external edit".into());
    inspector.handle_action(
        &UiAction::new(value, UiActionKind::Submitted).with_value(UiActionValue::Text("1".into())),
        &views,
        &mut ui,
    );
    assert!(views.take_edit_actions().is_empty());
    inspector.sync(&mut ui, &views).unwrap();
    assert_eq!(ui.runtime().scene().focused_widget(), Some(value));
    assert_eq!(
        ui.runtime().scene().with_widget(value, |w| w
            .as_any()
            .downcast_ref::<eui::TextInput>()
            .unwrap()
            .text()
            .to_string()),
        Some("7.5".into())
    );
    assert!(!inspector.has_unconfirmed_draft(ui.runtime().scene()));
}

#[test]
fn math_expression_inspector_reports_disconnected_wires_before_submission() {
    let (views, mut ui, mut rows, graph, id, context) = fixture_for(NodeTemplate::MathExpression);
    let mut graph = (*graph).clone();
    let source = graph.add_node(NodeTemplate::Float, Vec2::ZERO);
    graph.connect(source, 0, id, 1).unwrap();
    views.sync_author_snapshot(Arc::new(graph), context, Some(id), String::new());
    rows.sync(&mut ui, &views).unwrap();
    let input = control(&mut rows, "math.expression", "blueprint-row-text");
    let hint = control(&mut rows, "math.expression", "blueprint-formula-hint");
    for (source, expected) in [
        ("y=a(x-h)^2+k", "确认将断开 1 条连线"),
        ("y=ax^2+bx+c", FORMULA_HINT),
    ] {
        let action = UiAction::new(input, UiActionKind::ValueChanged)
            .with_value(UiActionValue::Text(source.into()));
        assert!(rows.handle_action(&action, &views, &mut ui));
        ui.runtime()
            .scene()
            .with_widget(hint, |w| {
                assert_eq!(
                    w.as_any().downcast_ref::<eui::Label>().unwrap().text(),
                    expected
                );
            })
            .unwrap();
        assert!(views.take_edit_actions().is_empty());
    }
}

#[test]
fn move_with_reused_author_metadata_stays_row_level_and_never_remounts() {
    use blueprint_editor::{BlueprintDefinition, GraphDefinition, GraphTarget};

    let (views, mut ui, mut inspector, graph, node, mut context) = fixture_for(NodeTemplate::Float);
    let GraphTarget::Definition {
        definition: def_id,
        graph: graph_id,
    } = context.graph;
    let mut definition = BlueprintDefinition::new(def_id);
    definition.main_event_graph = Some(graph_id);
    definition.graphs.push(GraphDefinition {
        id: graph_id,
        name: "main".into(),
        locals: Vec::new(),
        data: graph.to_graph_data().unwrap(),
    });
    let definition = Arc::new(definition);
    views
        .set_author_metadata_source(context, Some(Arc::clone(&definition)), vec![], None)
        .unwrap();
    inspector.sync(&mut ui, &views).unwrap();
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(400., 600.), Default::default());

    let mut graph = (*graph).clone();
    for expanded in [false, true] {
        if expanded {
            inspector.handle_action(
                &group_action(&inspector, ADVANCED_GROUP, true),
                &views,
                &mut ui,
            );
            settle_group_motion(&mut ui);
        }
        let title = control(&mut inspector, "title", "blueprint-row-text");
        let before = inspector.work();
        let writes = inspector.widget_writes;
        let layouts = inspector.layout_requests;

        graph.node_mut(node).unwrap().position += Vec2::new(40., 25.);
        context.project_revision =
            cell_project::ProjectRevision::new(context.project_revision.value() + 1);
        context.document_revision += 1;
        views.set_edit_context(Some(context), false, false);
        views.sync_author_snapshot(
            Arc::new(graph.clone()),
            context,
            Some(node),
            "move accepted".into(),
        );
        // 复用同一个 Arc<BlueprintDefinition>，模拟纯移动局部交付。
        views
            .set_author_metadata_source(context, Some(Arc::clone(&definition)), vec![], None)
            .unwrap();
        inspector.sync(&mut ui, &views).unwrap();

        let after = inspector.work();
        assert_eq!(after.reconciles, before.reconciles);
        assert_eq!(after.rows_created, before.rows_created);
        assert_eq!(after.rows_removed, before.rows_removed);
        assert_eq!(inspector.layout_requests, layouts);
        assert_eq!(after.values - before.values, if expanded { 2 } else { 0 });
        assert_eq!(inspector.widget_writes - writes, if expanded { 2 } else { 0 });
        assert_eq!(
            control(&mut inspector, "title", "blueprint-row-text"),
            title
        );
    }
}
