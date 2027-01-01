use super::*;

#[test]
fn continuous_confirmations_keep_busy_candidate_and_require_explicit_new_confirmation() {
    let (views, mut ui, mut rows, original, node, owner) = fixture("OverlayPanel");
    let name = control(&mut rows, "widget.name", "ui-row-text");
    let content = control(&mut rows, "widget.text", "ui-row-text");
    rows.begin_action_batch(&views);
    confirm(&mut rows, &views, &mut ui, name, "Login Title");
    rows.finish_dispatch(name, UiInspectorDispatchResult::Pending);
    views.set_busy(true);
    confirm(&mut rows, &views, &mut ui, content, "欢迎登录");
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(text(&ui, name).0, "Login Title");
    let rejected = text(&ui, content);
    assert_eq!(rejected.0, "欢迎登录");
    assert!(rejected.1.unwrap().contains("尚未接受"));
    let actions = views.drain_actions();
    assert!(
        matches!(actions.as_slice(), [crate::UiAuthorAction::SetProperty { revision: 7, property, .. }] if property == "name")
    );
    let mut after_name = (*original).clone();
    after_name.nodes.get_mut(&node).unwrap().name = "Login Title".into();
    views.set_document(Some(Arc::new(after_name.clone())), 8);
    views.set_selection(Some(node));
    views.set_busy(false);
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(text(&ui, content).0, "欢迎登录");
    assert!(text(&ui, content).1.is_some());
    assert!(
        views.drain_actions().is_empty(),
        "receipt does not retry a rejected candidate"
    );
    rows.begin_action_batch(&views);
    // 新的明确确认使用新建立的租约，
    // 不替换前次请求的基线，也不在后台重试前次请求。
    rows.handle_action(
        &UiAction::new(content, UiActionKind::Submitted)
            .with_value(UiActionValue::Text("欢迎登录".into())),
        &views,
        &mut ui,
    );
    assert!(
        matches!(views.drain_actions().as_slice(), [crate::UiAuthorAction::SetProperty { revision: 8, property, .. }] if property == "text")
    );
    after_name.nodes.get_mut(&node).unwrap().text = "欢迎登录".into();
    views.set_document(Some(Arc::new(after_name)), 9);
    views.set_selection(Some(node));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(rows.submitted_count() == 0);
    assert_eq!(text(&ui, content), ("欢迎登录".into(), None));
}

#[test]
fn newer_busy_candidate_on_same_field_does_not_overwrite_already_sent_confirmation() {
    let (views, mut ui, mut rows, original, node, owner) = fixture("OverlayPanel");
    let input = control(&mut rows, "widget.text", "ui-row-text");
    rows.begin_action_batch(&views);
    confirm(
        &mut rows,
        &views,
        &mut ui,
        input,
        "First accepted candidate",
    );
    rows.finish_dispatch(input, UiInspectorDispatchResult::Pending);
    views.set_busy(true);
    rows.begin_action_batch(&views);
    confirm(
        &mut rows,
        &views,
        &mut ui,
        input,
        "Second unaccepted candidate",
    );
    let key = rows
        .current
        .iter()
        .find(|key| key.field == "widget.text")
        .unwrap();
    assert_eq!(
        rows.row_submitted(key).unwrap().pending.as_ref().unwrap().value,
        "First accepted candidate"
    );
    assert_eq!(
        rows.row_submitted(key).unwrap().rejected.as_ref().unwrap().0,
        "Second unaccepted candidate"
    );
    assert_eq!(views.drain_actions().len(), 1);
    let mut after = (*original).clone();
    after.nodes.get_mut(&node).unwrap().text = "First accepted candidate".into();
    views.set_document(Some(Arc::new(after)), 8);
    views.set_selection(Some(node));
    views.set_busy(false);
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(text(&ui, input).0, "Second unaccepted candidate");
    assert!(text(&ui, input).1.unwrap().contains("尚未接受"));
    assert!(views.drain_actions().is_empty());
}

#[test]
fn queued_old_row_never_adopts_a_new_selection_before_reconciliation() {
    let (views, mut ui, mut rows, original, node, _) = fixture("OverlayPanel");
    let input = control(&mut rows, "widget.text", "ui-row-text");
    let mut next = (*original).clone();
    let other = UiLayoutNode::new("Button");
    let other_id = other.id;
    let slot = *next.layout(node).unwrap();
    next.nodes
        .get_mut(&next.root)
        .unwrap()
        .children
        .push(ChildLink {
            public_slot: None,
            child: other_id,
            slot,
        });
    next.nodes.insert(other_id, other);
    views.set_document(Some(Arc::new(next)), 8);
    views.set_selection(Some(other_id));
    rows.begin_action_batch(&views);
    assert!(
        rows.handle_action(
            &UiAction::new(input, UiActionKind::Submitted)
                .with_value(UiActionValue::Text("old field".into())),
            &views,
            &mut ui
        )
    );
    assert!(views.drain_actions().is_empty());
    assert!(rows.submitted_count() == 0);
}

#[test]
fn conflict_receipt_does_not_replace_candidate_with_an_external_revision_value() {
    let (views, mut ui, mut rows, original, node, owner) = fixture("OverlayPanel");
    let input = control(&mut rows, "widget.text", "ui-row-text");
    rows.begin_action_batch(&views);
    confirm(&mut rows, &views, &mut ui, input, "My confirmed candidate");
    rows.finish_dispatch(input, UiInspectorDispatchResult::Pending);
    views.drain_actions();
    views.set_busy(true);
    views.set_error(Some("编辑 UI…".into()));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let mut external = (*original).clone();
    external.nodes.get_mut(&node).unwrap().text = "Externally changed".into();
    views.set_document(Some(Arc::new(external)), 8);
    views.set_selection(Some(node));
    views.set_busy(false);
    views.set_error(Some("原基线冲突".into()));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(text(&ui, input).0, "My confirmed candidate");
    assert!(text(&ui, input).1.unwrap().contains("原基线冲突"));
    assert!(views.drain_actions().is_empty());
}

