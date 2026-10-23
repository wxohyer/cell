use super::*;
fn target(instance: &RuntimeUiInstance, source: UiNodeId) -> RuntimeUiAutomationTarget {
    RuntimeUiAutomationTarget {
        source,
        generation: instance.observe_automation().unwrap().generation,
    }
}

#[test]
fn switch_disabled_loading_and_read_only_keep_runtime_model_and_automation_gates_on_rebuild() {
    let registry = WidgetFactoryRegistry::new();
    for gate in ["disabled", "loading", "read-only"] {
        let mut node = UiLayoutNode::new("Switch");
        node.attributes.insert(gate.into(), "true".into());
        node.attributes.insert("size".into(), "small".into());
        node.attributes.insert("checked".into(), "true".into());
        node.attributes
            .insert("semantics-label".into(), "通知开关".into());
        let document = LayoutDocument::new("Switch gates", node);
        let source = document.root;
        let before = document.clone();
        let prepared =
            PreparedUiDocument::from_layout(&document, 3, &registry, LayoutBudget::default())
                .unwrap();
        let mut ui = instance(&prepared);
        assert_eq!(ui.state().is_enabled(source).unwrap(), gate != "disabled");
        let observation = ui.observe_automation().unwrap();
        let observed = observation
            .nodes
            .iter()
            .find(|node| node.source == source)
            .unwrap();
        assert_eq!(observed.label.as_deref(), Some("通知开关"));
        assert!(
            !observed
                .actions
                .contains(&RuntimeUiAutomationActionKind::Toggle)
        );
        assert!(
            !observed
                .actions
                .contains(&RuntimeUiAutomationActionKind::SetValue)
        );
        assert!(
            ui.perform_automation(&target(&ui, source), RuntimeUiAutomationAction::Toggle)
                .is_err()
        );
        // Silent Host setters may update the Bool while all user mutation routes remain gated.
        assert_eq!(
            ui.set_value(source, UiValue::Bool(false)).unwrap(),
            UiValue::Bool(false)
        );
        assert!(
            ui.update(Vec2::new(480., 400.), UiInput::default())
                .unwrap()
                .events
                .is_empty()
        );
        let old = target(&ui, source);
        ui.set_theme(Theme::light()).unwrap();
        ui.rebuild_retaining_state(&registry).unwrap();
        ui.arrange(Vec2::new(480., 400.)).unwrap();
        assert_eq!(ui.get_value(source).unwrap(), UiValue::Bool(false));
        assert_eq!(ui.state().is_enabled(source).unwrap(), gate != "disabled");
        assert!(
            ui.perform_automation(&old, RuntimeUiAutomationAction::Toggle)
                .is_err()
        );
        let observation = ui.observe_automation().unwrap();
        let observed = observation
            .nodes
            .iter()
            .find(|node| node.source == source)
            .unwrap();
        assert!(
            !observed
                .actions
                .contains(&RuntimeUiAutomationActionKind::Toggle)
        );
        assert!(
            !observed
                .actions
                .contains(&RuntimeUiAutomationActionKind::SetValue)
        );
        ui.set_enabled(source, true).unwrap();
        let result = ui.perform_automation(&target(&ui, source), RuntimeUiAutomationAction::Toggle);
        if gate == "disabled" {
            let frame = result.unwrap();
            assert_eq!(frame.events.len(), 1);
            assert_eq!(frame.events[0].value, Some(UiValue::Bool(true)));
        } else {
            assert!(result.is_err(), "enabled override bypassed {gate}");
        }
        assert_eq!(document, before);
    }
}

