use super::*;
use eui::{PointerState, TextEditState};
#[allow(unused_imports)]
use ui_editor::layout_document::IntoStoredSlot;
use ui_editor::layout_document::{LayoutBudget, LayoutDocument, UiLayoutNode};
fn fixture() -> (PreparedUiDocument, UiNodeId, UiNodeId, UiNodeId) {
    let registry = WidgetFactoryRegistry::new();
    let mut doc = LayoutDocument::new("Counter", UiLayoutNode::new("VBox"));
    let root = doc.root;
    let mut children = Vec::new();
    for (index, tag) in ["Label", "Button", "TextInput"].into_iter().enumerate() {
        let mut node = UiLayoutNode::new(tag);
        node.name = format!("node-{index}");
        node.text = if tag == "Label" {
            "0"
        } else if tag == "Button" {
            "Add"
        } else {
            "seed"
        }
        .into();
        children.push(
            doc.add_node(
                root,
                index,
                node,
                doc.default_slot(root, &registry).unwrap(),
                &registry,
                LayoutBudget::default(),
            )
            .unwrap(),
        );
    }
    let prepared =
        PreparedUiDocument::from_layout(&doc, 3, &registry, LayoutBudget::default()).unwrap();
    (prepared, children[0], children[1], children[2])
}
fn instance(prepared: &PreparedUiDocument) -> RuntimeUiInstance {
    let mut instance = RuntimeUiInstance::build(
        prepared,
        &WidgetFactoryRegistry::new(),
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
        Theme::dark(),
    )
    .unwrap();
    instance.set_input_gate(RuntimeInputGate::Running).unwrap();
    instance
        .update(
            Vec2::new(480., 400.),
            UiInput {
                window_focused: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
    instance
}
fn click(instance: &mut RuntimeUiInstance, node: UiNodeId) -> Vec<RuntimeUiEvent> {
    let widget = instance.widget_for(node).unwrap();
    let point = instance
        .scene()
        .with_widget(widget, |widget| {
            (widget.bounds().min + widget.bounds().max) * 0.5
        })
        .unwrap();
    instance
        .update(
            Vec2::new(480., 400.),
            UiInput {
                pointer: Some(PointerState {
                    position: point,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                window_focused: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
    instance
        .update(
            Vec2::new(480., 400.),
            UiInput {
                pointer: Some(PointerState {
                    position: point,
                    pressed: false,
                    released: true,
                }),
                window_focused: Some(true),
                ..Default::default()
            },
        )
        .unwrap()
        .events
}
#[test]
fn two_instances_have_separate_widgets_models_events_and_unchanged_prepared_sources() {
    let (prepared, label, button, _) = fixture();
    let mut a = instance(&prepared);
    let b = instance(&prepared);
    assert_ne!(a.widget_for(label), b.widget_for(label));
    for n in 1..=3 {
        let events = click(&mut a, button);
        assert_eq!(
            events
                .iter()
                .filter(|event| event.kind == RuntimeUiEventKind::Activated)
                .count(),
            1
        );
        a.set_text(label, &n.to_string()).unwrap();
        assert!(a.arrange(Vec2::new(480., 400.)).unwrap().events.is_empty());
    }
    assert_eq!(a.get_text(label).unwrap(), "3");
    assert_eq!(b.get_text(label).unwrap(), "0");
    let fresh = instance(&prepared);
    assert_eq!(fresh.get_text(label).unwrap(), "0");
}
#[test]
fn silent_text_write_retires_ime_clipboard_and_does_not_emit_user_events() {
    let (prepared, _, _, input) = fixture();
    let mut ui = instance(&prepared);
    ui.focus(input).unwrap();
    ui.arrange(Vec2::new(480., 400.)).unwrap();
    let lease = ui.input_lease();
    ui.update_event(
        Vec2::new(480., 400.),
        UiInput::default(),
        UiEventKind::Ime(eui::UiImeEvent {
            preedit: "拼音".into(),
            cursor: Some((0, 6)),
        }),
    )
    .unwrap();
    ui.set_text(input, "program").unwrap();
    assert_eq!(ui.get_text(input).unwrap(), "program");
    assert!(
        ui.scene()
            .with_widget(ui.widget_for(input).unwrap(), |widget| widget
                .as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .preedit()
                .is_empty())
            .unwrap()
    );
    assert!(
        ui.update_with_lease(
            Vec2::new(480., 400.),
            UiInput {
                text_edit: Some(TextEditState {
                    insert: Some("迟到".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            None,
            lease
        )
        .is_err()
    );
    assert!(ui.arrange(Vec2::new(480., 400.)).unwrap().events.is_empty());
}
#[test]
fn paused_zero_viewport_and_closed_input_cannot_change_state_or_send_events() {
    let (prepared, _, _, input) = fixture();
    let mut ui = instance(&prepared);
    ui.focus(input).unwrap();
    ui.arrange(Vec2::new(480., 400.)).unwrap();
    ui.set_input_gate(RuntimeInputGate::Paused).unwrap();
    let frame = ui
        .update(
            Vec2::new(480., 400.),
            UiInput {
                text_edit: Some(TextEditState {
                    insert: Some("ignored".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(frame.events.is_empty());
    assert_eq!(ui.get_text(input).unwrap(), "seed");
    ui.set_input_gate(RuntimeInputGate::Running).unwrap();
    assert!(
        ui.update(
            Vec2::ZERO,
            UiInput {
                text_edit: Some(TextEditState {
                    insert: Some("hidden".into()),
                    ..Default::default()
                }),
                ..Default::default()
            }
        )
        .unwrap()
        .events
        .is_empty()
    );
    assert_eq!(ui.get_text(input).unwrap(), "seed");
    let lease = ui.input_lease();
    ui.close().unwrap();
    assert!(ui.get_text(input).is_err());
    assert!(
        ui.update_with_lease(Vec2::new(480., 400.), UiInput::default(), None, lease)
            .is_err()
    );
}
#[test]
fn runtime_visibility_is_real_for_initial_visible_widgets_and_ancestor_focus() {
    let (prepared, _, button, _) = fixture();
    let mut ui = instance(&prepared);
    assert!(!click(&mut ui, button).is_empty());
    ui.set_visible(button, false).unwrap();
    ui.arrange(Vec2::new(480., 400.)).unwrap();
    assert!(click(&mut ui, button).is_empty());
    ui.set_visible(button, true).unwrap();
    ui.arrange(Vec2::new(480., 400.)).unwrap();
    assert!(!click(&mut ui, button).is_empty());
}
#[test]
fn theme_rebuild_preserve_runtime_overrides_but_retire_old_input_leases() {
    let (prepared, label, button, input) = fixture();
    let mut ui = instance(&prepared);
    ui.set_text(label, "changed").unwrap();
    ui.set_text(input, "runtime").unwrap();
    ui.set_enabled(button, false).unwrap();
    let old = ui.input_lease();
    ui.set_theme(Theme::light()).unwrap();
    ui.rebuild_retaining_state(&WidgetFactoryRegistry::new())
        .unwrap();
    ui.arrange(Vec2::new(800., 600.)).unwrap();
    assert_eq!(ui.get_text(label).unwrap(), "changed");
    assert_eq!(ui.get_text(input).unwrap(), "runtime");
    assert!(!ui.state().is_enabled(button).unwrap());
    assert!(
        ui.update_with_lease(Vec2::new(800., 600.), UiInput::default(), None, old)
            .is_err()
    );
}
#[test]
fn password_values_and_events_are_not_observable_or_logged() {
    let (mut prepared, _, _, input) = fixture();
    fn find(element: &mut eui::UiElement, key: eui::SourceElementKey) {
        if element.source_key == Some(key) {
            element.attributes.insert("password".into(), "true".into());
        }
        for child in &mut element.children {
            find(child, key);
        }
    }
    let source = *prepared
        .sources
        .iter()
        .find(|(_, node)| **node == input)
        .unwrap()
        .0;
    find(&mut prepared.ir.root, source);
    let mut ui = instance(&prepared);
    ui.focus(input).unwrap();
    ui.arrange(Vec2::new(480., 400.)).unwrap();
    let frame = ui
        .update(
            Vec2::new(480., 400.),
            UiInput {
                text_edit: Some(TextEditState {
                    insert: Some("PRIVATE_SECRET".into()),
                    ..Default::default()
                }),
                window_focused: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(
        frame
            .events
            .iter()
            .all(|event| !event.sensitive || event.value.is_none())
    );
    assert!(!format!("{:?}", ui.state()).contains("PRIVATE_SECRET"));
    assert!(!format!("{:?}", frame.events).contains("PRIVATE_SECRET"));
    assert!(ui.get_text(input).is_err());
    assert!(ui.get_value(input).is_err());
}
#[test]
fn numeric_state_uses_real_slider_normalization_and_silent_updates() {
    let registry = WidgetFactoryRegistry::new();
    let mut node = UiLayoutNode::new("Slider");
    node.attributes.insert("min".into(), "0".into());
    node.attributes.insert("max".into(), "10".into());
    node.attributes.insert("step".into(), "2".into());
    let id = node.id;
    let doc = LayoutDocument::new("Numeric", node);
    let prepared =
        PreparedUiDocument::from_layout(&doc, 0, &registry, LayoutBudget::default()).unwrap();
    let mut ui = instance(&prepared);
    let normalized = ui.set_value(id, UiValue::Number(7.1)).unwrap();
    assert_eq!(normalized, UiValue::Number(8.));
    assert_eq!(ui.get_value(id).unwrap(), normalized);
    assert!(ui.arrange(Vec2::new(480., 400.)).unwrap().events.is_empty());
    assert!(ui.set_value(id, UiValue::Number(f64::NAN)).is_err());
}

#[test]
fn ime_commit_keeps_composition_origin_and_retired_commit_cannot_edit_new_focus() {
    let (prepared, _, _, input) = fixture();
    let mut ui = instance(&prepared);
    ui.focus(input).unwrap();
    ui.arrange(Vec2::new(480., 400.)).unwrap();
    let preedit = || {
        UiEventKind::Ime(eui::UiImeEvent {
            preedit: "ni".into(),
            cursor: Some((0, 2)),
        })
    };
    let end = || {
        UiEventKind::Ime(eui::UiImeEvent {
            preedit: String::new(),
            cursor: None,
        })
    };
    ui.update_event(Vec2::new(480., 400.), UiInput::default(), preedit())
        .unwrap();
    assert!(ui.composition_lease().is_some());
    ui.set_text(input, "program").unwrap();
    ui.update_event(Vec2::new(480., 400.), UiInput::default(), end())
        .unwrap();
    assert!(
        ui.update_event(
            Vec2::new(480., 400.),
            UiInput::default(),
            UiEventKind::Text(eui::UiTextEvent {
                text: "旧提交".into()
            })
        )
        .is_err()
    );
    assert_eq!(ui.get_text(input).unwrap(), "program");
    ui.finish_input_batch();
    ui.update_event(
        Vec2::new(480., 400.),
        UiInput::default(),
        UiEventKind::Text(eui::UiTextEvent { text: "x".into() }),
    )
    .unwrap();
    assert_eq!(ui.get_text(input).unwrap(), "programx");
    ui.update_event(Vec2::new(480., 400.), UiInput::default(), preedit())
        .unwrap();
    ui.update_event(Vec2::new(480., 400.), UiInput::default(), end())
        .unwrap();
    ui.update_event(
        Vec2::new(480., 400.),
        UiInput::default(),
        UiEventKind::Text(eui::UiTextEvent { text: "你".into() }),
    )
    .unwrap();
    assert_eq!(ui.get_text(input).unwrap(), "programx你");
}
#[test]
fn cancelled_ime_marker_does_not_swallow_direct_text_in_next_input_batch() {
    let (prepared, _, _, input) = fixture();
    let mut ui = instance(&prepared);
    ui.focus(input).unwrap();
    ui.arrange(Vec2::new(480., 400.)).unwrap();
    ui.set_text(input, "value").unwrap();
    ui.update_event(
        Vec2::new(480., 400.),
        UiInput::default(),
        UiEventKind::Ime(eui::UiImeEvent {
            preedit: String::new(),
            cursor: None,
        }),
    )
    .unwrap();
    ui.finish_input_batch();
    ui.update_event(
        Vec2::new(480., 400.),
        UiInput::default(),
        UiEventKind::Text(eui::UiTextEvent { text: "z".into() }),
    )
    .unwrap();
    assert_eq!(ui.get_text(input).unwrap(), "valuez");
}
#[test]
fn runtime_capacity_rejects_host_write_and_rolls_back_input_without_partial_events() {
    let (prepared, label, button, input) = fixture();
    let mut ui = instance(&prepared);
    let too_large = "x".repeat(MAX_RUNTIME_VALUE_BYTES + 1);
    let host_error = ui.set_text(label, &too_large).unwrap_err();
    assert_eq!(host_error.field, "runtime.capacity");
    assert_eq!(ui.get_text(label).unwrap(), "0");
    // 单值上限属于 Host/state 合同；先恢复再绘制，避免 1 MiB 字形候选
    // 先命中独立字体呈现门，使输入回滚测试根本没有触及 runtime.capacity。
    let at_limit = "x".repeat(MAX_RUNTIME_VALUE_BYTES);
    ui.set_text(label, &at_limit).unwrap();
    assert_eq!(ui.get_text(label).unwrap().len(), MAX_RUNTIME_VALUE_BYTES);
    ui.set_text(label, "0").unwrap();
    ui.focus(input).unwrap();
    ui.arrange(Vec2::new(480., 400.)).unwrap();
    let value = "seed";
    ui.set_text(input, value).unwrap();
    let retained = ui.retained_value_bytes();
    ui.set_state_budget(retained).unwrap();
    assert!(ui.scene().font_atlas().borrow().last_error().is_none());
    let lease = ui.input_lease();
    let problem = match ui.update_event(
        Vec2::new(480., 400.),
        UiInput::default(),
        UiEventKind::Text(eui::UiTextEvent {
            text: "over".into(),
        }),
    ) {
        Err(problem) => problem,
        Ok(_) => panic!("the input must reach and exceed the configured runtime budget"),
    };
    assert_eq!(problem.field, "runtime.capacity");
    assert!(ui.scene().font_atlas().borrow().last_error().is_none());
    assert_eq!(ui.get_text(input).unwrap(), value);
    assert_eq!(ui.get_text(label).unwrap(), "0");
    assert_eq!(ui.get_text(button).unwrap(), "Add");
    assert_eq!(ui.retained_value_bytes(), retained);
    assert_eq!(
        ui.scene()
            .with_widget(ui.widget_for(input).unwrap(), |widget| widget
                .as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .text()
                .to_owned())
            .unwrap(),
        value
    );
    assert!(
        ui.update_with_lease(
            Vec2::new(480., 400.),
            UiInput::default(),
            Some(UiEventKind::Text(eui::UiTextEvent {
                text: "late".into()
            })),
            lease,
        )
        .is_err_and(|problem| problem.field == "runtime.lease")
    );
    let next = ui
        .update(Vec2::new(480., 400.), UiInput::default())
        .unwrap();
    assert!(next.events.is_empty());
    assert!(next.frame.actions.is_empty());
    assert!(next.frame.ui_events.is_empty());
    assert_eq!(ui.get_text(input).unwrap(), value);
    assert_eq!(ui.retained_value_bytes(), retained);
}
#[test]
fn current_ui_materializes_without_writing_author_bytes_or_losing_slots() {
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    let asset = SystemIdGenerator.generate();
    let adapter = ui_editor::UiProjectAdapter::new();
    let registry = WidgetFactoryRegistry::new();
    let mut document = LayoutDocument::new("Static", UiLayoutNode::new("AnchorPanel"));
    let mut label = UiLayoutNode::new("Label");
    label.text = "author".into();
    let slot: ui_editor::layout_document::StoredSlot = eui::AnchorSlot {
        x: eui::AnchorAxis::Point {
            at: 0.,
            offset: 12.25,
        },
        y: eui::AnchorAxis::Point {
            at: 0.,
            offset: 24.75,
        },
        ..Default::default()
    }
    .into_stored();
    let node = document
        .add_node(
            document.root,
            0,
            label,
            slot,
            &registry,
            LayoutBudget::default(),
        )
        .unwrap();
    let before = adapter.encode_layout(&document).unwrap();
    let prepared =
        PreparedUiDocument::decode(asset, &before, 7, &registry, LayoutBudget::default()).unwrap();
    assert_eq!(prepared.schema_version, 1);
    let mut ui = instance(&prepared);
    assert_eq!(ui.get_text(node).unwrap(), "author");
    ui.set_text(node, "run").unwrap();
    assert_eq!(adapter.encode_layout(&document).unwrap(), before);
    assert_eq!(
        adapter.decode_layout(&before).unwrap().layout(node),
        Some(&slot)
    );
}

#[test]
fn runtime_preparation_rejects_missing_and_unknown_headers() {
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    let asset = SystemIdGenerator.generate();
    let adapter = ui_editor::UiProjectAdapter::new();
    let document = LayoutDocument::new("Headers", UiLayoutNode::new("OverlayPanel"));
    let before = adapter.encode_layout(&document).unwrap();
    let current = String::from_utf8(before.clone()).unwrap();
    let missing = current
        .lines()
        .filter(|line| !line.contains("schema_id"))
        .collect::<Vec<_>>()
        .join("\n");
    let unknown_version = current.replace("\"schema_version\": 1", "\"schema_version\": 99");
    let wrong_kind = current.replace("\"cell.ui\"", "\"cell.scene\"");
    for rejected in [missing, unknown_version, wrong_kind] {
        assert_ne!(rejected.as_bytes(), before);
        assert!(
            PreparedUiDocument::decode(
                asset,
                rejected.as_bytes(),
                7,
                &WidgetFactoryRegistry::new(),
                LayoutBudget::default()
            )
            .is_err()
        );
    }
    assert_eq!(adapter.encode_layout(&document).unwrap(), before);
}

#[test]
fn events_capture_values_before_later_host_updates_and_clipboard_completion_retires() {
    let (prepared, _, _, input) = fixture();
    let mut ui = instance(&prepared);
    ui.focus(input).unwrap();
    ui.arrange(Vec2::new(480., 400.)).unwrap();
    let emitted = ui
        .update_event(
            Vec2::new(480., 400.),
            UiInput::default(),
            UiEventKind::Text(eui::UiTextEvent { text: "1".into() }),
        )
        .unwrap();
    assert_eq!(emitted.events[0].value, Some(UiValue::Text("seed1".into())));
    let frame = ui
        .update_event(
            Vec2::new(480., 400.),
            UiInput::default(),
            UiEventKind::Command(eui::UiCommandEvent {
                command: eui::UiCommand::Paste,
                text: None,
            }),
        )
        .unwrap();
    let request = frame
        .frame
        .clipboard_requests
        .iter()
        .find(|request| request.operation == eui::ClipboardOperation::Paste)
        .unwrap()
        .clone();
    ui.set_text(input, "host").unwrap();
    assert!(
        ui.complete_clipboard(request.completion(Ok(Some("late".into()))))
            .unwrap()
    );
    let after = ui.arrange(Vec2::new(480., 400.)).unwrap();
    assert!(after.events.is_empty());
    assert_eq!(ui.get_text(input).unwrap(), "host");
    assert_eq!(emitted.events[0].value, Some(UiValue::Text("seed1".into())));
}
#[test]
fn initial_hidden_widget_can_be_revealed_and_unsupported_mutation_preserves_lease() {
    let (mut prepared, label, button, _) = fixture();
    prepared.nodes.get_mut(&button).unwrap().visible = false;
    let mut ui = instance(&prepared);
    assert!(click(&mut ui, button).is_empty());
    ui.set_visible(button, true).unwrap();
    ui.arrange(Vec2::new(480., 400.)).unwrap();
    assert!(!click(&mut ui, button).is_empty());
    let lease = ui.input_lease();
    assert!(ui.set_enabled(label, false).is_err());
    assert_eq!(ui.input_lease(), lease);
}
#[test]
fn actual_window_blur_does_not_allow_supplied_text_to_edit_a_retained_focus() {
    let (prepared, _, _, input) = fixture();
    let mut ui = instance(&prepared);
    ui.focus(input).unwrap();
    ui.arrange(Vec2::new(480., 400.)).unwrap();
    ui.update_event(
        Vec2::new(480., 400.),
        UiInput {
            window_focused: Some(false),
            ..Default::default()
        },
        UiEventKind::Text(eui::UiTextEvent {
            text: "blurred".into(),
        }),
    )
    .unwrap();
    assert_eq!(ui.get_text(input).unwrap(), "seed");
    assert!(ui.clipboard_context().is_none());
}

#[test]
fn lowering_generated_hidden_wrapper_preserves_parent_slot_when_revealed() {
    let registry = WidgetFactoryRegistry::new();
    let mut doc = LayoutDocument::new("Hidden slot", UiLayoutNode::new("AnchorPanel"));
    let root = doc.root;
    let mut button = UiLayoutNode::new("Button");
    button.visible = false;
    let slot = eui::AnchorSlot {
        item: eui::ItemLayout {
            size: eui::LayoutSize {
                width: eui::LayoutLength::Pixels(100.),
                height: eui::LayoutLength::Pixels(40.),
            },
            ..Default::default()
        },
        x: eui::AnchorAxis::Point {
            at: 0.,
            offset: 12.25,
        },
        y: eui::AnchorAxis::Point {
            at: 0.,
            offset: 24.75,
        },
        ..Default::default()
    };
    let child = doc
        .add_node(
            root,
            0,
            button,
            slot.into_stored(),
            &registry,
            LayoutBudget::default(),
        )
        .unwrap();
    let prepared =
        PreparedUiDocument::from_layout(&doc, 0, &registry, LayoutBudget::default()).unwrap();
    let mut ui = instance(&prepared);
    ui.set_visible(child, true).unwrap();
    ui.arrange(Vec2::new(480., 400.)).unwrap();
    let bounds = ui
        .scene()
        .with_widget(ui.widget_for(child).unwrap(), |widget| widget.bounds())
        .unwrap();
    assert_eq!(bounds.min, Vec2::new(12.25, 24.75));
    assert_eq!(bounds.max - bounds.min, Vec2::new(100., 40.));
}
#[test]
fn host_focus_deactivation_preserves_values_suppresses_blur_submit_and_retires_leases() {
    let (mut prepared, _, _, input) = fixture();
    let source = *prepared
        .sources
        .iter()
        .find(|(_, node)| **node == input)
        .unwrap()
        .0;
    fn configure(element: &mut eui::UiElement, key: eui::SourceElementKey) {
        if element.source_key == Some(key) {
            element
                .attributes
                .insert("submit-on-blur".into(), "true".into());
        }
        for child in &mut element.children {
            configure(child, key);
        }
    }
    configure(&mut prepared.ir.root, source);
    let mut ui = instance(&prepared);
    ui.focus(input).unwrap();
    ui.arrange(Vec2::new(480., 400.)).unwrap();
    let old = ui.input_lease();
    ui.set_host_focus(false).unwrap();
    assert_ne!(old, ui.input_lease());
    assert_eq!(ui.get_text(input).unwrap(), "seed");
    assert!(ui.arrange(Vec2::new(480., 400.)).unwrap().events.is_empty());
    let blurred = ui.input_lease();
    ui.set_host_focus(false).unwrap();
    assert_eq!(blurred, ui.input_lease());
    assert!(
        ui.update_with_lease(Vec2::new(480., 400.), UiInput::default(), None, old)
            .is_err()
    );
}

#[test]
fn paint_stamp_tracks_real_changes_and_static_idle_or_same_value_writes_stay_quiet() {
    let (prepared, label, button, _) = fixture();
    let mut ui = instance(&prepared);
    for _ in 0..4 {
        ui.update(
            Vec2::new(480., 400.),
            UiInput {
                delta_seconds: 0.25,
                ..Default::default()
            },
        )
        .unwrap();
    }
    let quiet = ui.paint_revision();
    ui.arrange(Vec2::new(480., 400.)).unwrap();
    assert_eq!(ui.paint_revision(), quiet);
    ui.set_text(label, "changed").unwrap();
    assert_ne!(ui.paint_revision(), quiet);
    let changed = ui.paint_revision();
    ui.set_text(label, "changed").unwrap();
    assert_eq!(ui.paint_revision(), changed);
    ui.arrange(Vec2::new(480., 400.)).unwrap();
    let painted = ui.paint_revision();
    ui.set_enabled(button, true).unwrap();
    ui.set_visible(label, true).unwrap();
    ui.arrange(Vec2::new(480., 400.)).unwrap();
    assert_eq!(ui.paint_revision(), painted);
    ui.set_theme(Theme::light()).unwrap();
    assert_ne!(ui.paint_revision(), painted);
    let themed = ui.paint_revision();
    ui.set_theme(Theme::light()).unwrap();
    assert_eq!(ui.paint_revision(), themed);
}
#[test]
fn blurred_runtime_motion_receives_frame_delta_and_finishes_without_edit_events() {
    let (prepared, _, _, input) = fixture();
    let mut ui = instance(&prepared);
    ui.focus(input).unwrap();
    ui.arrange(Vec2::new(480., 400.)).unwrap();
    ui.set_host_focus(false).unwrap();
    let frame = ui
        .update(
            Vec2::new(480., 400.),
            UiInput {
                window_focused: Some(false),
                delta_seconds: 0.5,
                ..Default::default()
            },
        )
        .unwrap();
    assert!(
        !frame.frame.animations_active,
        "blurred focus animation must advance its time"
    );
    assert!(frame.events.is_empty());
    assert_eq!(ui.get_text(input).unwrap(), "seed");
    ui.set_input_gate(RuntimeInputGate::Paused).unwrap();
    let frame = ui
        .update(
            Vec2::new(480., 400.),
            UiInput {
                delta_seconds: f32::NAN,
                ..Default::default()
            },
        )
        .unwrap();
    assert!(frame.events.is_empty());
}

#[path = "automation_tests.rs"]
mod automation_tests;