#[test]
fn unrelated_revision_does_not_settle_a_nonmatching_field_candidate() {
    let (views, mut ui, mut rows, original, node, owner) = fixture("OverlayPanel");
    let input = control(&mut rows, "widget.text", "ui-row-text");
    rows.begin_action_batch(&views);
    confirm(&mut rows, &views, &mut ui, input, "Unsettled candidate");
    rows.finish_dispatch(input, UiInspectorDispatchResult::Pending);
    views.drain_actions();
    views.set_document(Some(original), 8);
    views.set_selection(Some(node));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(text(&ui, input).0, "Unsettled candidate");
    assert!(text(&ui, input).1.unwrap().contains("未匹配"));
    rows.finish_dispatch(
        input,
        UiInspectorDispatchResult::Rejected("精确的原请求冲突".into()),
    );
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(text(&ui, input).0, "Unsettled candidate");
    assert!(text(&ui, input).1.unwrap().contains("精确的原请求冲突"));
    assert!(views.drain_actions().is_empty());
}

#[test]
fn slot_receipt_compares_normalized_candidate_instead_of_display_spelling() {
    let (views, mut ui, mut rows, original, node, owner) = fixture("OverlayPanel");
    let input = control(&mut rows, "slot.item.margin", "ui-row-text");
    rows.begin_action_batch(&views);
    confirm(&mut rows, &views, &mut ui, input, "4.0");
    let actions = views.drain_actions();
    let [crate::UiAuthorAction::SetSlots { edits, .. }] = actions.as_slice() else {
        panic!("expected one confirmed margin command");
    };
    let mut next = (*original).clone();
    next.nodes.get_mut(&next.root).unwrap().children[0].slot = edits[0].1;
    views.set_document(Some(Arc::new(next)), 8);
    views.set_selection(Some(node));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(rows.submitted_count() == 0);
    assert_eq!(text(&ui, input), ("4".into(), None));
    assert!(matches_field_value(
        &UiInspectorFieldSpec {
            key: "slot.item.width".into(),
            label: "宽度".into(),
            value: "120px".into(),
            editor: UiInspectorEditorKind::Length,
            choices: vec![],
            attribute: None,
            mixed: false,
            min: None,
            max: None,
            step: None,
            unit: None,
            tooltip: None,
            default_value: None,
        },
        "120"
    ));
}

#[test]
fn same_frame_confirmation_keeps_original_lease_after_a_synchronous_first_result() {
    let (views, mut ui, mut rows, original, node, _) = fixture("OverlayPanel");
    let name = control(&mut rows, "widget.name", "ui-row-text");
    let content = control(&mut rows, "widget.text", "ui-row-text");
    rows.begin_action_batch(&views);
    confirm(&mut rows, &views, &mut ui, name, "First");
    views.drain_actions();
    rows.finish_dispatch(name, UiInspectorDispatchResult::Completed);
    let mut next = (*original).clone();
    next.nodes.get_mut(&node).unwrap().name = "First".into();
    views.set_document(Some(Arc::new(next)), 8);
    views.set_selection(Some(node));
    // 这些动作产生于修订号为 7 的同一个 Input 帧。
    confirm(&mut rows, &views, &mut ui, content, "Second");
    assert!(views.drain_actions().is_empty());
    assert!(text(&ui, content).1.unwrap().contains("基线"));
    rows.begin_action_batch(&views);
    rows.handle_action(
        &UiAction::new(content, UiActionKind::Submitted)
            .with_value(UiActionValue::Text("Second".into())),
        &views,
        &mut ui,
    );
    assert!(matches!(
        views.drain_actions().as_slice(),
        [crate::UiAuthorAction::SetProperty { revision: 8, .. }]
    ));
}

#[test]
fn cancelling_rejected_field_restores_author_value_and_suppresses_cancelled_blur() {
    let (views, mut ui, mut rows, original, node, owner) = fixture("OverlayPanel");
    let input = control(&mut rows, "widget.text", "ui-row-text");
    let other = control(&mut rows, "widget.name", "ui-row-text");
    ui.runtime_mut().scene_mut().request_focus(input);
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(360., 600.), Default::default());
    rows.begin_action_batch(&views);
    confirm(&mut rows, &views, &mut ui, input, "Rejected candidate");
    views.drain_actions();
    rows.finish_dispatch(
        input,
        UiInspectorDispatchResult::Rejected("Conflict".into()),
    );
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(rows.cancel_focused_draft(&mut ui, &views));
    ui.runtime_mut().scene_mut().request_focus(other);
    let cancelled_frame = ui.runtime_mut().scene_mut().update(
        Vec2::new(360., 600.),
        eui::UiInput {
            cancel: true,
            ..Default::default()
        },
    );
    assert!(
        !cancelled_frame
            .actions
            .iter()
            .any(|action| action.source == input && action.kind == UiActionKind::Submitted)
    );
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(text(&ui, input), (original.nodes[&node].text.clone(), None));
    assert!(rows.submitted_count() == 0);
    assert!(views.drain_actions().is_empty());
    // 这一次取消引起的失焦被抑制后，恢复模板的正常策略。
    ui.runtime_mut().scene_mut().request_focus(input);
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(360., 600.), Default::default());
    ui.runtime_mut().scene_mut().request_focus(other);
    let ordinary_blur = ui
        .runtime_mut()
        .scene_mut()
        .update(Vec2::new(360., 600.), Default::default());
    assert!(
        ordinary_blur
            .actions
            .iter()
            .any(|action| action.source == input && action.kind == UiActionKind::Submitted)
    );
}

