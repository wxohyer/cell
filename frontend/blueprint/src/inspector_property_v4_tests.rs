//! 第四版普通节点属性的真实控件输入及租约回归；本地缓冲不是作者正文。
use super::*;
use blueprint_editor::{BlueprintEditKind, NodeProperty, NodeTemplate};
use cell_semantics::SemanticValue;

fn text(
    ui: &mut DeclarativeUi,
    rows: &mut BlueprintInspectorRows,
    views: &BlueprintViews,
    id: WidgetId,
    value: &str,
) {
    ui.runtime_mut().scene_mut().request_focus(id);
    ui.runtime_mut()
        .scene_mut()
        .update(math::Vec2::new(400., 600.), Default::default());
    ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<eui::TextInput>()
            .unwrap()
            .select_all();
    });
    let frame = ui.runtime_mut().scene_mut().update_with_event(
        math::Vec2::new(400., 600.),
        Default::default(),
        eui::UiEventKind::Text(eui::UiTextEvent { text: value.into() }),
    );
    for action in &frame.actions {
        rows.handle_action(action, views, ui);
    }
}

fn enter(ui: &mut DeclarativeUi, rows: &mut BlueprintInspectorRows, views: &BlueprintViews) {
    let frame = ui.runtime_mut().scene_mut().update_with_event(
        math::Vec2::new(400., 600.),
        Default::default(),
        eui::UiEventKind::Key(eui::UiKeyEvent {
            key: eui::UiKey::Enter,
            repeat_count: 1,
            modifiers: Default::default(),
        }),
    );
    for action in &frame.actions {
        rows.handle_action(action, views, ui);
    }
    // 一次真实按键包含释放；TextInput 用此边沿屏蔽按住 Enter 的重复提交。
    let released = ui.runtime_mut().scene_mut().update_with_event(
        math::Vec2::new(400., 600.),
        Default::default(),
        eui::UiEventKind::KeyState {
            key: input::UiInputKey::Enter,
            pressed: false,
            repeat: false,
            modifiers: Default::default(),
        },
    );
    for action in &released.actions {
        rows.handle_action(action, views, ui);
    }
}

#[test]
fn property_v4_real_number_input_is_draft_then_one_command_and_invalid_is_recoverable() {
    let (views, mut ui, mut rows, graph, node, _) = tests::fixture_for(NodeTemplate::Float);
    let id = tests::control(&mut rows, "value", "blueprint-row-text");
    let original = graph.node(node).unwrap().property.clone();
    text(&mut ui, &mut rows, &views, id, "NaN");
    assert!(rows.has_unconfirmed_draft(ui.runtime().scene()));
    assert!(views.take_edit_actions().is_empty());
    assert_eq!(graph.node(node).unwrap().property, original);
    enter(&mut ui, &mut rows, &views);
    assert!(views.take_edit_actions().is_empty());
    assert!(
        ui.runtime()
            .scene()
            .with_widget(id, |w| w
                .as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .error()
                .is_some())
            .unwrap()
    );
    text(&mut ui, &mut rows, &views, id, "25.5");
    assert!(views.take_edit_actions().is_empty());
    enter(&mut ui, &mut rows, &views);
    let edits = views.take_edit_actions();
    assert!(matches!(edits.as_slice(), [edit] if matches!(&edit.kind,
        BlueprintEditKind::SetProperty { node: target, name, value: SemanticValue::Number(value) }
        if *target == node && name == "blueprint.value" && *value == 25.5)));
    enter(&mut ui, &mut rows, &views);
    assert!(views.take_edit_actions().is_empty());
    assert_eq!(graph.node(node).unwrap().property, original);
}

#[test]
fn property_v4_escape_retires_value_buffer_without_author_command() {
    let (views, mut ui, mut rows, graph, node, _) = tests::fixture_for(NodeTemplate::Float);
    let id = tests::control(&mut rows, "value", "blueprint-row-text");
    text(&mut ui, &mut rows, &views, id, "72");
    assert!(rows.cancel_focused_draft(&mut ui, &views));
    assert!(!rows.has_unconfirmed_draft(ui.runtime().scene()));
    assert!(views.take_edit_actions().is_empty());
    assert_eq!(graph.node(node).unwrap().property, NodeProperty::Float(1.));
}

