//! 第四版普通节点属性的真实控件输入及租约回归；本地缓冲不是作者正文。
use super::*;
use blueprint_editor::{BlueprintEditKind, NodeProperty, NodeTemplate};
use cell_semantics::SemanticValue;

fn text(
    ui: &mut DeclarativeUi,
    rows: &mut BlueprintNodeInspector,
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

fn enter(ui: &mut DeclarativeUi, rows: &mut BlueprintNodeInspector, views: &BlueprintViews) {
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
        if commands == 0 {
            rows.sync(&mut ui, &views).unwrap();
            assert_eq!(ui.runtime().scene().focused_widget(), Some(id));
            assert!(views.inspector_snapshot().unwrap().pending.is_none());
        }
        if let Some(edit) = edits.first() {
            assert!(
                matches!(&edit.kind, BlueprintEditKind::SetProperty { value: SemanticValue::Number(value), .. }
                if value.to_bits() == after.parse::<f64>().unwrap().to_bits())
            );
        }
    }
}

#[test]
fn submitted_field_keeps_the_mounted_focus_until_author_delivery() {
    use crate::blueprint_actions::BlueprintPresentationState;

    let (views, mut ui, mut rows, graph, node, context) = tests::fixture_for(NodeTemplate::Float);
    let id = tests::control(&mut rows, "value", "blueprint-row-text");
    text(&mut ui, &mut rows, &views, id, "25");
    enter(&mut ui, &mut rows, &views);
    let edits = views.take_edit_actions();
    assert_eq!(edits.len(), 1);
    views.move_submission_result(&edits[0], true);

    for presentation in [
        BlueprintPresentationState::Qualified(context),
        BlueprintPresentationState::BusySuspended,
    ] {
        views.set_presentation_state(presentation, false, true);
        rows.sync(&mut ui, &views).unwrap();
        enter(&mut ui, &mut rows, &views);
        assert!(views.take_edit_actions().is_empty());
        assert_eq!(ui.runtime().scene().focused_widget(), Some(id));
        assert_eq!(text_value(&ui, id), Some("25".into()));
        assert_eq!(graph.node(node).unwrap().property, NodeProperty::Float(1.));
    }

    let next = BlueprintEditContext {
        project_revision: cell_project::ProjectRevision::new(2),
        document_revision: 2,
        ..context
    };
    let mut confirmed = (*graph).clone();
    confirmed.node_mut(node).unwrap().property = NodeProperty::Float(25.);
    views.set_applied_receipt(Some(crate::blueprint_actions::BlueprintAppliedReceipt {
        before: context,
        after: next,
    }));
    views.set_edit_context(Some(next), false, false);
    views.sync_author_snapshot(
        std::sync::Arc::new(confirmed),
        next,
        Some(node),
        String::new(),
    );
    rows.sync(&mut ui, &views).unwrap();
    assert_eq!(ui.runtime().scene().focused_widget(), Some(id));
    assert_eq!(text_value(&ui, id), Some("25".into()));
    assert_eq!(rows.frame.as_ref().unwrap().context, next);
    assert!(views.inspector_snapshot().unwrap().pending.is_none());
    assert!(views.take_edit_actions().is_empty());
}

#[test]
fn reopening_a_group_restores_the_pending_text_projection() {
    let (views, mut ui, mut rows, _, _, _) = tests::fixture_for(NodeTemplate::Float);
    let id = tests::control(&mut rows, "value", "blueprint-row-text");
    text(&mut ui, &mut rows, &views, id, "25");
    enter(&mut ui, &mut rows, &views);
    let edits = views.take_edit_actions();
    assert_eq!(edits.len(), 1);
    views.move_submission_result(&edits[0], true);

    rows.handle_action(
        &tests::group_action(&rows, PARAMETERS_GROUP, false),
        &views,
        &mut ui,
    );
    assert!(text_value(&ui, id).is_none());
    rows.handle_action(
        &tests::group_action(&rows, PARAMETERS_GROUP, true),
        &views,
        &mut ui,
    );
    let reopened = tests::control(&mut rows, "value", "blueprint-row-text");
    assert_ne!(reopened, id);
    assert_eq!(text_value(&ui, reopened), Some("25".into()));
    assert_eq!(
        views.inspector_snapshot().unwrap().pending,
        Some((Field::Value, "25".into()))
    );
    assert!(views.take_edit_actions().is_empty());
}