#[test]
fn cancel_does_not_drop_a_dispatched_pending_confirmation_or_its_late_result() {
    let (views, mut ui, mut rows, original, node, owner) = fixture("OverlayPanel");
    let input = control(&mut rows, "widget.text", "ui-row-text");
    ui.runtime_mut().scene_mut().request_focus(input);
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(360., 600.), Default::default());
    rows.begin_action_batch(&views);
    confirm(&mut rows, &views, &mut ui, input, "Dispatched candidate");
    rows.finish_dispatch(input, UiInspectorDispatchResult::Pending);
    views.set_busy(true);
    assert!(rows.cancel_focused_draft(&mut ui, &views));
    let key = rows
        .current
        .iter()
        .find(|key| key.field == "widget.text")
        .unwrap();
    assert!(rows.row_submitted(key).unwrap().pending.is_some());
    assert_eq!(
        views.drain_actions().len(),
        1,
        "cancel does not remove the original request"
    );
    let mut accepted = (*original).clone();
    accepted.nodes.get_mut(&node).unwrap().text = "Dispatched candidate".into();
    views.set_document(Some(Arc::new(accepted)), 8);
    views.set_selection(Some(node));
    views.set_busy(false);
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(rows.submitted_count() == 0);
    assert_eq!(text(&ui, input), ("Dispatched candidate".into(), None));
    assert!(
        views.drain_actions().is_empty(),
        "cancel does not generate compensation"
    );
}

#[test]
fn modal_focus_scope_keeps_inspector_cancel_from_stealing_its_focus() {
    let (views, _, _, _, _, owner) = fixture("OverlayPanel");
    let mut factories = eui::WidgetFactoryRegistry::new();
    eui_components::register_declarative_factories(&mut factories).unwrap();
    views.register_factories(&mut factories).unwrap();
    let xml = format!(
        "<OverlayPanel><TabView selected-key=\"ui\">{}</TabView><Modal id=\"blocking-modal\" visible=\"false\"><TextInput id=\"modal-input\"/></Modal></OverlayPanel>",
        crate::INSPECTOR_TEMPLATE
    );
    let mut ui = DeclarativeUi::new_with_theme(
        &xml,
        crate::INSPECTOR_STYLES,
        &factories,
        BTreeMap::<String, UiValue>::new(),
        Theme::dark(),
        FontAtlas::default(),
    )
    .unwrap();
    let mut rows = UiWidgetInspector::new(ui.output()).unwrap();
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let modal = ui.output().id("blocking-modal").unwrap();
    let modal_input = ui.output().id("modal-input").unwrap();
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut(modal, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::Modal>()
                .unwrap()
                .set_visible(true)
        });
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(600., 600.), Default::default());
    ui.runtime_mut().scene_mut().request_focus(modal_input);
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(600., 600.), Default::default());
    assert!(
        ui.runtime()
            .scene()
            .overlay_manager()
            .focus_scopes()
            .next()
            .is_some()
    );
    assert!(!rows.cancel_focused_draft(&mut ui, &views));
    assert_eq!(ui.runtime().scene().focused_widget(), Some(modal_input));
    assert!(views.drain_actions().is_empty());
}

#[test]
fn same_pending_candidate_is_confirmed_once_before_author_receipt() {
    let (views, mut ui, mut rows, _, _, _) = fixture("OverlayPanel");
    let input = control(&mut rows, "widget.name", "ui-row-text");
    rows.begin_action_batch(&views);
    confirm(&mut rows, &views, &mut ui, input, "Confirmed once");
    for _ in 0..2 {
        rows.handle_action(
            &UiAction::new(input, UiActionKind::Submitted)
                .with_value(UiActionValue::Text("Confirmed once".into())),
            &views,
            &mut ui,
        );
    }
    rows.begin_action_batch(&views);
    rows.handle_action(
        &UiAction::new(input, UiActionKind::Submitted)
            .with_value(UiActionValue::Text("Confirmed once".into())),
        &views,
        &mut ui,
    );
    assert_eq!(views.drain_actions().len(), 1);
}

#[test]
fn dispatch_failure_keeps_text_through_unfocus_and_later_revision_refresh() {
    let (views, mut ui, mut rows, original, node, owner) = fixture("OverlayPanel");
    let input = control(&mut rows, "widget.text", "ui-row-text");
    rows.begin_action_batch(&views);
    confirm(&mut rows, &views, &mut ui, input, "保留的确认候选");
    views.drain_actions();
    rows.finish_dispatch(
        input,
        UiInspectorDispatchResult::Rejected("原基线冲突".into()),
    );
    views.set_document(Some(original), 8);
    views.set_selection(Some(node));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(text(&ui, input).0, "保留的确认候选");
    assert!(text(&ui, input).1.unwrap().contains("原基线冲突"));
    assert!(views.drain_actions().is_empty());
    views.set_selection(None);
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(rows.submitted_count() == 0);
    assert!(
        !rows.handle_action(
            &UiAction::new(input, UiActionKind::Submitted)
                .with_value(UiActionValue::Text("旧候选".into())),
            &views,
            &mut ui
        )
    );
    assert!(views.drain_actions().is_empty());
}

#[test]
fn whitespace_text_is_a_meaningful_edit_and_not_trimmed_as_duplicate() {
    let (views, mut ui, mut rows, _, _, _) = fixture("OverlayPanel");
    let input = control(&mut rows, "widget.text", "ui-row-text");
    rows.begin_action_batch(&views);
    confirm(&mut rows, &views, &mut ui, input, "  ");
    assert!(
        matches!(views.drain_actions().as_slice(), [crate::UiAuthorAction::SetProperty { value: cell_semantics::SemanticValue::Text(value), .. }] if value == "  ")
    );
}