#[test]
fn semantic_activate_text_focus_submit_use_real_runtime_events_and_stale_input_leases() {
    let (prepared, _, button, input) = fixture();
    let mut a = instance(&prepared);
    let b = instance(&prepared);
    let old = target(&a, button);
    let clicked = a
        .perform_automation(&old, RuntimeUiAutomationAction::Activate)
        .unwrap();
    assert_eq!(clicked.events.len(), 1);
    assert_eq!(clicked.events[0].kind, RuntimeUiEventKind::Activated);
    assert_eq!(clicked.events[0].source, button);
    assert!(
        a.perform_automation(&old, RuntimeUiAutomationAction::Activate)
            .is_err()
    );
    assert!(
        a.perform_automation(&target(&b, button), RuntimeUiAutomationAction::Activate)
            .is_err()
    );
    let typed = a
        .perform_automation(
            &target(&a, input),
            RuntimeUiAutomationAction::SetText("runtime event".into()),
        )
        .unwrap();
    assert_eq!(typed.events.len(), 1);
    assert_eq!(typed.events[0].kind, RuntimeUiEventKind::ValueChanged);
    assert_eq!(a.get_text(input).unwrap(), "runtime event");
    assert_eq!(b.get_text(input).unwrap(), "seed");
    let submitted = a
        .perform_automation(&target(&a, input), RuntimeUiAutomationAction::Submit)
        .unwrap();
    assert_eq!(submitted.events.len(), 1);
    assert_eq!(submitted.events[0].kind, RuntimeUiEventKind::Submitted);
    assert!(submitted.frame.actions.is_empty());
    let old = target(&a, input);
    a.arrange(Vec2::new(250., 150.)).unwrap();
    assert!(
        a.perform_automation(&old, RuntimeUiAutomationAction::Submit)
            .is_err()
    );
    a.set_input_gate(RuntimeInputGate::Paused).unwrap();
    assert!(
        a.perform_automation(
            &target(&a, input),
            RuntimeUiAutomationAction::SetText("paused".into())
        )
        .is_err()
    );
    assert_eq!(a.get_text(input).unwrap(), "runtime event");
}
#[test]
fn semantic_observation_password_has_no_value_length_or_write_equality_oracle() {
    let (mut prepared, _, _, input) = fixture();
    fn password(element: &mut eui::UiElement) {
        if element.tag == "TextInput" {
            element.attributes.insert("password".into(), "true".into());
            element.text = "never export this secret".into();
        }
        for child in &mut element.children {
            password(child)
        }
    }
    password(&mut prepared.ir.root);
    let mut a = instance(&prepared);
    let obs = a.observe_automation().unwrap();
    let node = obs.nodes.iter().find(|n| n.source == input).unwrap();
    assert!(node.sensitive);
    assert!(node.value.is_none());
    assert!(!format!("{obs:?}").contains("never export"));
    assert!(
        !node
            .actions
            .contains(&RuntimeUiAutomationActionKind::SetText)
    );
    assert!(
        a.perform_automation(
            &target(&a, input),
            RuntimeUiAutomationAction::SetText("probe".into())
        )
        .is_err()
    );
    a.perform_automation(&target(&a, input), RuntimeUiAutomationAction::Focus)
        .unwrap();
    let frame = a
        .perform_automation(&target(&a, input), RuntimeUiAutomationAction::Submit)
        .unwrap();
    assert_eq!(frame.events.len(), 1);
    assert!(frame.events[0].sensitive);
    assert!(frame.events[0].value.is_none());
    assert!(!format!("{:?}", frame.events).contains("never export"));
    assert!(
        !format!("{:?}", RuntimeUiAutomationAction::SetText("private".into())).contains("private")
    );
}

#[test]
fn semantic_toggle_and_typed_numeric_value_emit_real_normalized_changes_without_author_writes() {
    let registry = WidgetFactoryRegistry::new();
    let mut doc = LayoutDocument::new("Typed automation", UiLayoutNode::new("VBox"));
    let mut sources = Vec::new();
    for (index, tag) in ["Checkbox", "Switch", "Slider", "InputNumber"]
        .into_iter()
        .enumerate()
    {
        let mut node = UiLayoutNode::new(tag);
        node.name = format!("typed-{index}");
        if tag == "Slider" {
            node.attributes.insert("step".into(), "0.5".into());
        }
        sources.push(
            doc.add_node(
                doc.root,
                index,
                node,
                doc.default_slot(doc.root, &registry).unwrap(),
                &registry,
                LayoutBudget::default(),
            )
            .unwrap(),
        );
    }
    let before = doc.clone();
    let prepared =
        PreparedUiDocument::from_layout(&doc, 3, &registry, LayoutBudget::default()).unwrap();
    let mut a = instance(&prepared);
    for node in &sources[..2] {
        let frame = a
            .perform_automation(&target(&a, *node), RuntimeUiAutomationAction::Toggle)
            .unwrap();
        assert_eq!(frame.events.len(), 1);
        assert_eq!(frame.events[0].value, Some(UiValue::Bool(true)));
        let frame = a
            .perform_automation(
                &target(&a, *node),
                RuntimeUiAutomationAction::SetValue(UiValue::Bool(true)),
            )
            .unwrap();
        assert!(frame.events.is_empty());
        let frame = a
            .perform_automation(
                &target(&a, *node),
                RuntimeUiAutomationAction::SetValue(UiValue::Bool(false)),
            )
            .unwrap();
        assert_eq!(frame.events.len(), 1);
        assert_eq!(a.get_value(*node).unwrap(), UiValue::Bool(false));
    }
    let frame = a
        .perform_automation(
            &target(&a, sources[2]),
            RuntimeUiAutomationAction::SetValue(UiValue::Number(0.7)),
        )
        .unwrap();
    assert_eq!(frame.events.len(), 1);
    assert_eq!(a.get_value(sources[2]).unwrap(), UiValue::Number(0.5));
    let frame = a
        .perform_automation(
            &target(&a, sources[3]),
            RuntimeUiAutomationAction::SetValue(UiValue::Number(12.3456789)),
        )
        .unwrap();
    assert_eq!(frame.events.len(), 1);
    assert_eq!(
        a.get_value(sources[3]).unwrap(),
        UiValue::Number(12.3456789)
    );
    assert!(
        a.perform_automation(
            &target(&a, sources[3]),
            RuntimeUiAutomationAction::SetValue(UiValue::Number(f64::NAN))
        )
        .is_err()
    );
    assert_eq!(doc, before);
}