#[test]
fn rejected_field_restores_the_author_value_without_a_compensating_edit() {
    use cell_id::IdGeneratorExt;

    let (views, mut ui, mut rows, graph, node, _) = tests::fixture_for(NodeTemplate::Float);
    let id = tests::control(&mut rows, "value", "blueprint-row-text");
    text(&mut ui, &mut rows, &views, id, "25");
    enter(&mut ui, &mut rows, &views);
    let edits = views.take_edit_actions();
    assert_eq!(edits.len(), 1);
    let mut ids = cell_id::SequenceIdGenerator::new(872_500);
    let request = ids.generate();
    views.bind_field_submission(&edits[0], request, 7, 11);
    views.move_submission_result(&edits[0], true);
    rows.sync(&mut ui, &views).unwrap();

    views.field_submission_result(ids.generate(), 7, 11, false);
    assert!(views.inspector_snapshot().unwrap().pending.is_some());
    views.field_submission_result(request, 7, 11, false);
    rows.sync(&mut ui, &views).unwrap();
    assert!(views.inspector_snapshot().unwrap().pending.is_none());
    assert_eq!(text_value(&ui, id), Some("1".into()));
    assert_eq!(graph.node(node).unwrap().property, NodeProperty::Float(1.));
    assert!(views.take_edit_actions().is_empty());
}

#[test]
fn submitted_field_clears_from_the_inspector_after_selection_or_permission_changes() {
    for read_only in [false, true] {
        let (views, mut ui, mut rows, _, _, context) = tests::fixture_for(NodeTemplate::Float);
        let id = tests::control(&mut rows, "value", "blueprint-row-text");
        text(&mut ui, &mut rows, &views, id, "25");
        enter(&mut ui, &mut rows, &views);
        let edits = views.take_edit_actions();
        assert_eq!(edits.len(), 1);
        views.move_submission_result(&edits[0], true);
        rows.sync(&mut ui, &views).unwrap();
        if read_only {
            views.set_edit_context(Some(context), true, true);
        } else {
            views.set_selections(&[], None);
        }
        rows.sync(&mut ui, &views).unwrap();
        assert!(
            views
                .inspector_snapshot()
                .is_none_or(|snapshot| snapshot.pending.is_none())
        );
        assert_eq!(text_value(&ui, id), read_only.then(|| "1".into()));
        assert!(views.take_edit_actions().is_empty());
    }
}