#[test]
fn attribute_reset_routes_one_null_batch_and_reveals_css_without_changing_the_stylesheet() {
    let (views, mut ui, mut rows, original, node, owner) = fixture("OverlayPanel");
    let mut document = (*original).clone();
    document.nodes.get_mut(&node).unwrap().tag = "Label".into();
    document
        .nodes
        .get_mut(&node)
        .unwrap()
        .attributes
        .insert("font-size".into(), "34".into());
    document.stylesheet = "Label { font-size: 21; }".into();
    views.set_document(Some(Arc::new(document.clone())), 10);
    views.set_selection(Some(node));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let input = control(&mut rows, "attribute.font-size", "ui-row-text");
    let reset = control(&mut rows, "attribute.font-size", "ui-row-reset");
    ui.runtime()
        .scene()
        .with_widget(reset, |widget| {
            let button = widget.as_any().downcast_ref::<eui::Button>().unwrap();
            assert_eq!(
                button.icon_ref(),
                Some(&cell_icons::builtin::actions::RESET)
            );
            assert!(button.label().is_empty());
            assert_eq!(button.icon_size(), 13.);
            let style = button.style();
            for state in [style.normal, style.hover, style.pressed, style.disabled] {
                assert!(state.border_color.is_none());
            }
            assert_eq!(style.normal.background.a(), 0);
            assert_eq!(style.disabled.background.a(), 0);
            assert_ne!(style.hover.background, style.normal.background);
        })
        .unwrap();
    rows.begin_action_batch(&views);
    assert!(rows.handle_action(
        &UiAction::new(reset, UiActionKind::Activated),
        &views,
        &mut ui
    ));
    assert!(
        matches!(views.drain_actions().as_slice(), [crate::UiAuthorAction::SetProperties { edits, revision: 10 }] if edits.len() == 1 && edits[0].value == cell_semantics::SemanticValue::Null)
    );
    document
        .nodes
        .get_mut(&node)
        .unwrap()
        .attributes
        .remove("font-size");
    views.set_document(Some(Arc::new(document.clone())), 11);
    views.set_selection(Some(node));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(text(&ui, input), ("21".into(), None));
    assert_eq!(document.stylesheet, "Label { font-size: 21; }");
    assert!(
        !ui.runtime()
            .scene()
            .with_widget(reset, |widget| widget.is_enabled())
            .unwrap()
    );
    assert_eq!(
        control(&mut rows, "attribute.font-size", "ui-row-text"),
        input
    );
}

#[test]
fn attribute_text_keeps_literal_spaces_and_default_blur_does_not_materialize_an_override() {
    let (views, mut ui, mut rows, original, node, owner) = fixture("OverlayPanel");
    let mut document = (*original).clone();
    document.nodes.get_mut(&node).unwrap().tag = "TextInput".into();
    document
        .nodes
        .get_mut(&node)
        .unwrap()
        .attributes
        .insert("placeholder".into(), "多个值".into());
    views.set_document(Some(Arc::new(document)), 10);
    views.set_selection(Some(node));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let placeholder = control(&mut rows, "attribute.placeholder", "ui-row-text");
    assert_eq!(
        text(&ui, placeholder).0,
        "多个值",
        "an authored literal is not mixed selection"
    );
    rows.begin_action_batch(&views);
    confirm(&mut rows, &views, &mut ui, placeholder, "  多个值  ");
    assert!(
        matches!(views.drain_actions().as_slice(), [crate::UiAuthorAction::SetProperties { edits, .. }] if edits[0].value == cell_semantics::SemanticValue::Text("  多个值  ".into()))
    );
    let font = control(&mut rows, "attribute.font-size", "ui-row-text");
    rows.begin_action_batch(&views);
    rows.handle_action(
        &UiAction::new(font, UiActionKind::Submitted).with_value(UiActionValue::Text("".into())),
        &views,
        &mut ui,
    );
    assert!(views.drain_actions().is_empty());
}

#[test]
fn declared_visibility_and_alignment_emit_one_revision_bound_intent() {
    let (views, mut ui, mut rows, original, node, _) = fixture("OverlayPanel");
    let visible = control(&mut rows, "widget.visible", "ui-row-boolean");
    assert!(rows.handle_action(
        &UiAction::new(visible, UiActionKind::ValueChanged).with_value(UiActionValue::Bool(false)),
        &views,
        &mut ui,
    ));
    let actions = views.drain_actions();
    assert!(
        matches!(actions.as_slice(), [crate::author_view::UiAuthorAction::SetProperty {
            node: target, revision: 7, property, value: cell_semantics::SemanticValue::Bool(false)
        }] if *target == node && property == "visible")
    );
    assert!(original.nodes[&node].visible);
    let alignment = control(&mut rows, "slot.overlay.horizontal", "ui-row-alignment");
    assert!(
        rows.handle_action(
            &UiAction::new(alignment, UiActionKind::SelectionChanged)
                .with_value(UiActionValue::Text("End".into())),
            &views,
            &mut ui,
        )
    );
    let actions = views.drain_actions();
    assert!(
        matches!(actions.as_slice(), [crate::author_view::UiAuthorAction::SetSlots {
            edits, revision: 7, generation: None
        }] if matches!(edits.as_slice(), [(target, StoredSlot::Overlay {
            horizontal: StoredAlign::End, vertical: StoredAlign::Start, ..
        })] if *target == node))
    );
    assert!(matches!(
        original.layout(node),
        Some(StoredSlot::Overlay {
            horizontal: StoredAlign::Start,
            ..
        })
    ));
}