#[test]
fn actual_numeric_enter_and_text_submit_keep_distinct_typed_events_and_ignore_edit_receipts() {
    let registry = WidgetFactoryRegistry::new();
    let mut doc = LayoutDocument::new("Typed submissions", UiLayoutNode::new("VBox"));
    let mut sources = Vec::new();
    for (index, tag) in ["InputNumber", "TextInput"].into_iter().enumerate() {
        let mut node = UiLayoutNode::new(tag);
        node.name = format!("field-{index}");
        sources.push(
            doc.add_node(
                doc.root,
                index,
                node,
                doc.default_slot(doc.root, &registry).unwrap(),
                &registry,
                LayoutBudget::default(),
            )
            .unwrap(),
        );
    }
    let before = doc.clone();
    let prepared =
        PreparedUiDocument::from_layout(&doc, 3, &registry, LayoutBudget::default()).unwrap();
    let mut a = instance(&prepared);
    let number = sources[0];
    let text = sources[1];
    let assigned = a
        .perform_automation(
            &target(&a, number),
            RuntimeUiAutomationAction::SetValue(UiValue::Number(12.3456789)),
        )
        .unwrap();
    assert_eq!(assigned.events.len(), 1);
    assert_eq!(assigned.events[0].kind, RuntimeUiEventKind::ValueChanged);
    a.focus(number).unwrap();
    let entered = a
        .update_event(
            Vec2::new(480., 400.),
            UiInput {
                window_focused: Some(true),
                ..Default::default()
            },
            eui::UiEventKind::Key(eui::UiKeyEvent {
                key: eui::UiKey::Enter,
                repeat_count: 1,
                modifiers: Default::default(),
            }),
        )
        .unwrap();
    assert_eq!(
        entered.events.len(),
        1,
        "generic editing receipts are not Blueprint business events"
    );
    assert_eq!(entered.events[0].kind, RuntimeUiEventKind::Submitted);
    assert_eq!(entered.events[0].source, number);
    assert_eq!(entered.events[0].value, Some(UiValue::Number(12.3456789)));
    assert!(entered.frame.actions.is_empty());
    let submitted = a
        .perform_automation(&target(&a, number), RuntimeUiAutomationAction::Submit)
        .unwrap();
    assert_eq!(submitted.events.len(), 1);
    assert_eq!(submitted.events[0].value, Some(UiValue::Number(12.3456789)));
    a.perform_automation(
        &target(&a, text),
        RuntimeUiAutomationAction::SetText("text payload".into()),
    )
    .unwrap();
    let submitted = a
        .perform_automation(&target(&a, text), RuntimeUiAutomationAction::Submit)
        .unwrap();
    assert_eq!(submitted.events.len(), 1);
    assert_eq!(submitted.events[0].kind, RuntimeUiEventKind::Submitted);
    assert_eq!(
        submitted.events[0].value,
        Some(UiValue::Text("text payload".into()))
    );
    assert_eq!(
        doc, before,
        "runtime submission never changes author layout bytes"
    );
}