fn text_value(ui: &DeclarativeUi, id: WidgetId) -> Option<String> {
    ui.runtime().scene().with_widget(id, |w| {
        w.as_any()
            .downcast_ref::<eui::TextInput>()
            .unwrap()
            .text()
            .to_owned()
    })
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
        layout_only_organization: false,
        connected_create: false,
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

#[test]
fn s2_context_keeps_draft_writable_without_field_or_choice_construction() {
    let (views, mut ui, mut rows, graph, node, context) = tests::fixture_for(NodeTemplate::Float);
    let id = tests::control(&mut rows, "value", "blueprint-row-text");
    text(&mut ui, &mut rows, &views, id, "12");
    let before = rows.work();
    views.set_edit_context(Some(context), false, true);
    rows.sync(&mut ui, &views).unwrap();
    text(&mut ui, &mut rows, &views, id, "123");
    rows.sync(&mut ui, &views).unwrap();
    assert_eq!(
        rows.work(),
        before,
        "context/pending status must not enumerate the schema"
    );
    assert!(rows.has_unconfirmed_draft(ui.runtime().scene()));
    assert_eq!(ui.runtime().scene().focused_widget(), Some(id));
    assert_eq!(
        ui.runtime().scene().with_widget(id, |w| {
            let input = w.as_any().downcast_ref::<eui::TextInput>().unwrap();
            (input.text().to_owned(), input.is_read_only())
        }),
        Some(("123".into(), false))
    );
    enter(&mut ui, &mut rows, &views);
    assert!(
        views.take_edit_actions().is_empty(),
        "Draft availability never bypasses confirmation admission"
    );
    assert_eq!(graph.node(node).unwrap().property, NodeProperty::Float(1.));
    assert!(rows.cancel_focused_draft(&mut ui, &views));
    assert!(views.take_edit_actions().is_empty());
}

#[test]
fn s2_values_touch_one_field_and_keep_another_focused_buffer() {
    let (views, mut ui, mut rows, graph, node, context) = tests::fixture_for(NodeTemplate::Float);
    let title = tests::control(&mut rows, "title", "blueprint-row-text");
    text(&mut ui, &mut rows, &views, title, "未确认的标题");
    ui.runtime_mut().scene_mut().with_widget_mut(title, |w| {
        w.as_any_mut()
            .downcast_mut::<eui::TextInput>()
            .unwrap()
            .set_cursor(3);
    });
    let before = rows.work();
    let mut updated = (*graph).clone();
    updated.node_mut(node).unwrap().property = NodeProperty::Float(17.25);
    let next = crate::blueprint_actions::BlueprintEditContext {
        project_revision: cell_project::ProjectRevision::new(2),
        document_revision: 2,
        ..context
    };
    views.set_edit_context(Some(next), false, false);
    views.sync_author_snapshot(
        std::sync::Arc::new(updated),
        next,
        Some(node),
        "accepted".into(),
    );
    rows.sync(&mut ui, &views).unwrap();
    let after = rows.work();
    assert_eq!(after.values - before.values, 1);
    assert_eq!(
        (
            after.descriptors,
            after.choices,
            after.reconciles,
            after.rows_created,
            after.rows_removed
        ),
        (
            before.descriptors,
            before.choices,
            before.reconciles,
            before.rows_created,
            before.rows_removed
        )
    );
    assert_eq!(
        tests::control(&mut rows, "title", "blueprint-row-text"),
        title
    );
    assert_eq!(
        ui.runtime().scene().with_widget(title, |w| {
            let input = w.as_any().downcast_ref::<eui::TextInput>().unwrap();
            (input.text().to_owned(), input.cursor())
        }),
        Some(("未确认的标题".into(), 3))
    );
    let value = tests::control(&mut rows, "value", "blueprint-row-text");
    assert_eq!(
        ui.runtime().scene().with_widget(value, |w| w
            .as_any()
            .downcast_ref::<eui::TextInput>()
            .unwrap()
            .text()
            .to_owned()),
        Some("17.25".into())
    );
    assert!(views.take_edit_actions().is_empty());
}

#[test]
fn s2_old_ack_cannot_replace_a_new_draft_and_own_successor_can_confirm_once() {
    use cell_id::IdGeneratorExt;
    let (views, mut ui, mut rows, graph, node, context) = tests::fixture_for(NodeTemplate::Float);
    let id = tests::control(&mut rows, "value", "blueprint-row-text");
    let mut ids = cell_id::SequenceIdGenerator::new(870_000);
    let request = ids.generate();
    text(&mut ui, &mut rows, &views, id, "10");
    enter(&mut ui, &mut rows, &views);
    let actions = views.take_edit_actions();
    assert_eq!(actions.len(), 1);
    views.bind_field_submission(&actions[0], request, 7, 11);
    views.move_submission_result(&actions[0], true);
    views.set_edit_context(Some(context), false, true);
    rows.sync(&mut ui, &views).unwrap();
    text(&mut ui, &mut rows, &views, id, "20");
    assert!(views.take_edit_actions().is_empty());
    views.field_submission_result(request, 7, 12, false); // retired Controller view
    assert!(views.inspector_snapshot().unwrap().pending.is_some());
    views.field_submission_result(ids.generate(), 7, 11, false); // unrelated command
    assert!(views.inspector_snapshot().unwrap().pending.is_some());
    views.field_submission_result(request, 7, 11, true);
    let next = crate::blueprint_actions::BlueprintEditContext {
        project_revision: cell_project::ProjectRevision::new(2),
        document_revision: 2,
        ..context
    };
    let mut updated = (*graph).clone();
    updated.node_mut(node).unwrap().property = NodeProperty::Float(10.);
    views.set_applied_receipt(Some(crate::blueprint_actions::BlueprintAppliedReceipt {
        before: context,
        after: next,
    }));
    views.set_edit_context(Some(next), false, false);
    views.sync_author_snapshot(
        std::sync::Arc::new(updated),
        next,
        Some(node),
        "accepted N".into(),
    );
    rows.sync(&mut ui, &views).unwrap();
    assert_eq!(
        ui.runtime().scene().with_widget(id, |w| w
            .as_any()
            .downcast_ref::<eui::TextInput>()
            .unwrap()
            .text()
            .to_owned()),
        Some("20".into())
    );
    assert!(rows.has_unconfirmed_draft(ui.runtime().scene()));
    enter(&mut ui, &mut rows, &views);
    let next_actions = views.take_edit_actions();
    assert!(
        matches!(next_actions.as_slice(), [action] if action.context == next && matches!(&action.kind,
        BlueprintEditKind::SetProperty { value: SemanticValue::Number(value), .. } if *value == 20.))
    );
    enter(&mut ui, &mut rows, &views);
    assert!(views.take_edit_actions().is_empty());
}

#[test]
fn s2_structure_reconcile_keeps_the_surviving_title_and_draft() {
    let (views, mut ui, mut rows, graph, node, context) =
        tests::fixture_for(NodeTemplate::FormatText);
    let title = tests::control(&mut rows, "title", "blueprint-row-text");
    text(&mut ui, &mut rows, &views, title, "结构变化中的草稿");
    let before = rows.work();
    let mut updated = (*graph).clone();
    updated.node_mut(node).unwrap().format_text_arguments = 2;
    let next = crate::blueprint_actions::BlueprintEditContext {
        project_revision: cell_project::ProjectRevision::new(2),
        document_revision: 2,
        ..context
    };
    views.set_edit_context(Some(next), false, false);
    views.sync_author_snapshot(
        std::sync::Arc::new(updated),
        next,
        Some(node),
        "structure".into(),
    );
    rows.sync(&mut ui, &views).unwrap();
    assert_eq!(rows.work().reconciles, before.reconciles + 1);
    assert_eq!(
        (rows.work().rows_created, rows.work().rows_removed),
        (before.rows_created, before.rows_removed)
    );
    assert_eq!(
        tests::control(&mut rows, "title", "blueprint-row-text"),
        title
    );
    assert_eq!(ui.runtime().scene().focused_widget(), Some(title));
    assert_eq!(
        ui.runtime().scene().with_widget(title, |w| w
            .as_any()
            .downcast_ref::<eui::TextInput>()
            .unwrap()
            .text()
            .to_owned()),
        Some("结构变化中的草稿".into())
    );
    assert!(views.take_edit_actions().is_empty());
}

#[test]
fn s2_a_different_field_can_hold_a_draft_while_the_original_command_is_pending() {
    use cell_id::IdGeneratorExt;
    let (views, mut ui, mut rows, graph, node, context) = tests::fixture_for(NodeTemplate::Float);
    let value = tests::control(&mut rows, "value", "blueprint-row-text");
    let title = tests::control(&mut rows, "title", "blueprint-row-text");
    let request = cell_id::SequenceIdGenerator::new(871_000).generate();
    text(&mut ui, &mut rows, &views, value, "2");
    enter(&mut ui, &mut rows, &views);
    let edits = views.take_edit_actions();
    assert_eq!(edits.len(), 1);
    views.bind_field_submission(&edits[0], request, 7, 11);
    views.move_submission_result(&edits[0], true);
    views.set_edit_context(Some(context), false, true);
    rows.sync(&mut ui, &views).unwrap();
    text(&mut ui, &mut rows, &views, title, "下一个字段");
    assert!(rows.has_unconfirmed_draft(ui.runtime().scene()));
    assert!(views.take_edit_actions().is_empty());
    let next = crate::blueprint_actions::BlueprintEditContext {
        project_revision: cell_project::ProjectRevision::new(2),
        document_revision: 2,
        ..context
    };
    views.field_submission_result(request, 7, 11, true);
    views.set_applied_receipt(Some(crate::blueprint_actions::BlueprintAppliedReceipt {
        before: context,
        after: next,
    }));
    views.set_edit_context(Some(next), false, false);
    let mut updated = (*graph).clone();
    updated.node_mut(node).unwrap().property = NodeProperty::Float(2.);
    views.sync_author_snapshot(
        std::sync::Arc::new(updated),
        next,
        Some(node),
        "N accepted".into(),
    );
    rows.sync(&mut ui, &views).unwrap();
    assert!(
        rows.submitted.is_none(),
        "retiring N must release its presentation marker even while another Draft is newer"
    );
    assert_eq!(
        ui.runtime().scene().with_widget(title, |w| w
            .as_any()
            .downcast_ref::<eui::TextInput>()
            .unwrap()
            .text()
            .to_owned()),
        Some("下一个字段".into())
    );
    enter(&mut ui, &mut rows, &views);
    let edits = views.take_edit_actions();
    assert!(
        matches!(edits.as_slice(), [edit] if edit.context == next && matches!(&edit.kind,
        BlueprintEditKind::SetProperty { name, value: SemanticValue::Text(value), .. }
            if name == "blueprint.title" && value == "下一个字段"))
    );
}

#[test]
fn s2_real_field_addition_preserves_the_surviving_focused_control() {
    let (views, mut ui, mut rows, _, _, _) = tests::fixture_for(NodeTemplate::Float);
    let title = tests::control(&mut rows, "title", "blueprint-row-text");
    ui.runtime_mut().scene_mut().request_focus(title);
    ui.runtime_mut()
        .scene_mut()
        .update(math::Vec2::new(400., 600.), Default::default());
    let before = rows.work();
    rows.handle_action(
        &tests::group_action(&rows, ADVANCED_GROUP, true),
        &views,
        &mut ui,
    );
    let geometry = [Field::X, Field::Y, Field::Width, Field::Height];
    assert_eq!(
        rows.work().rows_created,
        before.rows_created + GEOMETRY_PAIRS.len() as u64
    );
    for field in geometry {
        tests::control(&mut rows, &field.key(), "blueprint-row-number");
    }
    assert_eq!(rows.work().rows_removed, before.rows_removed);
    assert_eq!(rows.work().reconciles, before.reconciles + 1);
    assert_eq!(
        tests::control(&mut rows, "title", "blueprint-row-text"),
        title
    );
    assert_eq!(ui.runtime().scene().focused_widget(), Some(title));
    rows.handle_action(
        &tests::group_action(&rows, ADVANCED_GROUP, false),
        &views,
        &mut ui,
    );
    assert_eq!(
        rows.work().rows_removed,
        before.rows_removed + GEOMETRY_PAIRS.len() as u64
    );
    assert!(
        geometry
            .iter()
            .all(|field| !rows.bindings.contains_key(field))
    );
    assert_eq!(
        tests::control(&mut rows, "title", "blueprint-row-text"),
        title
    );
    assert!(views.take_edit_actions().is_empty());
}

#[test]
fn s2_ime_preedit_survives_the_previous_normalized_value_ack() {
    use cell_id::IdGeneratorExt;
    let (views, mut ui, mut rows, graph, node, context) = tests::fixture_for(NodeTemplate::Float);
    let id = tests::control(&mut rows, "value", "blueprint-row-text");
    let request = cell_id::SequenceIdGenerator::new(872_000).generate();
    text(&mut ui, &mut rows, &views, id, "2.00");
    enter(&mut ui, &mut rows, &views);
    let submitted = views.take_edit_actions();
    assert_eq!(submitted.len(), 1);
    views.bind_field_submission(&submitted[0], request, 7, 11);
    views.move_submission_result(&submitted[0], true);
    views.set_edit_context(Some(context), false, true);
    rows.sync(&mut ui, &views).unwrap();

    let selected = ui.runtime_mut().scene_mut().update_with_event(
        math::Vec2::new(400., 600.),
        Default::default(),
        eui::UiEventKind::Command(eui::UiCommandEvent {
            command: eui::UiCommand::SelectAll,
            text: None,
        }),
    );
    for action in &selected.actions {
        rows.handle_action(action, &views, &mut ui);
    }
    let generation = views.inspector_draft_generation();
    let preedit = ui.runtime_mut().scene_mut().update_with_event(
        math::Vec2::new(400., 600.),
        Default::default(),
        eui::UiEventKind::Ime(eui::UiImeEvent {
            preedit: "3".into(),
            cursor: Some((0, 1)),
        }),
    );
    assert!(
        !preedit
            .actions
            .iter()
            .any(|action| action.kind == UiActionKind::ValueChanged)
    );
    for action in &preedit.actions {
        rows.handle_action(action, &views, &mut ui);
    }
    let composing = ui
        .runtime()
        .scene()
        .with_widget(id, |widget| {
            let input = widget.as_any().downcast_ref::<eui::TextInput>().unwrap();
            (
                input.text().to_owned(),
                input.preedit().to_owned(),
                input.cursor(),
            )
        })
        .unwrap();
    assert_eq!((&composing.0[..], &composing.1[..]), ("2.00", "3"));
    assert_eq!(views.inspector_draft_generation(), generation);
    assert!(views.take_edit_actions().is_empty());

    views.field_submission_result(request, 7, 11, true);
    let next = crate::blueprint_actions::BlueprintEditContext {
        project_revision: cell_project::ProjectRevision::new(2),
        document_revision: 2,
        ..context
    };
    views.set_applied_receipt(Some(crate::blueprint_actions::BlueprintAppliedReceipt {
        before: context,
        after: next,
    }));
    views.set_edit_context(Some(next), false, false);
    let mut accepted = (*graph).clone();
    accepted.node_mut(node).unwrap().property = NodeProperty::Float(2.);
    views.sync_author_snapshot(
        std::sync::Arc::new(accepted),
        next,
        Some(node),
        "previous value accepted".into(),
    );
    rows.sync(&mut ui, &views).unwrap();
    assert_eq!(
        views.inspector_draft_generation(),
        generation,
        "the regression must protect composition without pretending preedit emitted ValueChanged"
    );
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(id, |widget| {
                let input = widget.as_any().downcast_ref::<eui::TextInput>().unwrap();
                (
                    input.text().to_owned(),
                    input.preedit().to_owned(),
                    input.cursor(),
                )
            })
            .unwrap(),
        composing,
        "the older normalized ACK must preserve the newer composition and cursor"
    );
    assert_eq!(ui.runtime().scene().focused_widget(), Some(id));
    assert!(rows.has_unconfirmed_draft(ui.runtime().scene()));
    assert!(views.take_edit_actions().is_empty());
    assert_eq!(
        views
            .inspector_snapshot()
            .unwrap()
            .fields
            .iter()
            .find(|spec| spec.field == blueprint_editor::inspector_schema::Field::Value)
            .unwrap()
            .value,
        "2"
    );

    let committed = ui.runtime_mut().scene_mut().update_with_event(
        math::Vec2::new(400., 600.),
        Default::default(),
        eui::UiEventKind::Text(eui::UiTextEvent { text: "3".into() }),
    );
    for action in &committed.actions {
        rows.handle_action(action, &views, &mut ui);
    }
    assert!(
        views.take_edit_actions().is_empty(),
        "IME commit is still a local Draft"
    );
    enter(&mut ui, &mut rows, &views);
    assert!(
        matches!(views.take_edit_actions().as_slice(), [edit] if edit.context == next
        && matches!(&edit.kind, BlueprintEditKind::SetProperty { value: SemanticValue::Number(value), .. } if *value == 3.))
    );
}