#[test]
fn text_edit_uses_frozen_revision_and_does_not_mutate_author_document() {
    let (views, mut ui, mut rows, original, node, owner) = fixture("OverlayPanel");
    let input = control(&mut rows, "widget.name", "ui-row-text");
    ui.runtime_mut().scene_mut().request_focus(input);
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(360., 600.), Default::default());
    assert!(
        rows.handle_action(
            &UiAction::new(input, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Text("Draft".into())),
            &views,
            &mut ui,
        )
    );
    assert!(views.drain_actions().is_empty());
    let original_name = original.nodes[&node].name.clone();

    // 编辑器聚焦时保留字段；期间出现的作者修订变化，
    // 会使首次输入时建立的租约失效。
    let next = (*original).clone();
    views.set_document(Some(Arc::new(next)), 8);
    views.set_selection(Some(node));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(
        rows.handle_action(
            &UiAction::new(input, UiActionKind::Submitted)
                .with_value(UiActionValue::Text("Draft".into())),
            &views,
            &mut ui,
        )
    );
    assert!(views.drain_actions().is_empty());
    assert_eq!(original.nodes[&node].name, original_name);
}

#[test]
fn readonly_and_selection_change_reject_stale_field_actions() {
    let (views, mut ui, mut rows, _, node, owner) = fixture("OverlayPanel");
    let input = control(&mut rows, "widget.name", "ui-row-text");
    views.set_read_only(true);
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(
        rows.handle_action(
            &UiAction::new(input, UiActionKind::Submitted)
                .with_value(UiActionValue::Text("Forbidden".into())),
            &views,
            &mut ui,
        )
    );
    assert!(views.drain_actions().is_empty());
    views.set_read_only(false);
    views.set_selection(Some(node));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let previous = input;
    views.set_selection(None);
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(
        !rows.handle_action(
            &UiAction::new(previous, UiActionKind::Submitted)
                .with_value(UiActionValue::Text("Stale".into())),
            &views,
            &mut ui,
        )
    );
    assert!(views.drain_actions().is_empty());
}

#[test]
fn stable_field_identity_survives_revision_and_releases_on_new_target() {
    let (views, mut ui, mut rows, original, node, owner) = fixture("OverlayPanel");
    let input = control(&mut rows, "widget.name", "ui-row-text");
    let mut updated = (*original).clone();
    updated.nodes.get_mut(&node).unwrap().name = "Updated".into();
    views.set_document(Some(Arc::new(updated)), 8);
    views.set_selection(Some(node));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(control(&mut rows, "widget.name", "ui-row-text"), input);
    assert_eq!(
        ui.runtime().scene().with_widget(input, |widget| widget
            .as_any()
            .downcast_ref::<eui::TextInput>()
            .unwrap()
            .text()
            .to_owned()),
        Some("Updated".into())
    );
    views.set_selection(Some(original.root));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_ne!(control(&mut rows, "widget.name", "ui-row-text"), input);
}

#[test]
fn mixed_slot_values_commit_as_one_atomic_batch_and_invalid_text_is_rejected() {
    let (views, mut ui, mut rows, original, first, owner) = fixture("OverlayPanel");
    let mut document = (*original).clone();
    let second = UiLayoutNode::new("Button");
    let second_id = second.id;
    document.nodes.insert(second_id, second);
    document
        .nodes
        .get_mut(&document.root)
        .unwrap()
        .children
        .push(ChildLink {
            public_slot: None,
            child: second_id,
            slot: StoredSlot::Overlay {
                item: StoredItemLayout {
                    width: ui_editor::layout_document::StoredLength::Pixels(42.),
                    ..Default::default()
                },
                horizontal: StoredAlign::End,
                vertical: StoredAlign::Center,
            },
        });
    let document = Arc::new(document);
    views.set_document(Some(document.clone()), 12);
    views.set_selections(Some(first), vec![first, second_id]);
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let input = control(&mut rows, "slot.item.width", "ui-row-text");
    let next = control(&mut rows, "slot.item.height", "ui-row-text");
    let size = Vec2::new(360., 600.);
    assert!(views.inspector_field("slot.item.width").unwrap().mixed);
    assert_eq!(text(&ui, input), (String::new(), None));

    // 真实输入框失焦仍然发出 Submitted；仅导航不应报错、拉回焦点或发作者动作。
    ui.runtime_mut().scene_mut().request_focus(input);
    ui.runtime_mut()
        .scene_mut()
        .update(size, Default::default());
    ui.runtime_mut().scene_mut().request_focus(next);
    let blur = ui
        .runtime_mut()
        .scene_mut()
        .update(size, Default::default());
    assert!(
        blur.actions
            .iter()
            .any(|action| action.source == input && action.kind == UiActionKind::Submitted)
    );
    rows.begin_action_batch(&views);
    for action in &blur.actions {
        rows.handle_action(action, &views, &mut ui);
    }
    ui.runtime_mut()
        .scene_mut()
        .update(size, Default::default());
    assert_eq!(ui.runtime().scene().focused_widget(), Some(next));
    assert_eq!(text(&ui, input), (String::new(), None));
    assert!(rows.submitted_count() == 0);
    assert!(views.drain_actions().is_empty());

    // 用户键入后主动删空：同样的空串这次是候选值，必须进入宽度校验。
    ui.runtime_mut().scene_mut().request_focus(input);
    ui.runtime_mut()
        .scene_mut()
        .update(size, Default::default());
    for edit in [
        eui::TextEditState {
            insert: Some("6".into()),
            ..Default::default()
        },
        eui::TextEditState {
            backspace: 1,
            ..Default::default()
        },
        eui::TextEditState {
            submit: true,
            ..Default::default()
        },
    ] {
        rows.begin_action_batch(&views);
        let frame = ui.runtime_mut().scene_mut().update(
            size,
            eui::UiInput {
                text_edit: Some(edit),
                ..Default::default()
            },
        );
        for action in &frame.actions {
            rows.handle_action(action, &views, &mut ui);
        }
    }
    assert_eq!(text(&ui, input).0, "");
    assert!(text(&ui, input).1.is_some());
    assert!(views.drain_actions().is_empty());

    rows.begin_action_batch(&views);
    confirm(&mut rows, &views, &mut ui, input, "60px");
    assert!(text(&ui, input).1.is_none());
    let actions = views.drain_actions();
    let [
        crate::author_view::UiAuthorAction::SetSlots {
            edits,
            revision: 12,
            generation: None,
        },
    ] = actions.as_slice()
    else {
        panic!("{actions:?}");
    };
    assert_eq!(edits.len(), 2);
    for (id, slot) in edits {
        assert_eq!(
            Some(*slot),
            document
                .layout(*id)
                .and_then(|old| ui_editor::slot_inspector::parse_slot_field(
                    *old,
                    "item.width",
                    "60px"
                ))
        );
    }
    assert!(
        rows.handle_action(
            &UiAction::new(input, UiActionKind::Submitted)
                .with_value(UiActionValue::Text("NaN".into())),
            &views,
            &mut ui,
        )
    );
    assert!(views.drain_actions().is_empty());
    assert_eq!(document.layout(first), original.layout(first));
}