#[test]
fn property_v4_signed_zero_is_an_edit_but_equivalent_number_is_not() {
    for (before, after, commands) in [
        (0.0, "-0", 1),
        (-0.0, "0", 1),
        (-0.0, "-0.0", 0),
        (1.0, "1.00", 0),
    ] {
        let (views, mut ui, mut rows, graph, node, context) =
            tests::fixture_for(NodeTemplate::Float);
        let mut current = (*graph).clone();
        current.node_mut(node).unwrap().property = NodeProperty::Float(before);
        views.sync_author_snapshot(
            std::sync::Arc::new(current),
            context,
            Some(node),
            "ready".into(),
        );
        rows.sync(&mut ui, &views).unwrap();
        let id = tests::control(&mut rows, "value", "blueprint-row-text");
        text(&mut ui, &mut rows, &views, id, after);
        enter(&mut ui, &mut rows, &views);
        let edits = views.take_edit_actions();
        assert_eq!(edits.len(), commands, "{before:?} -> {after}");
        if let Some(edit) = edits.first() {
            assert!(
                matches!(&edit.kind, BlueprintEditKind::SetProperty { value: SemanticValue::Number(value), .. }
                if value.to_bits() == after.parse::<f64>().unwrap().to_bits())
            );
        }
    }
}

#[test]
fn property_v4_selection_set_or_readonly_busy_cannot_confirm_an_old_value_buffer() {
    for mode in 0..3 {
        let (views, mut ui, mut rows, graph, node, context) =
            tests::fixture_for(NodeTemplate::Float);
        let id = tests::control(&mut rows, "value", "blueprint-row-text");
        text(&mut ui, &mut rows, &views, id, "99");
        match mode {
            0 => {
                let mut graph = (*graph).clone();
                let other = graph.add_node(NodeTemplate::Boolean, math::Vec2::new(40., 40.));
                views.sync_author_snapshot(
                    std::sync::Arc::new(graph),
                    context,
                    Some(node),
                    "ready".into(),
                );
                views.set_selections(&[node, other], Some(node));
            }
            1 => views.set_edit_context(Some(context), true, false),
            _ => views.set_edit_context(Some(context), false, true),
        }
        assert!(!views.inspector_snapshot().unwrap().editable);
        enter(&mut ui, &mut rows, &views);
        assert!(views.take_edit_actions().is_empty());
        assert_eq!(graph.node(node).unwrap().property, NodeProperty::Float(1.));
    }
}

#[test]
fn property_v4_capability_refresh_retains_focused_unsubmitted_value_buffer() {
    let (views, mut ui, mut rows, graph, node, context) = tests::fixture_for(NodeTemplate::Float);
    let id = tests::control(&mut rows, "value", "blueprint-row-text");
    text(&mut ui, &mut rows, &views, id, "25.5");
    ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<eui::TextInput>()
            .unwrap()
            .set_cursor(2);
    });
    views.set_operation_availability(crate::blueprint_availability::BlueprintAvailability {
        pending: false,
        context: Some(context),
        blocked_reason: Some("正在核对可用操作，请稍候".into()),
        ..Default::default()
    });
    rows.sync(&mut ui, &views).unwrap();
    assert!(
        ui.runtime()
            .scene()
            .with_widget(id, |w| w
                .as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .is_read_only())
            .unwrap()
    );
    views.set_operation_availability(crate::blueprint_availability::BlueprintAvailability {
        pending: false,
        context: Some(context),
        blocked_reason: None,
        operations: [(
            "blueprint.property_set".into(),
            crate::blueprint_availability::BlueprintOperationState {
                enabled: true,
                reason: None,
            },
        )]
        .into_iter()
        .collect(),
    });
    rows.sync(&mut ui, &views).unwrap();
    assert_eq!(tests::control(&mut rows, "value", "blueprint-row-text"), id);
    assert_eq!(
        ui.runtime().scene().with_widget(id, |w| {
            let input = w.as_any().downcast_ref::<eui::TextInput>().unwrap();
            (
                input.text().to_owned(),
                input.cursor(),
                input.is_read_only(),
            )
        }),
        Some(("25.5".into(), 2, false))
    );
    assert_eq!(
        rows.draft_leases.values().copied().collect::<Vec<_>>(),
        vec![context]
    );
    assert!(views.take_edit_actions().is_empty());
    assert_eq!(graph.node(node).unwrap().property, NodeProperty::Float(1.));
    enter(&mut ui, &mut rows, &views);
    assert_eq!(views.take_edit_actions().len(), 1);
}