#[test]
fn flow_output_buttons_send_one_edit_on_activation() {
    for (template, field, operation, output_key) in [
        (NodeTemplate::SwitchOnString, Field::FlowAdd, "add", None),
        (
            NodeTemplate::Sequence,
            Field::FlowRemove(1),
            "remove",
            Some(1),
        ),
    ] {
        let (views, mut ui, mut rows, graph, node, _) = tests::fixture_for(template);
        let id = tests::control(&mut rows, &field.key(), "blueprint-row-action");
        let original = graph.node(node).unwrap().pin_count();
        let point = ui
            .runtime()
            .scene()
            .with_widget(id, |w| {
                let bounds = w.bounds();
                (bounds.min + bounds.max) * 0.5
            })
            .unwrap();
        for down in [true, false] {
            let frame = ui.runtime_mut().scene_mut().update(
                math::Vec2::new(400., 600.),
                eui::UiInput {
                    pointer: Some(eui::PointerState {
                        position: point,
                        pressed: down,
                        released: !down,
                    }),
                    pointer_pressed: down,
                    ..Default::default()
                },
            );
            for action in &frame.actions {
                rows.handle_action(action, &views, &mut ui);
            }
            let edits = views.take_edit_actions();
            if down {
                assert!(edits.is_empty());
                continue;
            }
            assert!(matches!(edits.as_slice(), [edit] if matches!(
                &edit.kind, BlueprintEditKind::SetProperty { node: target, name, value: SemanticValue::Object(args) }
                if *target == node && name == "blueprint.flow_outputs"
                    && args.get("flow.action") == Some(&SemanticValue::Text(operation.into()))
                    && args.get("flow.key").cloned() == output_key.map(SemanticValue::Integer)
            )));
        }
        assert_eq!(graph.node(node).unwrap().pin_count(), original);
    }
}