#[test]
fn grid_attribute_text_uses_existing_property_command() {
    let (views, mut ui, mut rows, _, _, owner) = fixture("GridPanel");
    let root = views.inspector_snapshot().unwrap().root;
    views.set_selection(Some(root));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let input = control(&mut rows, "container.cell_size", "ui-row-text");
    assert!(
        rows.handle_action(
            &UiAction::new(input, UiActionKind::Submitted)
                .with_value(UiActionValue::Text("140 75".into())),
            &views,
            &mut ui,
        )
    );
    assert!(
        matches!(views.drain_actions().as_slice(), [crate::author_view::UiAuthorAction::SetProperty { node, revision: 7, property, value: cell_semantics::SemanticValue::Text(value) }] if *node == root && property == "attribute.cell-size" && value == "140 75")
    );
    assert!(
        rows.handle_action(
            &UiAction::new(input, UiActionKind::Submitted)
                .with_value(UiActionValue::Text("NaN 4".into())),
            &views,
            &mut ui,
        )
    );
    assert!(views.drain_actions().is_empty());
}

#[test]
fn mounted_text_input_accepts_ime_text_and_commits_once() {
    let (views, mut ui, mut rows, _, node, _) = fixture("OverlayPanel");
    let input = control(&mut rows, "widget.name", "ui-row-text");
    let size = Vec2::new(360., 600.);
    ui.runtime_mut().scene_mut().request_focus(input);
    ui.runtime_mut()
        .scene_mut()
        .update(size, Default::default());
    assert!(views.has_active_edit(ui.runtime().scene()));
    let initial = ui
        .runtime()
        .scene()
        .with_widget(input, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .text()
                .to_owned()
        })
        .unwrap();
    let frame = ui.runtime_mut().scene_mut().update(
        size,
        eui::UiInput {
            text_edit: Some(eui::TextEditState {
                insert: Some("世界".into()),
                ..Default::default()
            }),
            ..Default::default()
        },
    );
    for action in &frame.actions {
        rows.handle_action(action, &views, &mut ui);
    }
    assert!(views.drain_actions().is_empty());
    let frame = ui.runtime_mut().scene_mut().update(
        size,
        eui::UiInput {
            text_edit: Some(eui::TextEditState {
                submit: true,
                ..Default::default()
            }),
            ..Default::default()
        },
    );
    for action in &frame.actions {
        rows.handle_action(action, &views, &mut ui);
    }
    let actions = views.drain_actions();
    assert!(
        matches!(actions.as_slice(), [crate::author_view::UiAuthorAction::SetProperty {
            node: target, revision: 7, property, value: cell_semantics::SemanticValue::Text(value)
        }] if *target == node && property == "name" && value == &format!("{initial}世界"))
    );
}



#[test]
fn typography_section_isolates_text_attributes_and_upgrades_font_controls() {
    use eui::WidgetExt;
    let (views, mut ui, mut rows, original, node, owner) = fixture("OverlayPanel");
    let mut document = (*original).clone();
    document.nodes.get_mut(&node).unwrap().tag = "Label".into();
    document
        .nodes
        .get_mut(&node)
        .unwrap()
        .attributes
        .insert("font-size".into(), "18".into());
    document
        .nodes
        .get_mut(&node)
        .unwrap()
        .attributes
        .insert("text-align".into(), "center".into());
    views.set_document(Some(Arc::new(document.clone())), 10);
    views.set_selection(Some(node));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();

    // 1. 排版与文字分组可见
    let typography_visible = ui.output().id("ui-typography-visible").unwrap();
    ui.runtime()
        .scene()
        .with_widget(typography_visible, |widget| {
            let vis = widget.as_any().downcast_ref::<eui::Visibility>().unwrap();
            assert_eq!(vis.visibility(), eui::WidgetVisibility::Visible);
        })
        .unwrap();

    // 2. 字体族：可搜索分组下拉框，未设置时展示生效字体而非空白
    let font_family = control(&mut rows, "attribute.font-family", "ui-row-choice");
    let font_family_source = control(&mut rows, "attribute.font-family", "ui-row-source");
    ui.runtime()
        .scene()
        .with_widget(font_family, |widget| {
            let select = widget.as_any().downcast_ref::<eui::Select>().unwrap();
            assert!(select.show_search(), "font-family selector must enable search");
            assert!(
                select.options().iter().any(|opt| opt.value() == "system-ui"),
                "font-family selector should include semantic roles"
            );
            assert!(
                select.options().iter().any(|opt| opt.value() == "monospace"),
                "font-family selector should include monospace role"
            );
            assert!(
                !select.placeholder().is_empty(),
                "unset font-family must display resolved effective font placeholder"
            );
        })
        .unwrap();
    ui.runtime()
        .scene()
        .with_widget(font_family_source, |widget| {
            let label = widget.as_any().downcast_ref::<eui::Label>().unwrap();
            assert!(label.text().contains("默认 / 主题"));
        })
        .unwrap();

    // 选择 monospace 应提交 SetProperties
    rows.begin_action_batch(&views);
    assert!(rows.handle_action(
        &UiAction::new(font_family, UiActionKind::SelectionChanged).with_value(
            UiActionValue::Selection {
                index: 1,
                key: Some(UiSelectionKey::Text("monospace".into())),
            }
        ),
        &views,
        &mut ui,
    ));
    assert!(
        matches!(
            views.drain_actions().as_slice(),
            [crate::UiAuthorAction::SetProperties { edits, revision: 10 }]
            if edits.len() == 1
                && edits[0].property == "attribute.font-family"
                && edits[0].value == cell_semantics::SemanticValue::Text("monospace".into())
        )
    );

    // 3. 缺失字体回退提示 + 自定义文档字族保留 + 选择“跟随主题（默认）”可重置
    document
        .nodes
        .get_mut(&node)
        .unwrap()
        .attributes
        .insert("font-family".into(), "Missing Custom Font XYZ".into());
    views.set_document(Some(Arc::new(document.clone())), 11);
    views.set_selection(Some(node));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    ui.runtime()
        .scene()
        .with_widget(font_family, |widget| {
            let select = widget.as_any().downcast_ref::<eui::Select>().unwrap();
            assert_eq!(select.value(), Some("Missing Custom Font XYZ"));
        })
        .unwrap();
    ui.runtime()
        .scene()
        .with_widget(font_family_source, |widget| {
            let label = widget.as_any().downcast_ref::<eui::Label>().unwrap();
            assert!(
                label.text().contains("回退") || label.text().contains("未命中") || label.text().contains("无效"),
                "missing local font should surface fallback hint, got: {}",
                label.text()
            );
        })
        .unwrap();

    rows.begin_action_batch(&views);
    assert!(rows.handle_action(
        &UiAction::new(font_family, UiActionKind::SelectionChanged).with_value(
            UiActionValue::Selection {
                index: 0,
                key: Some(UiSelectionKey::Text("__cell_font_inherit__".into())),
            }
        ),
        &views,
        &mut ui,
    ));
    assert!(
        matches!(
            views.drain_actions().as_slice(),
            [crate::UiAuthorAction::SetProperties { edits, revision: 11 }]
            if edits.len() == 1
                && edits[0].property == "attribute.font-family"
                && edits[0].value == cell_semantics::SemanticValue::Null
        )
    );

    // 4. 字号：升级为 InputNumber，支持实时预览与确认提交
    let font_size = control(&mut rows, "attribute.font-size", "ui-row-text");
    ui.runtime()
        .scene()
        .with_widget(font_size, |widget| {
            let input = widget.as_any().downcast_ref::<eui::InputNumber>().unwrap();
            assert_eq!(input.value(), 18.0);
        })
        .unwrap();
    rows.begin_action_batch(&views);
    assert!(rows.handle_action(
        &UiAction::new(font_size, UiActionKind::EditConfirmed)
            .with_value(UiActionValue::Number(22.0)),
        &views,
        &mut ui,
    ));
    assert!(
        matches!(
            views.drain_actions().as_slice(),
            [crate::UiAuthorAction::SetProperties { edits, revision: 11 }]
            if edits.len() == 1
                && edits[0].property == "attribute.font-size"
                && edits[0].value == cell_semantics::SemanticValue::Text("22".into())
        )
    );

    // 5. 文本对齐：升级为 SegmentedControl（左/中/右一键切换）
    let text_align = control(&mut rows, "attribute.text-align", "ui-row-segmented");
    ui.runtime()
        .scene()
        .with_widget(text_align, |widget| {
            let seg = widget.as_any().downcast_ref::<eui::SegmentedControl>().unwrap();
            let labels: Vec<&str> = seg.segments().iter().map(|s| s.label.as_str()).collect();
            assert_eq!(labels, vec!["左", "中", "右"]);
            assert_eq!(seg.selected_index(), Some(1));
        })
        .unwrap();
    rows.begin_action_batch(&views);
    assert!(rows.handle_action(
        &UiAction::new(text_align, UiActionKind::SelectionChanged)
            .with_value(UiActionValue::Text("right".into())),
        &views,
        &mut ui,
    ));
    assert!(
        matches!(
            views.drain_actions().as_slice(),
            [crate::UiAuthorAction::SetProperties { edits, revision: 11 }]
            if edits.len() == 1
                && edits[0].property == "attribute.text-align"
                && edits[0].value == cell_semantics::SemanticValue::Text("right".into())
        )
    );
}

#[test]
fn vector_row_fits_narrow_panel_with_copy_paste_reset_and_search_empty_state_shows() {
    let (views, mut ui, mut rows, _document, _node, owner) = fixture("OverlayPanel");
    // 向量行（attribute.padding）：窄面板下四分量与三钮都应在行宽内。
    let key = rows
        .current
        .iter()
        .find(|key| key.variant == "vector-v1")
        .expect("vector row mounted")
        .clone();
    for name in ["ui-row-v0", "ui-row-v3", "ui-row-copy", "ui-row-paste", "ui-row-reset"] {
        assert!(rows.rows.row(&key).unwrap().id(name).is_some(), "{name}");
    }
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(300., 600.), Default::default());
    let v3 = control(&mut rows, &key.field, "ui-row-v3");
    let reset = control(&mut rows, &key.field, "ui-row-reset");
    for id in [v3, reset] {
        let bounds = ui
            .runtime()
            .scene()
            .with_widget(id, |widget| widget.bounds())
            .unwrap();
        assert!(bounds.max.x <= 300.5, "{bounds:?} overflows narrow panel");
        assert!(bounds.width() > 0., "{bounds:?}");
    }
    // 搜索无匹配时空状态可见，有匹配时隐藏。
    let search = rows.chrome.search_input;
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(search, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap()
                .set_text("不存在的属性xyz");
        });
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(rows.chrome.search_empty_visible, |w| w.visibility()),
        Some(eui::WidgetVisibility::Visible)
    );
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(search, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap()
                .set_text("");
        });
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(rows.chrome.search_empty_visible, |w| w.visibility()),
        Some(eui::WidgetVisibility::Collapsed)
    );
}

#[test]
fn enter_confirm_advances_focus_to_next_field_but_blur_submit_does_not() {
    let (views, mut ui, mut rows, _document, _node, _owner) = fixture("OverlayPanel");
    let name = control(&mut rows, "widget.name", "ui-row-text");
    let text = control(&mut rows, "widget.text", "ui-row-text");
    // 失焦提交（未聚焦）：不跳行。
    rows.begin_action_batch(&views);
    assert!(rows.handle_action(
        &UiAction::new(name, UiActionKind::Submitted)
            .with_value(UiActionValue::Text("名称".into())),
        &views,
        &mut ui,
    ));
    assert_ne!(ui.runtime().scene().focused_widget(), Some(text));
    // Enter 提交（仍聚焦）：跳到下一字段。
    ui.runtime_mut().scene_mut().request_focus(name);
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(360., 600.), Default::default());
    rows.begin_action_batch(&views);
    assert!(rows.handle_action(
        &UiAction::new(name, UiActionKind::Submitted)
            .with_value(UiActionValue::Text("名称2".into())),
        &views,
        &mut ui,
    ));
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(360., 600.), Default::default());
    assert_eq!(ui.runtime().scene().focused_widget(), Some(text));
}

#[test]
fn parent_reference_selector_and_non_attribute_reset_cover_basic_and_slot_fields() {
    let (views, mut ui, mut rows, _document, _node, _owner) = fixture("OverlayPanel");
    // 父容器是节点引用下拉（容器名+类型），不是自由文本。
    let parent = control(&mut rows, "widget.parent", "ui-row-choice");
    ui.runtime()
        .scene()
        .with_widget(parent, |widget| {
            let select = widget.as_any().downcast_ref::<eui::Select>().unwrap();
            assert!(
                select
                    .options()
                    .iter()
                    .any(|option| option.label().contains("OverlayPanel")),
                "{:?}",
                select.options()
            );
        })
        .unwrap();
    // 可见性重置：先关再重置回 true，走统一提交。
    let visible = control(&mut rows, "widget.visible", "ui-row-boolean");
    rows.begin_action_batch(&views);
    assert!(rows.handle_action(
        &UiAction::new(visible, UiActionKind::ValueChanged)
            .with_value(UiActionValue::Bool(false)),
        &views,
        &mut ui,
    ));
    assert!(!views.drain_actions().is_empty());
    let reset = control(&mut rows, "widget.visible", "ui-row-reset");
    rows.begin_action_batch(&views);
    assert!(rows.handle_action(
        &UiAction::new(reset, UiActionKind::Activated),
        &views,
        &mut ui,
    ));
    assert!(
        views.drain_actions().iter().any(|action| matches!(
            action,
            crate::UiAuthorAction::SetProperty { property, value, .. }
                if property == "visible"
                    && *value == cell_semantics::SemanticValue::Bool(true)
        )),
        "reset must submit the default value"
    );
    // Slot 字段重置钮存在（宽度默认 Auto）。
    let slot_reset = control(&mut rows, "slot.item.width", "ui-row-reset");
    rows.begin_action_batch(&views);
    assert!(rows.handle_action(
        &UiAction::new(slot_reset, UiActionKind::Activated),
        &views,
        &mut ui,
    ));
}

#[test]
fn collapse_state_is_remembered_per_widget_type_and_round_trips() {
    let (views, mut ui, mut rows, _document, _node, owner) = fixture("OverlayPanel");
    // Button 类型：收起属性组。
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut(rows.chrome.attribute_group, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::Collapse>()
                .unwrap()
                .set_expanded("attributes", false);
        });
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(rows.collapse_memory_text().contains("Button\tattributes\t0"));
    // 切到 Label：属性组恢复默认展开；切回 Button：恢复收起。
    let mut label_doc = (*_document).clone();
    label_doc.nodes.get_mut(&_node).unwrap().tag = "Label".into();
    views.set_document(Some(Arc::new(label_doc)), 8);
    views.set_selection(Some(_node));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(expanded(&ui, rows.chrome.attribute_group, "attributes"));
    views.set_document(Some(_document.clone()), 9);
    views.set_selection(Some(_node));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(!expanded(&ui, rows.chrome.attribute_group, "attributes"));
    // 编解码往返：新面板 restore 后同样恢复。
    let text = rows.collapse_memory_text();
    let (views2, mut ui2, mut rows2, _d2, _n2, owner2) = fixture("OverlayPanel");
    rows2.restore_collapse_memory(&text);
    rows2.sync(&mut ui2, &views2, Some(owner2)).unwrap();
    assert!(!expanded(&ui2, rows2.chrome.attribute_group, "attributes"));
}
