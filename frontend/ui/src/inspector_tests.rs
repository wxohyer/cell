use eui::BoundedSemanticsWidget;
#[path = "inspector_cross_axis_tests.rs"]
mod cross_axis;
#[path = "inspector_mixed_boolean_tests.rs"]
mod mixed_boolean;

use super::*;
use eui::{FontAtlas, Theme, UiValue, Widget};
use math::Vec2;
use std::{collections::BTreeMap, sync::Arc};
use ui_editor::layout_document::{
    ChildLink, EuiSlotExt, LayoutDocument, StoredAlign, StoredItemLayout, StoredSlot, UiLayoutNode,
};

fn fixture(
    parent_tag: &str,
) -> (
    UiAuthorViews,
    DeclarativeUi,
    UiWidgetInspector,
    Arc<LayoutDocument>,
    UiNodeId,
    (ProjectId, AssetId),
) {
    let views = UiAuthorViews::new();
    let mut document = LayoutDocument::new("Inspector", UiLayoutNode::new(parent_tag));
    let button = UiLayoutNode::new("Button");
    let node = button.id;
    document.nodes.insert(node, button);
    let slot = match parent_tag {
        "AnchorPanel" => StoredSlot::from_eui(eui::layout::AnchorSlot::default()),
        _ => StoredSlot::Overlay {
            item: StoredItemLayout::default(),
            horizontal: StoredAlign::Start,
            vertical: StoredAlign::Start,
        },
    };
    document
        .nodes
        .get_mut(&document.root)
        .unwrap()
        .children
        .push(ChildLink {
            public_slot: None,
            child: node,
            slot,
        });
    let document = Arc::new(document);
    views.set_document(Some(document.clone()), 7);
    views.set_selection(Some(node));
    let mut factories = eui::WidgetFactoryRegistry::new();
    eui_components::register_declarative_factories(&mut factories).unwrap();
    views.register_factories(&mut factories).unwrap();
    let xml = format!(
        "<TabView selected-key=\"ui\">{}</TabView>",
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
    let owner = (
        ProjectId::from_bytes([1; 16]).unwrap(),
        AssetId::from_bytes([2; 16]).unwrap(),
    );
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(360., 600.), Default::default());
    (views, ui, rows, document, node, owner)
}

fn control(rows: &mut UiWidgetInspector, field: &str, name: &str) -> WidgetId {
    let key = rows
        .current
        .iter()
        .find(|key| key.field == field)
        .unwrap()
        .clone();
    rows.rows.row(&key).unwrap().id(name).unwrap()
}

fn text(ui: &DeclarativeUi, input: WidgetId) -> (String, Option<String>) {
    ui.runtime()
        .scene()
        .with_widget(input, |widget| {
            if let Some(input) = widget.as_any().downcast_ref::<eui::InputNumber>() {
                return (input.value().to_string(), input.error().map(str::to_owned));
            }
            let input = widget.as_any().downcast_ref::<eui::TextInput>().unwrap();
            (input.text().to_owned(), input.error().map(str::to_owned))
        })
        .unwrap()
}

fn confirm(
    rows: &mut UiWidgetInspector,
    views: &UiAuthorViews,
    ui: &mut DeclarativeUi,
    input: WidgetId,
    value: &str,
) {
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(input, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap()
                .set_text(value);
        });
    rows.handle_action(
        &UiAction::new(input, UiActionKind::ValueChanged)
            .with_value(UiActionValue::Text(value.into())),
        views,
        ui,
    );
    rows.handle_action(
        &UiAction::new(input, UiActionKind::Submitted)
            .with_value(UiActionValue::Text(value.into())),
        views,
        ui,
    );
}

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
fn unchanged_margin_submission_does_not_start_another_command() {
    let (views, mut ui, mut rows, _, _, _) = fixture("OverlayPanel");
    let input = control(&mut rows, "slot.item.margin", "ui-row-text");
    rows.handle_action(
        &UiAction::new(input, UiActionKind::Submitted).with_value(UiActionValue::Text("0".into())),
        &views,
        &mut ui,
    );
    assert!(views.drain_actions().is_empty());
    assert!(rows.submitted_count() == 0);
}

#[test]
fn pending_margin_text_waits_for_author_receipt_despite_an_existing_warning() {
    let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
    views.set_error(Some("Existing preview warning".into()));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let input = control(&mut rows, "slot.item.margin", "ui-row-text");
    ui.runtime_mut().scene_mut().request_focus(input);
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(360., 600.), Default::default());
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(input, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap()
                .set_text("4")
        });
    rows.handle_action(
        &UiAction::new(input, UiActionKind::Submitted).with_value(UiActionValue::Text("4".into())),
        &views,
        &mut ui,
    );
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(
        ui.runtime().scene().with_widget(input, |widget| widget
            .as_any()
            .downcast_ref::<eui::TextInput>()
            .unwrap()
            .text()
            .to_owned()),
        Some("4".into())
    );
    views.set_busy(true);
    views.set_error(Some("编辑 UI…".into()));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(
        ui.runtime().scene().with_widget(input, |widget| widget
            .as_any()
            .downcast_ref::<eui::TextInput>()
            .unwrap()
            .text()
            .to_owned()),
        Some("4".into())
    );
    assert!(
        rows.submitted_count() != 0,
        "progress is not a completion receipt"
    );
    views.set_busy(false);
    views.set_error(None);
    let actions = views.drain_actions();
    let [crate::author_view::UiAuthorAction::SetSlots { edits, .. }] = actions.as_slice() else {
        panic!("expected aggregate intent")
    };
    let mut next = (*document).clone();
    next.nodes.get_mut(&next.root).unwrap().children[0].slot = edits[0].1;
    views.set_document(Some(Arc::new(next)), 8);
    views.set_selection(Some(node));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(
        ui.runtime().scene().with_widget(input, |widget| widget
            .as_any()
            .downcast_ref::<eui::TextInput>()
            .unwrap()
            .text()
            .to_owned()),
        Some("4".into())
    );
    assert!(rows.submitted_count() == 0);
}

#[test]
fn margin_fields_align_with_the_slot_width_row() {
    let (_, mut ui, mut rows, _, _, _) = fixture("OverlayPanel");
    let summary = control(&mut rows, "slot.item.margin", "ui-row-text");
    let width_label = control(&mut rows, "slot.item.width", "ui-row-label");
    let width_input = control(&mut rows, "slot.item.width", "ui-row-text");
    let bounds = |ui: &DeclarativeUi, id| {
        ui.runtime()
            .scene()
            .with_widget(id, |widget| widget.bounds())
            .unwrap()
    };
    let x_edges = |ui: &DeclarativeUi, id| {
        let rect = bounds(ui, id);
        (rect.min.x, rect.max.x)
    };

    let arrow_origin = ui
        .runtime()
        .scene()
        .with_widget(rows.chrome.padding_group, |widget| {
            let group = widget.as_any().downcast_ref::<eui::Collapse>().unwrap();
            assert!(!group.item("padding").unwrap().is_expanded());
            group.bounds().min.x + group.style().header_padding.x
        })
        .unwrap();
    assert_eq!(arrow_origin, bounds(&ui, width_label).min.x);
    assert_eq!(x_edges(&ui, summary), x_edges(&ui, width_input));

    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut(rows.chrome.padding_group, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::Collapse>()
                .unwrap()
                .set_expanded("padding", true);
        });
    ui.runtime_mut().scene_mut().update(
        Vec2::new(360., 600.),
        eui::UiInput {
            delta_seconds: 1.,
            ..Default::default()
        },
    );
    let value_edges = x_edges(&ui, width_input);
    assert_eq!(x_edges(&ui, summary), value_edges);
    for side in ["left", "top", "right", "bottom"] {
        let key = format!("slot.item.margin.{side}");
        let label = control(&mut rows, &key, "ui-row-label");
        let input = control(&mut rows, &key, "ui-row-text");
        assert!(bounds(&ui, label).min.x > bounds(&ui, width_label).min.x);
        assert!(bounds(&ui, input).min.y >= bounds(&ui, summary).max.y);
        assert_eq!(x_edges(&ui, input), value_edges);
    }
}

#[test]
fn margin_header_edits_while_folded_without_toggling_and_uses_one_slot_intent() {
    let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
    let input = control(&mut rows, "slot.item.margin", "ui-row-text");
    let bounds = ui
        .runtime()
        .scene()
        .with_widget(input, |widget| widget.bounds())
        .unwrap();
    let position = (bounds.min + bounds.max) * 0.5;
    for pressed in [true, false] {
        ui.runtime_mut().scene_mut().update(
            math::Vec2::new(360., 600.),
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position,
                    pressed,
                    released: !pressed,
                }),
                pointer_pressed: pressed,
                ..Default::default()
            },
        );
    }
    assert_eq!(ui.runtime().scene().focused_widget(), Some(input));
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(rows.chrome.padding_group, |widget| widget
                .as_any()
                .downcast_ref::<eui::Collapse>()
                .unwrap()
                .item("padding")
                .unwrap()
                .is_expanded()),
        Some(false)
    );
    rows.handle_action(
        &UiAction::new(input, UiActionKind::ValueChanged)
            .with_value(UiActionValue::Text("1,2,3,4".into())),
        &views,
        &mut ui,
    );
    assert!(views.drain_actions().is_empty());
    rows.handle_action(
        &UiAction::new(input, UiActionKind::Submitted)
            .with_value(UiActionValue::Text("1,2,3,4".into())),
        &views,
        &mut ui,
    );
    let actions = views.drain_actions();
    let [
        crate::author_view::UiAuthorAction::SetSlots {
            edits, revision: 7, ..
        },
    ] = actions.as_slice()
    else {
        panic!("expected one aggregate Slot intent")
    };
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0].1.item().unwrap().margin, [1., 2., 3., 4.]);
    assert_eq!(
        document.layout(node).unwrap().item().unwrap().margin,
        [0.; 4]
    );
    let mut next = (*document).clone();
    next.nodes.get_mut(&next.root).unwrap().children[0].slot = edits[0].1;
    views.set_document(Some(Arc::new(next)), 8);
    views.set_selection(Some(node));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(control(&mut rows, "slot.item.margin", "ui-row-text"), input);
    assert_eq!(
        ui.runtime().scene().with_widget(input, |widget| widget
            .as_any()
            .downcast_ref::<eui::TextInput>()
            .unwrap()
            .text()
            .to_owned()),
        Some("1, 2, 3, 4".into())
    );
}

#[test]
fn numeric_margin_side_confirms_one_edit() {
    let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
    let input = control(&mut rows, "slot.item.margin.left", "ui-row-text");
    assert_eq!(
        ui.runtime().scene().with_widget(input, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui::InputNumber>()
                .unwrap()
                .drag_to_adjust()
        }),
        Some(true),
    );
    let value = 12.;
    rows.handle_action(
        &UiAction::new(input, UiActionKind::EditStarted),
        &views,
        &mut ui,
    );
    rows.handle_action(
        &UiAction::new(input, UiActionKind::ValueChanged)
            .with_value(UiActionValue::Number(f64::from(value))),
        &views,
        &mut ui,
    );
    assert!(
        views.drain_actions().is_empty(),
        "drag updates must stay local"
    );
    rows.handle_action(
        &UiAction::new(input, UiActionKind::EditConfirmed)
            .with_value(UiActionValue::Number(f64::from(value))),
        &views,
        &mut ui,
    );
    let actions = views.drain_actions();
    let [
        crate::author_view::UiAuthorAction::SetSlots {
            edits, revision: 7, ..
        },
    ] = actions.as_slice()
    else {
        panic!("expected one aggregate Slot intent")
    };
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0].1.item().unwrap().margin, [value, 0., 0., 0.]);
    assert_eq!(
        document.layout(node).unwrap().item().unwrap().margin,
        [0.; 4]
    );
    let mut next = (*document).clone();
    next.nodes.get_mut(&next.root).unwrap().children[0].slot = edits[0].1;
    views.set_document(Some(Arc::new(next)), 8);
    views.set_selection(Some(node));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(
        control(&mut rows, "slot.item.margin.left", "ui-row-text"),
        input
    );
    assert_eq!(text(&ui, input).0, value.to_string());
}

#[test]
fn folding_slot_and_padding_retains_inputs_and_does_not_edit_the_document() {
    use eui::WidgetVisibility;
    let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
    let input = control(&mut rows, "slot.item.margin.left", "ui-row-text");
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut(rows.chrome.padding_group, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::Collapse>()
                .unwrap()
                .set_expanded("padding", true);
        });
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut(rows.chrome.slot_group, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::Collapse>()
                .unwrap()
                .set_expanded("slot", false);
        });
    views.set_document(Some(document.clone()), 8);
    views.set_selection(Some(node));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(
        control(&mut rows, "slot.item.margin.left", "ui-row-text"),
        input
    );
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(rows.chrome.slot_group, |widget| widget
                .as_any()
                .downcast_ref::<eui::Collapse>()
                .unwrap()
                .item("slot")
                .unwrap()
                .is_expanded()),
        Some(false)
    );
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(rows.chrome.padding_group, |widget| widget
                .as_any()
                .downcast_ref::<eui::Collapse>()
                .unwrap()
                .item("padding")
                .unwrap()
                .is_expanded()),
        Some(true)
    );
    assert!(views.drain_actions().is_empty());
    views.set_selection(Some(document.root));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(rows.chrome.slot_visible, |widget| widget.visibility()),
        Some(WidgetVisibility::Collapsed)
    );
}

#[test]
fn mounted_anchor_preset_uses_geometry_lease_and_keeps_author_immutable() {
    let (views, mut ui, mut rows, document, node, _) = fixture("AnchorPanel");
    let mut canvas = eui::UiScene::from_boxed(views.canvas_widget());
    canvas.update(Vec2::new(600., 450.), Default::default());
    assert!(views.geometry_generation().is_some());
    rows.begin_action_batch(&views);
    let picker = control(&mut rows, "anchor.preset", "ui-row-anchor");
    assert_eq!(
        ui.runtime().scene().with_widget(picker, |widget| widget
            .as_any()
            .downcast_ref::<AnchorPresetPickerWidget>()
            .unwrap()
            .value()
            .to_owned()),
        Some("左上".into())
    );
    let before = *document.layout(node).unwrap();
    assert!(
        rows.handle_action(
            &UiAction::new(picker, UiActionKind::SelectionChanged)
                .with_value(UiActionValue::Text("居中".into())),
            &views,
            &mut ui,
        )
    );
    let actions = views.drain_actions();
    assert!(
        matches!(actions.as_slice(), [crate::author_view::UiAuthorAction::SetSlots {
            edits, revision: 7, generation: Some(_)
        }] if edits.len() == 1 && edits[0].0 == node)
    );
    assert_eq!(*document.layout(node).unwrap(), before);
}

#[test]
fn focused_row_keeps_cursor_and_ime_preedit_during_value_reprojection() {
    let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
    let input = control(&mut rows, "widget.name", "ui-row-text");
    let size = Vec2::new(360., 600.);
    ui.runtime_mut().scene_mut().request_focus(input);
    ui.runtime_mut()
        .scene_mut()
        .update(size, Default::default());
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(input, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap()
                .set_cursor(2);
        });
    ui.runtime_mut().scene_mut().update_with_event(
        size,
        Default::default(),
        eui::UiEventKind::Ime(eui::UiImeEvent {
            preedit: "候选".into(),
            cursor: Some((0, 6)),
        }),
    );
    let mut changed = (*document).clone();
    changed.nodes.get_mut(&node).unwrap().name = "New authority value".into();
    views.set_document(Some(Arc::new(changed)), 8);
    views.set_selection(Some(node));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(control(&mut rows, "widget.name", "ui-row-text"), input);
    ui.runtime()
        .scene()
        .with_widget(input, |widget| {
            let field = widget.as_any().downcast_ref::<eui::TextInput>().unwrap();
            assert_eq!(field.cursor(), 2);
            assert_eq!(field.preedit(), "候选");
        })
        .unwrap();
}
#[test]
fn event_group_is_compact_and_secondary_menu_never_creates_a_handler() {
    let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
    let document = (*document).clone();
    views.set_document(Some(Arc::new(document)), 7);
    views.set_selection(Some(node));
    rows.set_author_project_context(Some(cell_project::ProjectRevision::new(12)));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let button = control(&mut rows, "behavior.event:ui.activate", "ui-row-toggle");
    let menu = control(&mut rows, "behavior.event:ui.activate", "ui-row-more");
    let options = control(
        &mut rows,
        "behavior.event:ui.activate",
        "ui-row-bind-options",
    );
    assert_eq!(
        ui.runtime().scene().with_widget(button, |w| {
            let button = w.as_any().downcast_ref::<eui::Button>().unwrap();
            (
                button.label().to_owned(),
                button.icon_ref().cloned(),
                button.semantics().label,
            )
        }),
        Some((
            String::new(),
            Some(cell_icons::builtin::editor::EVENT_UNBOUND),
            Some("添加事件：点击 Click".into())
        ))
    );
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(options, |w| w.visibility()),
        Some(eui::WidgetVisibility::Collapsed)
    );
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(360., 600.), Default::default());
    let button_bounds = ui
        .runtime()
        .scene()
        .with_widget(button, |w| w.bounds())
        .unwrap();
    let menu_bounds = ui
        .runtime()
        .scene()
        .with_widget(menu, |w| w.bounds())
        .unwrap();
    assert!(
        button_bounds.width() >= 24.0 && button_bounds.height() >= 20.0,
        "事件动作按钮必须具有可见宽高: {button_bounds:?}"
    );
    assert!(
        button_bounds.max.x <= menu_bounds.min.x,
        "事件动作按钮应位于更多菜单左侧: button={button_bounds:?}, menu={menu_bounds:?}"
    );
    rows.begin_action_batch(&views);
    assert!(rows.handle_action(
        &UiAction::new(menu, UiActionKind::Activated),
        &views,
        &mut ui
    ));
    assert!(views.drain_actions().is_empty());
    let group = ui.output().id("ui-event-group").unwrap();
    ui.runtime_mut().scene_mut().with_widget_mut(group, |w| {
        w.as_any_mut()
            .downcast_mut::<eui::Collapse>()
            .unwrap()
            .set_expanded("events", false)
    });
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(
        control(&mut rows, "behavior.event:ui.activate", "ui-row-toggle"),
        button
    );
    assert!(views.drain_actions().is_empty());
}

#[test]
fn bound_event_navigates_and_menu_unbind_uses_frozen_command_context() {
    use cell_id::IdGeneratorExt;
    use cell_project::ProjectDomainAdapter;
    let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
    let document = (*document).clone();
    let adapter = ui_editor::UiProjectAdapter::new();
    let request = cell_semantics::SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: blueprint_editor_owner_ref(owner.1),
        operation: "behavior.event_handler_ensure".parse().unwrap(),
        arguments: BTreeMap::from([
            (
                "behavior.host_event".parse().unwrap(),
                cell_semantics::SemanticValue::Text("ui.activate".into()),
            ),
            (
                "behavior.target".parse().unwrap(),
                cell_semantics::SemanticValue::Reference(Box::new(ui_editor::widget_ref(
                    owner.1, node,
                ))),
            ),
        ]),
        expected_revision: Some(7),
        dry_run: false,
    };
    let result = adapter
        .apply_action(
            owner.1,
            &adapter.encode_layout(&document).unwrap(),
            7,
            &request,
        )
        .unwrap();
    views.set_document(
        Some(Arc::new(adapter.decode_layout(&result.bytes).unwrap())),
        8,
    );
    views.set_selection(Some(node));
    rows.set_author_project_context(Some(cell_project::ProjectRevision::new(12)));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let button = control(&mut rows, "behavior.event:ui.activate", "ui-row-toggle");
    assert_eq!(
        ui.runtime().scene().with_widget(button, |w| w
            .as_any()
            .downcast_ref::<eui::Button>()
            .unwrap()
            .icon_ref()
            .cloned()),
        Some(Some(cell_icons::builtin::editor::EVENT_BOUND))
    );
    let menu = control(&mut rows, "behavior.event:ui.activate", "ui-row-more");
    rows.begin_action_batch(&views);
    rows.set_author_project_context(Some(cell_project::ProjectRevision::new(13)));
    // 验证真实的非选择型 Dropdown：它发出 Activated(Text)，
    // 而非 Select 控件使用的 SelectionChanged 动作。
    let viewport = Vec2::new(400., 600.);
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut(menu, |widget| {
            let dropdown = widget.as_any_mut().downcast_mut::<eui::Dropdown>().unwrap();
            dropdown.set_open(true);
        })
        .unwrap();
    ui.runtime_mut()
        .scene_mut()
        .update(viewport, eui::UiInput::default());
    let position = ui
        .runtime()
        .scene()
        .with_widget(menu, |widget| {
            let dropdown = widget.as_any().downcast_ref::<eui::Dropdown>().unwrap();
            let popup = dropdown.popup_bounds().unwrap();
            popup.min
                + Vec2::new(
                    20.,
                    dropdown.menu().style().padding.y + dropdown.menu().style().item_height * 1.5,
                )
        })
        .unwrap();
    let mut actions = Vec::new();
    for pressed in [true, false] {
        actions.extend(
            ui.runtime_mut()
                .scene_mut()
                .update(
                    viewport,
                    eui::UiInput {
                        pointer: Some(eui::PointerState {
                            position,
                            pressed,
                            released: !pressed,
                        }),
                        ..Default::default()
                    },
                )
                .actions,
        );
    }
    assert!(
        actions
            .iter()
            .any(|action| action.kind == UiActionKind::Activated
                && action.value == UiActionValue::Text("unbind".into()))
    );
    for action in &actions {
        rows.handle_action(action, &views, &mut ui);
    }
    assert!(
        matches!(views.drain_actions().as_slice(), [crate::UiAuthorAction::EnsureEventHandler(intent)] if intent.project_revision.value() == 12 && intent.revision == 8 && intent.action == crate::author_view::UiEventHandlerAction::Unbind)
    );
}
fn blueprint_editor_owner_ref(asset: AssetId) -> cell_semantics::SemanticRef {
    cell_semantics::SemanticRef::document_path(
        "behavior.owner".parse().unwrap(),
        asset.into_raw(),
        cell_semantics::SemanticPath::new("behavior").unwrap(),
    )
}

#[test]
fn behavior_event_row_freezes_full_project_context_for_keyboard_batch() {
    let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
    let behavior = (*document).clone();
    views.set_document(Some(Arc::new(behavior)), 7);
    views.set_selection(Some(node));
    rows.set_author_project_context(Some(cell_project::ProjectRevision::new(12)));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let button = control(&mut rows, "behavior.event:ui.activate", "ui-row-toggle");
    rows.begin_action_batch(&views);
    rows.set_author_project_context(Some(cell_project::ProjectRevision::new(13)));
    ui.runtime_mut()
        .perform_semantics_action(eui::SemanticsActionRequest {
            target: button,
            action: eui::SemanticsAction::Activate,
        });
    let frame = ui.runtime_mut().update(Vec2::new(360., 600.));
    for action in &frame.actions {
        rows.handle_action(action, &views, &mut ui);
    }
    let actions = views.drain_actions();
    assert!(
        matches!(actions.as_slice(), [crate::UiAuthorAction::EnsureEventHandler(intent)]
            if intent.project == owner.0 && intent.asset == owner.1 && intent.project_revision.value() == 12
                && intent.revision == 7 && intent.root == document.root && intent.target == Some(node)
                && intent.host_event == "ui.activate")
    );
    assert_eq!(views.inspector_snapshot().unwrap().revision, 7);
    rows.set_author_project_context(Some(cell_project::ProjectRevision::new(14)));
    rows.begin_action_batch(&views);
    rows.set_author_project_context(Some(cell_project::ProjectRevision::new(15)));
    ui.runtime_mut().scene_mut().request_focus(button);
    ui.runtime_mut().update(Vec2::new(360., 600.));
    let frame = ui.runtime_mut().scene_mut().update_with_event(
        Vec2::new(360., 600.),
        Default::default(),
        eui::UiEventKind::Key(eui::UiKeyEvent {
            key: eui::UiKey::Enter,
            repeat_count: 1,
            modifiers: Default::default(),
        }),
    );
    for action in &frame.actions {
        rows.handle_action(action, &views, &mut ui);
    }
    assert!(
        matches!(views.drain_actions().as_slice(), [crate::UiAuthorAction::EnsureEventHandler(intent)]
            if intent.project_revision.value()==14 && intent.revision==7)
    );
}

#[test]
fn event_pressed_lease_rejects_later_author_revision_and_old_owner() {
    let (views, mut ui, mut rows, original, node, owner) = fixture("OverlayPanel");
    let document = (*original).clone();
    let document = Arc::new(document);
    views.set_document(Some(document.clone()), 7);
    views.set_selection(Some(node));
    rows.set_author_project_context(Some(cell_project::ProjectRevision::new(4)));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let old = control(&mut rows, "behavior.event:ui.activate", "ui-row-toggle");
    rows.begin_action_batch(&views);
    rows.handle_action(&UiAction::new(old, UiActionKind::Pressed), &views, &mut ui);
    views.set_document(Some(document.clone()), 8);
    views.set_selection(Some(node));
    rows.handle_action(
        &UiAction::new(old, UiActionKind::Activated),
        &views,
        &mut ui,
    );
    assert!(views.drain_actions().is_empty());
    let next_owner = (ProjectId::from_bytes([9; 16]).unwrap(), owner.1);
    rows.sync(&mut ui, &views, Some(next_owner)).unwrap();
    rows.begin_action_batch(&views);
    assert!(!rows.handle_action(
        &UiAction::new(old, UiActionKind::Activated),
        &views,
        &mut ui
    ));
    assert!(views.drain_actions().is_empty());
}

#[test]
fn current_event_entry_is_available_and_logic_hides_entries() {
    let (views, mut ui, mut rows, _, _, owner) = fixture("OverlayPanel");
    rows.set_author_project_context(Some(cell_project::ProjectRevision::new(1)));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(
        views
            .inspector_snapshot()
            .unwrap()
            .events
            .iter()
            .any(|event| event.host_event == "ui.activate" && event.runtime_supported)
    );
    let button = control(&mut rows, "behavior.event:ui.activate", "ui-row-toggle");
    rows.handle_action(
        &UiAction::new(button, UiActionKind::Activated),
        &views,
        &mut ui,
    );
    assert!(matches!(
        views.drain_actions().as_slice(),
        [crate::UiAuthorAction::EnsureEventHandler(_)]
    ));
    views.set_surface(crate::UiAuthorSurface::Logic);
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(views.inspector_snapshot().unwrap().events.is_empty());
    assert!(!rows.current.iter().any(|key| key.variant == "event-v1"));
}

#[test]
fn run_draft_query_counts_edit_or_ime_but_not_focus_or_pending() {
    let (views, mut ui, mut rows, _, _, _) = fixture("OverlayPanel");
    let input = control(&mut rows, "widget.name", "ui-row-text");
    ui.runtime_mut().scene_mut().request_focus(input);
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(360., 600.), Default::default());
    assert!(!rows.has_unconfirmed_draft(ui.runtime().scene()));
    rows.begin_action_batch(&views);
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(input, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap()
                .set_text("local draft");
        });
    assert!(
        rows.has_unconfirmed_draft(ui.runtime().scene()),
        "query runs before action dispatch"
    );
    confirm(&mut rows, &views, &mut ui, input, "local draft");
    rows.finish_dispatch(input, UiInspectorDispatchResult::Pending);
    assert!(!rows.has_unconfirmed_draft(ui.runtime().scene()));
    ui.runtime_mut().scene_mut().update_with_event(
        Vec2::new(360., 600.),
        Default::default(),
        eui::UiEventKind::Ime(eui::UiImeEvent {
            preedit: "候选".into(),
            cursor: Some((0, 6)),
        }),
    );
    assert!(rows.has_unconfirmed_draft(ui.runtime().scene()));
    assert!(rows.cancel_focused_draft_for_transition(&mut ui, &views));
    assert_eq!(text(&ui, input).0, "local draft");
    assert!(!rows.has_unconfirmed_draft(ui.runtime().scene()));
    assert_eq!(ui.runtime().scene().focused_widget(), Some(input));
    assert!(
        rows.row_state
            .values()
            .filter_map(|r| r.submitted.as_ref())
            .any(|submission| submission.pending.is_some())
    );
}
#[test]
fn protected_value_event_rows_are_disabled_and_cannot_queue_handler_intents() {
    let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
    let mut protected = (*document).clone();

    protected.nodes.get_mut(&node).unwrap().tag = "TextInput".into();
    protected
        .nodes
        .get_mut(&node)
        .unwrap()
        .attributes
        .insert("password".into(), "true".into());
    views.set_document(Some(Arc::new(protected)), 7);
    views.set_selection(Some(node));
    rows.set_author_project_context(Some(cell_project::ProjectRevision::new(2)));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let events = views.inspector_snapshot().unwrap().events;
    assert_eq!(events.len(), 2);
    assert!(
        events
            .iter()
            .all(|event| !event.runtime_supported && event.runtime_note.is_some())
    );
    for event in events {
        let button = control(
            &mut rows,
            &format!("behavior.event:{}", event.host_event),
            "ui-row-toggle",
        );
        let semantics = ui
            .runtime()
            .scene()
            .with_widget(button, |widget| widget.semantics())
            .unwrap();
        assert_eq!(
            ui.runtime()
                .scene()
                .with_widget(button, |widget| widget.is_enabled()),
            Some(false)
        );
        assert!(semantics.label.unwrap().contains("安全宿主"));
        rows.handle_action(
            &UiAction::new(button, UiActionKind::Activated),
            &views,
            &mut ui,
        );
    }
    assert!(views.drain_actions().is_empty());
}
#[test]
fn activating_event_entry_preserves_focused_draft_until_host_surface_transition() {
    let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
    let document = (*document).clone();
    views.set_document(Some(Arc::new(document)), 7);
    views.set_selection(Some(node));
    rows.set_author_project_context(Some(cell_project::ProjectRevision::new(2)));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let input = control(&mut rows, "widget.name", "ui-row-text");
    let button = control(&mut rows, "behavior.event:ui.activate", "ui-row-toggle");
    ui.runtime_mut().scene_mut().request_focus(input);
    ui.runtime_mut().update(Vec2::new(360., 600.));
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(input, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap()
                .set_text("unconfirmed")
        });
    rows.begin_action_batch(&views);
    ui.runtime_mut()
        .perform_semantics_action(eui::SemanticsActionRequest {
            target: button,
            action: eui::SemanticsAction::Activate,
        });
    let frame = ui.runtime_mut().update(Vec2::new(360., 600.));
    assert!(
        !frame
            .actions
            .iter()
            .any(|action| action.kind == UiActionKind::Submitted)
    );
    assert_eq!(ui.runtime().scene().focused_widget(), Some(input));
    assert!(rows.has_unconfirmed_draft(ui.runtime().scene()));
    for action in &frame.actions {
        rows.handle_action(action, &views, &mut ui);
    }
    assert!(matches!(
        views.drain_actions().as_slice(),
        [crate::UiAuthorAction::EnsureEventHandler(_)]
    ));
    assert!(rows.cancel_focused_draft_for_transition(&mut ui, &views));
    assert!(!rows.has_unconfirmed_draft(ui.runtime().scene()));
}

fn inspector_color_event(
    rows: &mut UiWidgetInspector,
    views: &UiAuthorViews,
    ui: &mut DeclarativeUi,
    kind: UiActionKind,
    rgba: [u8; 4],
) -> WidgetId {
    let picker = control(rows, "attribute.background", "ui-row-color");
    rows.handle_action(
        &UiAction::new(picker, kind).with_value(UiActionValue::Color { rgba, source: None }),
        views,
        ui,
    );
    picker
}

fn inspector_color_change(
    rows: &mut UiWidgetInspector,
    views: &UiAuthorViews,
    ui: &mut DeclarativeUi,
    rgba: [u8; 4],
) -> WidgetId {
    rows.begin_action_batch(views);
    inspector_color_event(rows, views, ui, UiActionKind::EditStarted, rgba);
    let picker = inspector_color_event(rows, views, ui, UiActionKind::ValueChanged, rgba);
    inspector_color_event(rows, views, ui, UiActionKind::Completed, rgba);
    picker
}

#[test]
fn inspector_color_native_confirmation_submits_once_and_preserves_source_path() {
    let (views, mut ui, mut rows, document, node, _) = fixture("OverlayPanel");
    let rgba = [17, 24, 39, 128];
    let picker = inspector_color_change(&mut rows, &views, &mut ui, rgba);
    assert!(views.drain_actions().is_empty());
    assert!(!document.nodes[&node].attributes.contains_key("background"));
    assert!(rows.has_unconfirmed_draft(ui.runtime().scene()));
    for _ in 0..2 {
        inspector_color_event(
            &mut rows,
            &views,
            &mut ui,
            UiActionKind::EditConfirmed,
            rgba,
        );
    }
    let source = control(&mut rows, "attribute.background", "ui-row-text");
    rows.handle_action(
        &UiAction::new(source, UiActionKind::Submitted)
            .with_value(UiActionValue::Text("#11182780".into())),
        &views,
        &mut ui,
    );
    assert!(
        matches!(views.drain_actions().as_slice(), [crate::UiAuthorAction::SetProperties { edits, revision: 7 }] if edits.len() == 1 && edits[0].node == node && edits[0].value == cell_semantics::SemanticValue::Text("#11182780".into()))
    );
    rows.finish_dispatch(picker, UiInspectorDispatchResult::Completed);
    rows.sync_color_draft(&mut ui, &views);
    assert!(!rows.color_has_unconfirmed_draft());
}

#[test]
fn inspector_color_cancel_close_and_surface_transition_discard_only_local_candidate() {
    let (views, mut ui, mut rows, _, _, _) = fixture("OverlayPanel");
    for kind in [UiActionKind::EditCancelled, UiActionKind::Closed] {
        inspector_color_change(&mut rows, &views, &mut ui, [10, 20, 30, 128]);
        inspector_color_event(&mut rows, &views, &mut ui, kind, [10, 20, 30, 128]);
        assert!(!rows.has_unconfirmed_draft(ui.runtime().scene()));
        assert!(views.drain_actions().is_empty());
    }
    inspector_color_change(&mut rows, &views, &mut ui, [10, 20, 30, 128]);
    assert!(rows.cancel_focused_draft_for_transition(&mut ui, &views));
    assert!(!rows.color_has_unconfirmed_draft());
    assert!(views.drain_actions().is_empty());
}

#[test]
fn inspector_color_source_entry_keeps_exact_hex_token_and_rejects_invalid_value() {
    let (views, mut ui, mut rows, _, _, _) = fixture("OverlayPanel");
    let toggle = control(&mut rows, "attribute.background", "ui-color-source-toggle");
    rows.handle_action(
        &UiAction::new(toggle, UiActionKind::Activated),
        &views,
        &mut ui,
    );
    let source = control(&mut rows, "attribute.background", "ui-row-text");
    for value in ["bad hex", "#11182780"] {
        rows.begin_action_batch(&views);
        rows.handle_action(
            &UiAction::new(source, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Text(value.into())),
            &views,
            &mut ui,
        );
        rows.handle_action(
            &UiAction::new(source, UiActionKind::Submitted)
                .with_value(UiActionValue::Text(value.into())),
            &views,
            &mut ui,
        );
        let actions = views.drain_actions();
        if value == "bad hex" {
            assert!(actions.is_empty());
        } else {
            assert!(
                matches!(actions.as_slice(), [crate::UiAuthorAction::SetProperties { edits, .. }] if edits[0].value == cell_semantics::SemanticValue::Text("#11182780".into()))
            );
        }
    }
}

#[test]
fn inspector_color_open_close_and_format_selection_preserve_css_source() {
    let (views, mut ui, mut rows, mut document, node, owner) = fixture("OverlayPanel");
    Arc::make_mut(&mut document).stylesheet = "Button { background: token(color.accent); }".into();
    views.set_document(Some(document.clone()), 7);
    views.set_selection(Some(node));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    rows.begin_action_batch(&views);
    for kind in [
        UiActionKind::Opened,
        UiActionKind::SelectionChanged,
        UiActionKind::Closed,
    ] {
        inspector_color_event(&mut rows, &views, &mut ui, kind, [22, 119, 255, 255]);
    }
    assert!(views.drain_actions().is_empty());
    assert_eq!(
        document.stylesheet,
        "Button { background: token(color.accent); }"
    );
    assert!(!document.nodes[&node].attributes.contains_key("background"));
    assert_eq!(views.inspector_snapshot().unwrap().revision, 7);
}

#[test]
fn inspector_color_noop_confirmation_preserves_literal_token_and_none() {
    for source in ["#00112233", "token(color.accent)", "none"] {
        let (views, mut ui, mut rows, mut document, node, owner) = fixture("OverlayPanel");
        Arc::make_mut(&mut document)
            .nodes
            .get_mut(&node)
            .unwrap()
            .attributes
            .insert("background".into(), source.into());
        views.set_document(Some(document.clone()), 7);
        views.set_selection(Some(node));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let rgba = editor_ui_shared::color_editor::css_color(source, &ui.theme())
            .unwrap()
            .to_rgba();
        rows.begin_action_batch(&views);
        for kind in [
            UiActionKind::Opened,
            UiActionKind::EditStarted,
            UiActionKind::SelectionChanged,
            UiActionKind::EditConfirmed,
            UiActionKind::Closed,
        ] {
            inspector_color_event(&mut rows, &views, &mut ui, kind, rgba);
        }
        assert!(views.drain_actions().is_empty());
        assert_eq!(document.nodes[&node].attributes["background"], source);
    }
}

#[test]
fn inspector_color_mixed_selection_clear_is_one_atomic_none_request() {
    let (views, mut ui, mut rows, mut document, node, owner) = fixture("OverlayPanel");
    let doc = Arc::make_mut(&mut document);
    doc.nodes
        .get_mut(&node)
        .unwrap()
        .attributes
        .insert("background".into(), "#112233".into());
    let mut other = UiLayoutNode::new("Button");
    other
        .attributes
        .insert("background".into(), "#445566".into());
    let other_id = other.id;
    doc.nodes.insert(other_id, other);
    let mut edge = doc.nodes[&doc.root].children[0].clone();
    edge.child = other_id;
    doc.nodes.get_mut(&doc.root).unwrap().children.push(edge);
    views.set_document(Some(document), 7);
    views.set_selections(Some(node), vec![node, other_id]);
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(
        views
            .inspector_snapshot()
            .unwrap()
            .fields
            .iter()
            .find(|field| field.key == "attribute.background")
            .unwrap()
            .mixed
    );
    rows.begin_action_batch(&views);
    inspector_color_event(
        &mut rows,
        &views,
        &mut ui,
        UiActionKind::Cleared,
        [0, 0, 0, 0],
    );
    inspector_color_event(
        &mut rows,
        &views,
        &mut ui,
        UiActionKind::EditConfirmed,
        [0, 0, 0, 0],
    );
    assert!(
        matches!(views.drain_actions().as_slice(), [crate::UiAuthorAction::SetProperties { edits, revision: 7 }] if edits.len() == 2 && edits.iter().all(|edit| edit.value == cell_semantics::SemanticValue::Text("none".into())))
    );
}

#[test]
fn inspector_color_busy_candidate_requires_new_explicit_gesture() {
    let (views, mut ui, mut rows, _, _, owner) = fixture("OverlayPanel");
    let rgba = [17, 24, 39, 128];
    inspector_color_change(&mut rows, &views, &mut ui, rgba);
    views.set_busy(true);
    inspector_color_event(
        &mut rows,
        &views,
        &mut ui,
        UiActionKind::EditConfirmed,
        rgba,
    );
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(views.drain_actions().is_empty());
    assert!(rows.color_has_unconfirmed_draft());
    views.set_busy(false);
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(views.drain_actions().is_empty());
    inspector_color_change(&mut rows, &views, &mut ui, rgba);
    inspector_color_event(
        &mut rows,
        &views,
        &mut ui,
        UiActionKind::EditConfirmed,
        rgba,
    );
    assert!(
        matches!(views.drain_actions().as_slice(), [crate::UiAuthorAction::SetProperties { edits, .. }] if edits[0].value == cell_semantics::SemanticValue::Text("#11182780".into()))
    );
}

#[test]
fn inspector_color_stable_rejection_reuses_layout_mesh_and_keeps_candidate() {
    let (views, mut ui, mut rows, _, _, owner) = fixture("OverlayPanel");
    let rgba = [17, 24, 39, 128];
    let picker = inspector_color_change(&mut rows, &views, &mut ui, rgba);
    inspector_color_event(
        &mut rows,
        &views,
        &mut ui,
        UiActionKind::EditConfirmed,
        rgba,
    );
    assert_eq!(views.drain_actions().len(), 1);
    rows.finish_dispatch(
        picker,
        UiInspectorDispatchResult::Rejected("测试拒绝".into()),
    );
    let size = Vec2::new(700., 650.);
    for _ in 0..3 {
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        ui.runtime_mut()
            .scene_mut()
            .update(size, Default::default());
    }
    let source = control(&mut rows, "attribute.background", "ui-row-text");
    let retained = text(&ui, source);
    assert_eq!(retained.0, "#11182780");
    assert!(retained.1.is_some());
    for _ in 0..3 {
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let frame = ui
            .runtime_mut()
            .scene_mut()
            .update(size, Default::default());
        assert_eq!(frame.timings.layout_passes, 0);
        assert!(!frame.mesh_changed);
        assert!(frame.timings.base_mesh_reused);
        assert_eq!(text(&ui, source), retained);
        assert!(views.drain_actions().is_empty());
    }
}

#[test]
fn inspector_color_closed_pending_keeps_late_rejection_visible() {
    let (views, mut ui, mut rows, _, _, owner) = fixture("OverlayPanel");
    let rgba = [17, 24, 39, 128];
    let picker = inspector_color_change(&mut rows, &views, &mut ui, rgba);
    inspector_color_event(
        &mut rows,
        &views,
        &mut ui,
        UiActionKind::EditConfirmed,
        rgba,
    );
    assert_eq!(views.drain_actions().len(), 1);
    rows.finish_dispatch(picker, UiInspectorDispatchResult::Pending);
    inspector_color_event(&mut rows, &views, &mut ui, UiActionKind::Closed, rgba);
    assert!(rows.color_draft.is_none());
    rows.finish_dispatch(
        picker,
        UiInspectorDispatchResult::Rejected("晚到拒绝".into()),
    );
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let source = control(&mut rows, "attribute.background", "ui-row-text");
    let visibility = control(&mut rows, "attribute.background", "ui-color-source-editor");
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(visibility, |widget| widget.visibility()),
        Some(eui::WidgetVisibility::Visible)
    );
    assert_eq!(text(&ui, source).0, "#11182780");
    assert!(text(&ui, source).1.unwrap().contains("晚到拒绝"));
    assert!(views.drain_actions().is_empty());
}

#[test]
fn inspector_color_revision_mismatch_keeps_rejected_candidate_visible() {
    let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
    let rgba = [17, 24, 39, 128];
    let picker = inspector_color_change(&mut rows, &views, &mut ui, rgba);
    inspector_color_event(
        &mut rows,
        &views,
        &mut ui,
        UiActionKind::EditConfirmed,
        rgba,
    );
    assert_eq!(views.drain_actions().len(), 1);
    rows.finish_dispatch(picker, UiInspectorDispatchResult::Pending);
    views.set_document(Some(document.clone()), 8);
    views.set_selection(Some(node));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let source = control(&mut rows, "attribute.background", "ui-row-text");
    let visibility = control(&mut rows, "attribute.background", "ui-color-source-editor");
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(visibility, |widget| widget.visibility()),
        Some(eui::WidgetVisibility::Visible)
    );
    assert_eq!(text(&ui, source).0, "#11182780");
    assert!(text(&ui, source).1.unwrap().contains("字段未匹配"));
    assert!(!document.nodes[&node].attributes.contains_key("background"));
    assert!(views.drain_actions().is_empty());
}

#[test]
fn inspector_color_clear_is_none_and_new_revision_retires_unconfirmed_candidate() {
    let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
    let rgba = [17, 24, 39, 128];
    inspector_color_change(&mut rows, &views, &mut ui, rgba);
    inspector_color_event(&mut rows, &views, &mut ui, UiActionKind::Cleared, rgba);
    inspector_color_event(
        &mut rows,
        &views,
        &mut ui,
        UiActionKind::EditConfirmed,
        rgba,
    );
    assert!(
        matches!(views.drain_actions().as_slice(), [crate::UiAuthorAction::SetProperties { edits, .. }] if edits[0].value == cell_semantics::SemanticValue::Text("none".into()))
    );
    rows.cancel_color_draft(&mut ui);
    for r in rows.row_state.values_mut() { r.submitted = None; }
    inspector_color_change(&mut rows, &views, &mut ui, rgba);
    views.set_document(Some(document), 8);
    views.set_selection(Some(node));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(!rows.color_has_unconfirmed_draft());
    assert!(views.drain_actions().is_empty());
}

#[test]
fn inspector_color_source_row_keeps_rgb_readable_in_narrow_inspector() {
    let (views, mut ui, mut rows, _, _, owner) = fixture("OverlayPanel");
    for (name, keys) in [
        ("ui-slot-group", vec![]),
        ("ui-attribute-group", vec!["attributes"]),
    ] {
        let id = ui.output().id(name).unwrap();
        ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::Collapse>()
                .unwrap()
                .set_active_keys(keys);
        });
    }
    let size = Vec2::new(300., 650.);
    ui.runtime_mut().scene_mut().update(
        size,
        eui::UiInput {
            delta_seconds: 1.,
            ..Default::default()
        },
    );
    let picker = control(&mut rows, "attribute.background", "ui-row-color");
    let source_toggle = control(&mut rows, "attribute.background", "ui-color-source-toggle");
    let reset = control(&mut rows, "attribute.background", "ui-row-reset");
    let picker_bounds = ui
        .runtime()
        .scene()
        .with_widget(picker, |w| w.bounds())
        .unwrap();
    let toggle_bounds = ui
        .runtime()
        .scene()
        .with_widget(source_toggle, |w| w.bounds())
        .unwrap();
    assert!(toggle_bounds.min.y >= picker_bounds.max.y);
    let reset_bounds = ui
        .runtime()
        .scene()
        .with_widget(reset, |w| w.bounds())
        .unwrap();
    assert!(reset_bounds.min.y >= picker_bounds.max.y);
    assert!(toggle_bounds.max.x <= reset_bounds.min.x);
    ui.runtime()
            .scene()
            .with_widget(picker, |widget| {
                let picker = widget.as_any().downcast_ref::<eui::ColorPicker>().unwrap();
                let style = picker.style();
                let text_width = picker_bounds.width()
                    - style.trigger_padding.x * 2.
                    - style.swatch_size
                    - style.trigger_gap;
                let required =
                    eui::widgets::widget::estimate_text_size("rgb(22, 119, 255)", style.font_size)
                        .x;
                assert!(
                    text_width >= required,
                    "RGB 文本不能被源码辅助入口挤成省略号：picker={picker_bounds:?}, text_width={text_width}, required={required}, source_toggle={toggle_bounds:?}"
                );
            })
            .unwrap();
    assert!(rows.handle_action(
        &UiAction::new(source_toggle, UiActionKind::Activated),
        &views,
        &mut ui,
    ));
    let source_section = control(&mut rows, "attribute.background", "ui-color-source-editor");
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(source_section, |w| w.visibility()),
        Some(eui::WidgetVisibility::Visible),
    );
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    ui.runtime_mut()
        .scene_mut()
        .update(size, Default::default());
    let source = control(&mut rows, "attribute.background", "ui-row-text");
    let source_bounds = ui
        .runtime()
        .scene()
        .with_widget(source, |w| w.bounds())
        .unwrap();
    let toggle_bounds = ui
        .runtime()
        .scene()
        .with_widget(source_toggle, |w| w.bounds())
        .unwrap();
    assert!(source_bounds.max.x <= toggle_bounds.min.x);
    assert!(source_bounds.height() > 0.);
    assert!(views.drain_actions().is_empty());
}

#[test]
fn inspector_color_native_popup_escapes_scroll_clip_and_drag_sync_preserves_candidate() {
    let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
    ui.set_theme_with_mounted_outputs(Theme::light(), &mut rows.outputs_mut())
        .unwrap();
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let size = Vec2::new(700., 650.);
    for (name, keys) in [
        ("ui-slot-group", vec![]),
        ("ui-attribute-group", vec!["attributes"]),
    ] {
        let id = ui.output().id(name).unwrap();
        ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::Collapse>()
                .unwrap()
                .set_active_keys(keys);
        });
    }
    ui.runtime_mut().scene_mut().update(
        size,
        eui::UiInput {
            delta_seconds: 1.,
            ..Default::default()
        },
    );
    ui.runtime_mut().scene_mut().render(size);
    let picker = control(&mut rows, "attribute.background", "ui-row-color");
    let bounds = ui
        .runtime()
        .scene()
        .with_widget(picker, |widget| widget.bounds())
        .unwrap();
    assert!(bounds.width() > 100. && bounds.height() == 24.);
    assert!(bounds.max.x <= size.x);
    let scroll = ui.output().id("ui-inspector-scroll").unwrap();
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(scroll, |widget| {
            let scroll = widget
                .as_any_mut()
                .downcast_mut::<eui::widgets::ScrollView>()
                .unwrap();
            let y = (bounds.min.y - scroll.viewport_rect().min.y - 32.).max(0.);
            scroll.set_scroll_offset(Vec2::new(0., y));
        });
    ui.runtime_mut().scene_mut().render(size);
    let offset = ui
        .runtime()
        .scene()
        .with_widget(scroll, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui::widgets::ScrollView>()
                .unwrap()
                .scroll_offset()
        })
        .unwrap();
    let point = (bounds.min + bounds.max) * 0.5 - offset;
    assert_eq!(ui.runtime().scene().hit_test_widget(point), Some(picker));
    rows.begin_action_batch(&views);
    let frame = ui.runtime_mut().scene_mut().update(
        size,
        eui::UiInput {
            pointer: Some(eui::PointerState {
                position: point,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..Default::default()
        },
    );
    assert!(
        frame
            .actions
            .iter()
            .any(|action| action.source == picker && action.kind == UiActionKind::Opened)
    );
    for action in &frame.actions {
        rows.handle_action(action, &views, &mut ui);
    }
    let frame = ui.runtime_mut().scene_mut().update(
        size,
        eui::UiInput {
            pointer: Some(eui::PointerState {
                position: point,
                pressed: false,
                released: true,
            }),
            ..Default::default()
        },
    );
    for action in &frame.actions {
        rows.handle_action(action, &views, &mut ui);
    }
    ui.runtime_mut().scene_mut().render(size);
    let entry = ui
        .runtime()
        .scene()
        .overlay_manager()
        .entries()
        .iter()
        .find(|entry| entry.owner == picker)
        .unwrap();
    assert!(entry.focus_scope);
    assert_eq!(entry.kind, eui::OverlayKind::ColorPicker);
    assert!(
        ui.runtime()
            .scene()
            .with_widget(picker, |widget| widget.overlay_escapes_parent_clip())
            .unwrap()
    );
    assert!(entry.bounds.width() >= 280. && entry.bounds.width() < size.x);
    assert!(entry.bounds.min.x >= 0. && entry.bounds.max.x <= size.x);
    let popup = entry.bounds;
    let style = ui
        .runtime()
        .scene()
        .with_widget(picker, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui::ColorPicker>()
                .unwrap()
                .style()
                .clone()
        })
        .unwrap();
    ui.runtime()
        .scene()
        .with_widget(picker, |widget| {
            let picker = widget.as_any().downcast_ref::<eui::ColorPicker>().unwrap();
            let group = &picker.preset_groups()[0];
            assert_eq!(group.label, "常用颜色");
            assert!(group.default_open);
            assert_eq!(group.colors.len(), 8);
            assert!(!picker.allow_clear(), "属性颜色弹层不显示顶部清空按钮");
            // 对照同一样式开启清空入口的高度，确认关闭后连同标题留白一起收回。
            let mut with_clear = picker.clone();
            with_clear.set_allow_clear(true);
            let expanded = with_clear.popup_bounds().unwrap();
            assert!(expanded.height() > popup.height() + style.section_gap);
        })
        .unwrap();
    let alpha = popup.min
        + Vec2::new(
            popup.width() * 0.5,
            style.popup_padding.y
                + style.palette_height
                + style.section_gap
                + style.bar_height
                + style.bar_gap
                + style.bar_height * 0.5,
        );
    assert_eq!(ui.runtime().scene().hit_test_widget(alpha), Some(picker));
    rows.begin_action_batch(&views);
    let frame = ui.runtime_mut().scene_mut().update(
        size,
        eui::UiInput {
            pointer: Some(eui::PointerState {
                position: alpha,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..Default::default()
        },
    );
    for action in &frame.actions {
        rows.handle_action(action, &views, &mut ui);
    }
    let value = ui
        .runtime()
        .scene()
        .with_widget(picker, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui::ColorPicker>()
                .unwrap()
                .value()
        })
        .unwrap();
    assert!(rows.has_unconfirmed_draft(ui.runtime().scene()));
    for _ in 0..3 {
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        // 兼容 UiInput 的 pointer=None 明确表示设备离开并发送 Cancel；
        // 普通按住空帧保留指针位置和按下状态，不重复发送 pressed 边沿。
        let frame = ui.runtime_mut().scene_mut().update(
            size,
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position: alpha,
                    pressed: true,
                    released: false,
                }),
                ..Default::default()
            },
        );
        assert!(
            !frame
                .actions
                .iter()
                .any(|action| action.kind == UiActionKind::EditCancelled)
        );
        for action in &frame.actions {
            rows.handle_action(action, &views, &mut ui);
        }
        assert_eq!(
            ui.runtime()
                .scene()
                .with_widget(picker, |widget| widget
                    .as_any()
                    .downcast_ref::<eui::ColorPicker>()
                    .unwrap()
                    .value())
                .unwrap(),
            value
        );
        assert!(views.drain_actions().is_empty());
    }
    // 真实丢失指针应恢复作者值并丢弃候选，不能伪装成一次提交。
    let frame = ui
        .runtime_mut()
        .scene_mut()
        .update(size, Default::default());
    assert!(
        frame
            .actions
            .iter()
            .any(|action| action.source == picker && action.kind == UiActionKind::EditCancelled)
    );
    for action in &frame.actions {
        rows.handle_action(action, &views, &mut ui);
    }
    assert!(!rows.has_unconfirmed_draft(ui.runtime().scene()));
    assert!(views.drain_actions().is_empty());
    // 同一弹层中下一次真实手势仍能正常确认一次。
    rows.begin_action_batch(&views);
    let frame = ui.runtime_mut().scene_mut().update(
        size,
        eui::UiInput {
            pointer: Some(eui::PointerState {
                position: alpha,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..Default::default()
        },
    );
    for action in &frame.actions {
        rows.handle_action(action, &views, &mut ui);
    }
    let frame = ui.runtime_mut().scene_mut().update(
        size,
        eui::UiInput {
            pointer: Some(eui::PointerState {
                position: alpha,
                pressed: false,
                released: true,
            }),
            ..Default::default()
        },
    );
    for action in &frame.actions {
        rows.handle_action(action, &views, &mut ui);
    }
    assert!(
        matches!(views.drain_actions().as_slice(), [crate::UiAuthorAction::SetProperties { edits, revision: 7 }] if edits.len() == 1)
    );
    assert_eq!(views.inspector_snapshot().unwrap().revision, 7);
    assert!(!document.nodes[&node].attributes.contains_key("background"));
}

#[test]
fn inspector_color_trigger_focus_without_draft_is_safe_to_cancel() {
    let (views, mut ui, mut rows, _, _, _) = fixture("OverlayPanel");
    let picker = control(&mut rows, "attribute.background", "ui-row-color");
    ui.runtime_mut().scene_mut().request_focus(picker);
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(700., 650.), Default::default());
    assert!(!rows.cancel_focused_draft_for_transition(&mut ui, &views));
    assert!(views.drain_actions().is_empty());
}

#[test]
fn inspector_color_accepted_revision_keeps_popup_and_next_gesture_uses_new_lease() {
    let (views, mut ui, mut rows, mut document, node, owner) = fixture("OverlayPanel");
    let picker = control(&mut rows, "attribute.background", "ui-row-color");
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut(picker, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::ColorPicker>()
                .unwrap()
                .set_open(true)
        });
    let rgba = [17, 24, 39, 128];
    inspector_color_change(&mut rows, &views, &mut ui, rgba);
    inspector_color_event(
        &mut rows,
        &views,
        &mut ui,
        UiActionKind::EditConfirmed,
        rgba,
    );
    assert_eq!(views.drain_actions().len(), 1);
    Arc::make_mut(&mut document)
        .nodes
        .get_mut(&node)
        .unwrap()
        .attributes
        .insert("background".into(), "#11182780".into());
    views.set_document(Some(document), 8);
    views.set_selection(Some(node));
    rows.finish_dispatch(picker, UiInspectorDispatchResult::Completed);
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(
        ui.runtime()
            .scene()
            .with_widget(picker, |widget| widget
                .as_any()
                .downcast_ref::<eui::ColorPicker>()
                .unwrap()
                .is_popup_visible())
            .unwrap()
    );
    let rgba = [30, 40, 50, 64];
    inspector_color_change(&mut rows, &views, &mut ui, rgba);
    inspector_color_event(
        &mut rows,
        &views,
        &mut ui,
        UiActionKind::EditConfirmed,
        rgba,
    );
    assert!(
        matches!(views.drain_actions().as_slice(), [crate::UiAuthorAction::SetProperties { edits, revision: 8 }] if edits[0].value == cell_semantics::SemanticValue::Text("#1E283240".into()))
    );
}

#[test]
fn unchanged_inspector_projection_keeps_layout_and_mesh_clean() {
    let (views, mut ui, mut rows, _, _, owner) = fixture("OverlayPanel");
    let size = Vec2::new(360., 600.);
    for _ in 0..2 {
        ui.runtime_mut()
            .scene_mut()
            .update(size, Default::default());
    }
    let choice = control(&mut rows, "slot.width_unit", "ui-row-choice");
    for _ in 0..3 {
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let frame = ui
            .runtime_mut()
            .scene_mut()
            .update(size, Default::default());
        assert_eq!(frame.timings.layout_passes, 0);
        assert!(!frame.mesh_changed);
        assert!(frame.timings.base_mesh_reused);
        assert_eq!(
            control(&mut rows, "slot.width_unit", "ui-row-choice"),
            choice
        );
    }
}

#[test]
fn projection_cache_keeps_focus_draft_and_restores_unfocused_buffer() {
    let (views, mut ui, mut rows, _, _, owner) = fixture("OverlayPanel");
    let input = control(&mut rows, "widget.name", "ui-row-text");
    let original = text(&ui, input).0;
    let size = Vec2::new(360., 600.);
    ui.runtime_mut().scene_mut().request_focus(input);
    ui.runtime_mut()
        .scene_mut()
        .update(size, Default::default());
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(input, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap()
                .set_text("focused draft");
        });
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    ui.runtime_mut()
        .scene_mut()
        .update(size, Default::default());
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let frame = ui
        .runtime_mut()
        .scene_mut()
        .update(size, Default::default());
    assert_eq!(text(&ui, input).0, "focused draft");
    assert_eq!(ui.runtime().scene().focused_widget(), Some(input));
    assert_eq!(frame.timings.layout_passes, 0);
    assert!(!frame.mesh_changed);
    let next = control(&mut rows, "widget.text", "ui-row-text");
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(input, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap()
                .retire_edit_session(true);
        });
    ui.runtime_mut().scene_mut().request_focus(next);
    ui.runtime_mut()
        .scene_mut()
        .update(size, Default::default());
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(text(&ui, input).0, original);
    assert!(views.drain_actions().is_empty());
}

#[test]
fn projection_cache_refreshes_mixed_choice_author_changes_and_undo() {
    let (views, mut ui, mut rows, original, first, owner) = fixture("OverlayPanel");
    let mut document = (*original).clone();
    let mut second = UiLayoutNode::new("Button");
    second.attributes.insert("type".into(), "primary".into());
    let second_id = second.id;
    document.nodes.insert(second_id, second);
    let mut link = document.nodes[&document.root].children[0].clone();
    link.child = second_id;
    document
        .nodes
        .get_mut(&document.root)
        .unwrap()
        .children
        .push(link);
    views.set_document(Some(Arc::new(document)), 8);
    views.set_selections(Some(first), vec![first, second_id]);
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let mixed = control(&mut rows, "attribute.type", "ui-row-choice");
    assert!(
        ui.runtime()
            .scene()
            .with_widget(mixed, |w| {
                let select = w.as_any().downcast_ref::<eui::Select>().unwrap();
                select.value().is_none() && select.style().placeholder == "多个值"
            })
            .unwrap()
    );
    views.set_selections(Some(first), vec![first]);
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let single = control(&mut rows, "attribute.type", "ui-row-choice");
    let mut changed = (*original).clone();
    changed
        .nodes
        .get_mut(&first)
        .unwrap()
        .attributes
        .insert("type".into(), "primary".into());
    // 不能单独使用修订号标识投影缓存。
    views.set_document(Some(Arc::new(changed)), 8);
    views.set_selection(Some(first));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(single, |w| {
                w.as_any()
                    .downcast_ref::<eui::Select>()
                    .unwrap()
                    .value()
                    .map(str::to_owned)
            })
            .flatten()
            .as_deref(),
        Some("primary")
    );
    views.set_document(Some(original), 9);
    views.set_selection(Some(first));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(
        control(&mut rows, "attribute.type", "ui-row-choice"),
        single
    );
    assert_eq!(
        ui.runtime().scene().with_widget(single, |w| {
            let select = w.as_any().downcast_ref::<eui::Select>().unwrap();
            (
                select.value().map(str::to_owned),
                select.style().placeholder.clone(),
            )
        }),
        Some((Some("secondary".into()), "secondary".into()))
    );
}

#[test]
fn inspector_heading_shows_the_selected_widget_type() {
    let (views, mut ui, mut rows, original, first, owner) = fixture("OverlayPanel");
    let title = rows.chrome.title;
    let heading = |ui: &DeclarativeUi| {
        ui.runtime()
            .scene()
            .with_widget(title, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::Label>()
                    .unwrap()
                    .text()
                    .to_owned()
            })
            .unwrap()
    };
    let icon_id = rows.chrome.type_icon;
    let icon = |ui: &DeclarativeUi| {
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
            .flatten()
    };
    assert_eq!(
        icon(&ui),
        Some(crate::author_view::author_widget_icon("Button"))
    );
    let scene = ui.runtime().scene();
    let icon_bounds = scene
        .with_widget(icon_id, |widget| widget.bounds())
        .unwrap();
    let title_bounds = scene.with_widget(title, |widget| widget.bounds()).unwrap();
    assert!(icon_bounds.width() > 0. && icon_bounds.max.x < title_bounds.min.x);
    assert_eq!(heading(&ui), "Button");

    let name = control(&mut rows, "widget.name", "ui-row-text");
    let mut document = (*original).clone();
    document.nodes.get_mut(&first).unwrap().name = "开始答题".into();
    let root = document.root;
    let slot = *document.layout(first).unwrap();
    let registry = ui_editor::layout_document::author_registry();
    let second = document
        .add_node(
            root,
            1,
            UiLayoutNode::new("Button"),
            slot,
            &registry,
            Default::default(),
        )
        .unwrap();
    let label = document
        .add_node(
            root,
            2,
            UiLayoutNode::new("Label"),
            slot,
            &registry,
            Default::default(),
        )
        .unwrap();
    views.set_document(Some(Arc::new(document)), 8);
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(heading(&ui), "Button");
    assert_eq!(text(&ui, name).0, "开始答题");
    assert_eq!(rows.last_work.reads, ["widget.name"]);
    assert_eq!(rows.last_work.writes, ["widget.name"]);
    assert_eq!((rows.last_work.mounted, rows.last_work.removed), (0, 0));

    views.set_selections(Some(first), vec![first, second]);
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(heading(&ui), "Button");

    views.set_selections(Some(first), vec![first, label]);
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(heading(&ui), "多种控件");
    assert_eq!(icon(&ui), None);

    views.set_selection(Some(label));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(heading(&ui), "Label");
    assert_eq!(
        icon(&ui),
        Some(crate::author_view::author_widget_icon("Label"))
    );

    views.set_selection(Some(root));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(heading(&ui), "OverlayPanel");

    views.set_selection(None);
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(heading(&ui), "请选择控件");
}

#[test]
fn cached_projection_restores_rename_handle_after_selection_round_trip() {
    let (views, mut ui, mut rows, _, node, owner) = fixture("OverlayPanel");
    let size = Vec2::new(360., 600.);
    ui.runtime_mut()
        .scene_mut()
        .update(size, Default::default());
    let input = control(&mut rows, "widget.name", "ui-row-text");
    views.set_selection(None);
    views.set_selection(Some(node));
    assert!(!views.begin_rename(ui.runtime_mut().scene_mut()));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let frame = ui
        .runtime_mut()
        .scene_mut()
        .update(size, Default::default());
    assert_eq!(frame.timings.layout_passes, 0);
    assert!(!frame.mesh_changed);
    assert!(views.begin_rename(ui.runtime_mut().scene_mut()));
    ui.runtime_mut()
        .scene_mut()
        .update(size, Default::default());
    assert_eq!(ui.runtime().scene().focused_widget(), Some(input));
}

#[test]
fn unchanged_rejected_candidate_keeps_error_visible_without_dirtying_mesh() {
    let (views, mut ui, mut rows, _, _, owner) = fixture("OverlayPanel");
    let input = control(&mut rows, "slot.item.margin", "ui-row-text");
    rows.begin_action_batch(&views);
    confirm(&mut rows, &views, &mut ui, input, "invalid margin");
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let rejected = text(&ui, input);
    assert_eq!(rejected.0, "invalid margin");
    assert!(rejected.1.is_some());
    let size = Vec2::new(360., 600.);
    // 被拒绝的提交会请求焦点；测量重复的同值错误展示前，
    // 先完成真实焦点交接及其投影同步。
    for _ in 0..2 {
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        ui.runtime_mut()
            .scene_mut()
            .update(size, Default::default());
    }
    for _ in 0..3 {
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let frame = ui
            .runtime_mut()
            .scene_mut()
            .update(size, Default::default());
        assert_eq!(frame.timings.layout_passes, 0);
        assert!(!frame.mesh_changed);
        assert_eq!(text(&ui, input), rejected);
    }
    assert!(views.drain_actions().is_empty());
    rows.begin_action_batch(&views);
    confirm(&mut rows, &views, &mut ui, input, "8");
    assert!(matches!(
        views.drain_actions().as_slice(),
        [crate::UiAuthorAction::SetSlots { .. }]
    ));
}

#[test]
fn alignment_real_pointer_routes_one_frozen_slot_intent_and_rejection_keeps_author_value() {
    let (views, mut ui, mut rows, original, node, owner) = fixture("OverlayPanel");
    let alignment = control(&mut rows, "slot.overlay.horizontal", "ui-row-alignment");
    let size = Vec2::new(360., 600.);
    ui.runtime_mut().update(size);
    let point = ui
        .runtime()
        .scene()
        .with_widget(alignment, |widget| {
            let bounds = widget.bounds();
            // End is the third of four compact options; stay away from borders.
            Vec2::new(
                bounds.min.x + bounds.width() * 0.625,
                (bounds.min.y + bounds.max.y) * 0.5,
            )
        })
        .unwrap();
    rows.begin_action_batch(&views);
    ui.runtime_mut().pointer_moved(point);
    ui.runtime_mut().pointer_pressed();
    ui.runtime_mut().pointer_released();
    let frame = ui.runtime_mut().update(size);
    let selections: Vec<_> = frame
        .actions
        .iter()
        .filter(|action| {
            action.source == alignment && action.kind == UiActionKind::SelectionChanged
        })
        .collect();
    assert_eq!(selections.len(), 1, "real retained control must emit once");
    assert_eq!(selections[0].value, UiActionValue::Text("End".into()));
    assert!(rows.handle_action(selections[0], &views, &mut ui));
    let actions = views.drain_actions();
    assert!(
        matches!(actions.as_slice(), [crate::UiAuthorAction::SetSlots {
            revision: 7, edits, generation: None,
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
    rows.finish_dispatch(
        alignment,
        UiInspectorDispatchResult::Rejected("denied".into()),
    );
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let selected = ui
        .runtime()
        .scene()
        .with_widget(alignment, |widget| {
            widget
                .as_any()
                .downcast_ref::<AlignmentStripWidget>()
                .unwrap()
                .selected()
        })
        .unwrap();
    assert_eq!(selected, Some(AlignmentChoice::Start));
    assert!(
        views.drain_actions().is_empty(),
        "projection cannot retry rejected command"
    );
}

#[test]
fn coordinate_group_projects_only_the_changed_axis_from_real_canvas_drafts() {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_project::{ProjectEditCursor, ProjectRevision};
    use ui_editor::layout_document::{StoredAnchorAxis, StoredLength};

    const X: &str = "slot.anchor.x.point.offset";
    const Y: &str = "slot.anchor.y.point.offset";
    let (views, mut ui, mut inspector, original, node, owner) = fixture("AnchorPanel");
    let mut document = (*original).clone();
    let before_parent = {
        let parent = document.nodes.get_mut(&document.root).unwrap();
        parent.children[0].slot = StoredSlot::Anchor {
            item: StoredItemLayout {
                width: StoredLength::Pixels(100.),
                height: StoredLength::Pixels(40.),
                ..Default::default()
            },
            x: StoredAnchorAxis::Point {
                at: 0.,
                offset: 60.,
            },
            y: StoredAnchorAxis::Point {
                at: 0.,
                offset: 60.,
            },
            pivot: [0., 0.],
        };
        parent.clone()
    };
    let mut generator = SequenceIdGenerator::new(70565);
    let cursor = ProjectEditCursor {
        session: generator.generate(),
        seq: 8,
    };
    views.set_document(Some(Arc::new(document)), 8);
    views.bind_author_cursor(Some(cursor));
    views.set_selection(Some(node));

    let size = Vec2::new(410., 650.);
    let mut canvas = eui::UiScene::from_boxed(views.canvas_widget());
    canvas.update(size, Default::default());
    inspector.sync(&mut ui, &views, Some(owner)).unwrap();
    ui.runtime_mut()
        .scene_mut()
        .update(size, Default::default());
    assert!(!inspector.needs_field_sync(&views));
    let original_name = control(&mut inspector, "widget.name", "ui-row-text");
    assert!(
        !inspector
            .current
            .iter()
            .any(|key| is_coordinate(&key.field))
    );

    let pointer = |position: Vec2, down: bool, up: bool| eui::UiInput {
        pointer: Some(eui::PointerState {
            position,
            pressed: !up,
            released: up,
        }),
        pointer_pressed: down,
        ..Default::default()
    };
    let (bounds, pan, zoom) = views.preview_canvas_transform();
    let start = bounds.min + pan + Vec2::new(95., 80.) * zoom;
    canvas.update(size, pointer(start, true, false));
    views.drain_actions();
    let moved = start + Vec2::new(21., 0.) * zoom;
    canvas.update(size, pointer(moved, false, false));
    assert!(inspector.needs_field_sync(&views));
    inspector.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(!inspector.needs_field_sync(&views));
    assert!(views.has_unconfirmed_canvas_draft(&canvas));
    assert_eq!(views.inspector_field(X).unwrap().value, "81");
    assert_eq!(views.inspector_field(Y).unwrap().value, "60");
    assert!(views.drain_actions().is_empty());
    assert!(inspector.last_work.reads.is_empty());
    assert!(inspector.last_work.writes.is_empty());
    assert_eq!(
        (
            inspector.last_work.mounted,
            inspector.last_work.removed,
            inspector.last_work.layouts
        ),
        (0, 0, 0)
    );
    assert_eq!(
        ui.runtime_mut()
            .scene_mut()
            .update(size, Default::default())
            .timings
            .layout_passes,
        0
    );
    views.cancel_canvas_drafts(&mut canvas);
    canvas.update(size, pointer(moved, false, true));
    assert!(views.drain_actions().is_empty());

    let coordinate_group = inspector.chrome.coordinate_group;
    let group_bounds = ui
        .runtime()
        .scene()
        .with_widget(coordinate_group, |w| w.bounds())
        .unwrap();
    let header = group_bounds.min + Vec2::new(28., 13.);
    inspector.begin_action_batch(&views);
    let panel = ui.runtime_mut().scene_mut();
    let down = panel.update(size, pointer(header, true, false));
    let up = panel.update(size, pointer(header, false, true));
    assert!(
        down.actions.iter().chain(&up.actions).any(
            |action| action.source == coordinate_group && action.kind == UiActionKind::Expanded
        )
    );
    for action in down.actions.into_iter().chain(up.actions) {
        inspector.handle_action(&action, &views, &mut ui);
    }
    inspector.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(inspector.coordinates_expanded);
    assert!(
        inspector
            .last_work
            .reads
            .iter()
            .all(|key| is_coordinate(key))
    );
    assert_eq!(
        control(&mut inspector, "widget.name", "ui-row-text"),
        original_name
    );
    let x = control(&mut inspector, X, "ui-row-text");
    let y = control(&mut inspector, Y, "ui-row-text");
    assert_eq!(text(&ui, x).0, "60");
    assert_eq!(text(&ui, y).0, "60");
    ui.runtime_mut()
        .scene_mut()
        .update(size, Default::default());

    canvas.update(size, pointer(start, true, false));
    views.drain_actions();
    canvas.update(size, pointer(moved, false, false));
    assert!(inspector.needs_field_sync(&views));
    inspector.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(!inspector.needs_field_sync(&views));
    assert!(views.drain_actions().is_empty());
    assert_eq!(inspector.last_work.reads, [X]);
    assert_eq!(inspector.last_work.writes, [X]);
    assert_eq!(
        (
            inspector.last_work.mounted,
            inspector.last_work.removed,
            inspector.last_work.layouts
        ),
        (0, 0, 0)
    );
    assert_eq!(text(&ui, x).0, "81");
    assert_eq!(text(&ui, y).0, "60");
    assert_eq!(
        ui.runtime_mut()
            .scene_mut()
            .update(size, Default::default())
            .timings
            .layout_passes,
        0
    );

    canvas.update(size, pointer(moved, false, true));
    let [crate::UiAuthorAction::SetSlot { slot, .. }]: [crate::UiAuthorAction; 1] =
        views.drain_actions().try_into().ok().unwrap()
    else {
        panic!("expected one author command after confirming the canvas draft");
    };
    let mut after_parent = before_parent.clone();
    after_parent.children[0].slot = slot;
    let accepted_cursor = ProjectEditCursor { seq: 9, ..cursor };
    let receipt = crate::UiPropertyReceipt {
        project: owner.0,
        asset: owner.1,
        project_revision: ProjectRevision::new(9),
        before_revision: 8,
        after_revision: 9,
        before_cursor: cursor,
        after_cursor: accepted_cursor,
        nodes: vec![crate::UiPropertyNodePatch {
            before: before_parent.clone(),
            after: after_parent.clone(),
        }],
    };
    assert!(views.apply_property_receipt(&receipt));
    inspector.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(text(&ui, x).0, "81");
    assert_eq!(text(&ui, y).0, "60");
    assert!(inspector.last_work.writes.is_empty());

    let undo = crate::UiPropertyReceipt {
        before_revision: 9,
        after_revision: 10,
        before_cursor: accepted_cursor,
        after_cursor: ProjectEditCursor { seq: 10, ..cursor },
        nodes: vec![crate::UiPropertyNodePatch {
            before: after_parent,
            after: before_parent,
        }],
        ..receipt
    };
    assert!(views.apply_property_receipt(&undo));
    inspector.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(inspector.last_work.reads, [X]);
    assert_eq!(inspector.last_work.writes, [X]);
    assert_eq!(inspector.last_work.layouts, 0);
    assert_eq!(text(&ui, x).0, "60");
    assert_eq!(text(&ui, y).0, "60");

    let coordinate_rows = inspector
        .current
        .iter()
        .filter(|key| is_coordinate(&key.field))
        .count();
    let panel = ui.runtime_mut().scene_mut();
    panel.update(size, Default::default());
    let down = panel.update(size, pointer(header, true, false));
    let up = panel.update(size, pointer(header, false, true));
    assert!(down.actions.iter().chain(&up.actions).any(|action| {
        action.source == coordinate_group && action.kind == UiActionKind::Collapsed
    }));
    for action in down.actions.into_iter().chain(up.actions) {
        inspector.handle_action(&action, &views, &mut ui);
    }
    inspector.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(inspector.last_work.reads.is_empty());
    assert_eq!(inspector.last_work.removed, coordinate_rows);
    assert!(inspector.rows.owner_for_widget(x).is_none());
    assert_eq!(
        control(&mut inspector, "widget.name", "ui-row-text"),
        original_name
    );
}

#[test]
fn attribute_group_defaults_expanded_and_coordinates_fold_state_persists_across_selection() {
    let (views, mut ui, mut inspector, original, first, owner) = fixture("AnchorPanel");
    // 1. 控件配置与外观分组默认展开
    let attr_group = ui.output().id("ui-attribute-group").unwrap();
    let attr_expanded = ui
        .runtime()
        .scene()
        .with_widget(attr_group, |w| {
            w.as_any()
                .downcast_ref::<eui::Collapse>()
                .unwrap()
                .item("attributes")
                .unwrap()
                .is_expanded()
        })
        .unwrap();
    assert!(attr_expanded, "控件配置与外观分组应默认展开");

    // 2. 展开坐标分组后切换选中到另一个同级控件，展开状态应保持
    let mut document = (*original).clone();
    let second_node = UiLayoutNode::new("Button");
    let second = second_node.id;
    document.nodes.insert(second, second_node);
    let slot = *document.layout(first).unwrap();
    document
        .nodes
        .get_mut(&document.root)
        .unwrap()
        .children
        .push(ChildLink {
            public_slot: None,
            child: second,
            slot,
        });
    views.set_document(Some(Arc::new(document)), 8);
    views.set_selection(Some(first));
    inspector.sync(&mut ui, &views, Some(owner)).unwrap();

    let coord_group = inspector.chrome.coordinate_group;
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut(coord_group, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::Collapse>()
                .unwrap()
                .set_expanded("coordinates", true);
        });
    inspector.handle_action(
        &UiAction::new(coord_group, UiActionKind::Expanded)
            .with_value(UiActionValue::Text("coordinates".into())),
        &views,
        &mut ui,
    );
    inspector.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(inspector.coordinates_expanded);

    // 切换选中到第二个控件
    views.set_selection(Some(second));
    inspector.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(inspector.coordinates_expanded);
    let coord_still_expanded = ui
        .runtime()
        .scene()
        .with_widget(coord_group, |w| {
            w.as_any()
                .downcast_ref::<eui::Collapse>()
                .unwrap()
                .item("coordinates")
                .unwrap()
                .is_expanded()
        })
        .unwrap();
    assert!(coord_still_expanded, "切换选中控件后坐标分组应保持原有展开状态");
}

#[test]
fn inspector_search_filters_fields_and_events_dynamically_with_zero_idle_churn() {
    use eui::WidgetVisibility;
    let (views, mut ui, mut inspector, _, node, owner) = fixture("OverlayPanel");
    let size = Vec2::new(360., 600.);

    // 1. 选中控件时搜索栏可见；取消选中时收起
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(inspector.chrome.search_visible, |w| w.visibility()),
        Some(WidgetVisibility::Visible)
    );
    let total_rows = inspector.current.len();
    assert!(total_rows > 5);

    // 2. 输入搜索词 "background"（按属性 key 过滤）
    let search_input = inspector.chrome.search_input;
    ui.runtime_mut().scene_mut().request_focus(search_input);
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(search_input, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap()
                .set_text("background");
        });
    assert!(inspector.handle_action(
        &UiAction::new(search_input, UiActionKind::ValueChanged)
            .with_value(UiActionValue::Text("background".into())),
        &views,
        &mut ui,
    ));
    assert!(!inspector.has_unconfirmed_draft(ui.runtime().scene()));
    assert!(views.drain_actions().is_empty());

    inspector.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(
        !inspector.current.is_empty() && inspector.current.len() < total_rows,
        "搜索应缩减挂载行数: current={}, total={}",
        inspector.current.len(),
        total_rows
    );
    assert!(
        inspector
            .current
            .iter()
            .any(|k| k.field == "attribute.background"),
        "匹配的属性应保留"
    );
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(inspector.chrome.attribute_visible, |w| w.visibility()),
        Some(WidgetVisibility::Visible)
    );
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(inspector.chrome.slot_visible, |w| w.visibility()),
        Some(WidgetVisibility::Collapsed)
    );
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(inspector.chrome.event_visible, |w| w.visibility()),
        Some(WidgetVisibility::Collapsed)
    );

    // 3. 搜索后空闲帧 0 布局失效
    ui.runtime_mut()
        .scene_mut()
        .update(size, Default::default());
    for _ in 0..3 {
        inspector.sync(&mut ui, &views, Some(owner)).unwrap();
        let frame = ui
            .runtime_mut()
            .scene_mut()
            .update(size, Default::default());
        assert_eq!(frame.timings.layout_passes, 0);
        assert!(!frame.mesh_changed);
    }

    // 4. 输入事件关键词 "click" 应只显示事件分组
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(search_input, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap()
                .set_text("click");
        });
    inspector.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(
        inspector
            .current
            .iter()
            .any(|k| k.field == "behavior.event:ui.activate")
    );
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(inspector.chrome.event_visible, |w| w.visibility()),
        Some(WidgetVisibility::Visible)
    );
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(inspector.chrome.attribute_visible, |w| w.visibility()),
        Some(WidgetVisibility::Collapsed)
    );

    // 5. 清空搜索词后恢复所有属性行与分组
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(search_input, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap()
                .set_text("");
        });
    inspector.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(inspector.current.len(), total_rows);
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(inspector.chrome.slot_visible, |w| w.visibility()),
        Some(WidgetVisibility::Visible)
    );
    assert!(views.drain_actions().is_empty());

    // 6. 取消选中时搜索栏自动隐藏
    views.set_selection(None);
    inspector.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(inspector.chrome.search_visible, |w| w.visibility()),
        Some(WidgetVisibility::Collapsed)
    );
    // 重新选中后恢复可见
    views.set_selection(Some(node));
    inspector.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(inspector.chrome.search_visible, |w| w.visibility()),
        Some(WidgetVisibility::Visible)
    );
}

#[test]
fn border_beam_create_select_render_and_switch_selection_repro() {
    use cell_id::IdGeneratorExt;
    use cell_project::ProjectDomainAdapter;
    use ui_editor::layout_document::{StoredAnchorAxis, StoredLength};

    let (views, mut ui, mut inspector, original, button_id, owner) = fixture("AnchorPanel");
    // 将 Button 放到 (260, 20)，避免与默认放在 (0, 0) 的 200x100 BorderBeam 重叠
    let mut base = (*original).clone();
    base.nodes.get_mut(&base.root).unwrap().children[0].slot = StoredSlot::Anchor {
        item: StoredItemLayout {
            width: StoredLength::Pixels(100.0),
            height: StoredLength::Pixels(36.0),
            ..Default::default()
        },
        x: StoredAnchorAxis::Point {
            at: 0.0,
            offset: 260.0,
        },
        y: StoredAnchorAxis::Point {
            at: 0.0,
            offset: 20.0,
        },
        pivot: [0.0, 0.0],
    };

    let adapter = ui_editor::UiProjectAdapter::new();
    let bytes = adapter.encode_layout(&base).unwrap();
    let request = cell_semantics::SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: ui_editor::widget_ref(owner.1, base.root),
        operation: "ui.widget_create".parse().unwrap(),
        arguments: BTreeMap::from([(
            "ui.widget_kind".parse().unwrap(),
            cell_semantics::SemanticValue::Text("BorderBeam".into()),
        )]),
        expected_revision: Some(7),
        dry_run: false,
    };
    let result = adapter
        .apply_action(owner.1, &bytes, 7, &request)
        .unwrap();
    let doc = Arc::new(adapter.decode_layout(&result.bytes).unwrap());
    let beam_id = doc
        .nodes
        .values()
        .find(|n| n.tag == "BorderBeam")
        .expect("BorderBeam created")
        .id;
    let content_id = doc.nodes[&beam_id].children[0].child;

    // 1. 验证默认尺寸为 200×100 而非 0×0
    let beam_slot = doc.layout(beam_id).expect("BorderBeam slot");
    let beam_item = beam_slot.item().expect("Anchor item layout");
    assert_eq!(beam_item.width, StoredLength::Pixels(200.0));
    assert_eq!(beam_item.height, StoredLength::Pixels(100.0));

    views.set_document(Some(doc.clone()), 8);
    let mut canvas = eui::UiScene::from_boxed(views.canvas_widget());
    let size = Vec2::new(600., 450.);
    canvas.update(size, Default::default());
    canvas.render(size);

    // 2. 选中 BorderBeam，验证属性检查器暴露全部 10 个注册属性
    views.set_selection(Some(beam_id));
    let sync_res = inspector.sync(&mut ui, &views, Some(owner));
    assert!(
        sync_res.is_ok(),
        "inspector.sync(BorderBeam) failed: {sync_res:?}"
    );
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(360., 600.), Default::default());
    ui.runtime_mut()
        .scene_mut()
        .render(Vec2::new(360., 600.));
    canvas.update(size, Default::default());
    canvas.render(size);

    let snap = views
        .inspector_snapshot()
        .expect("inspector snapshot for BorderBeam");
    assert_eq!(snap.selected, beam_id);
    assert!(snap.error.is_none(), "snapshot error: {:?}", snap.error);
    for attr in [
        "enabled",
        "hover-only",
        "count",
        "duration",
        "size",
        "line-width",
        "outset",
        "border-radius",
        "color",
        "color-gradient",
    ] {
        let field_key = format!("attribute.{attr}");
        let field = snap
            .fields
            .iter()
            .find(|f| f.key == field_key)
            .unwrap_or_else(|| panic!("BorderBeam 缺少属性字段 {field_key}"));
        if attr == "color" {
            assert_eq!(field.editor, crate::inspector_schema::UiInspectorEditorKind::Color);
        } else if attr == "color-gradient" {
            assert_eq!(field.editor, crate::inspector_schema::UiInspectorEditorKind::Text);
        }
    }

    // 3. 在画布上点击 Button 应能顺利切换选中到 Button
    let (_, pan, zoom) = views.preview_canvas_transform();
    let btn_pos = pan + Vec2::new(300., 36.) * zoom;
    canvas.update(
        size,
        eui::UiInput {
            pointer: Some(eui::PointerState {
                position: btn_pos,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..Default::default()
        },
    );
    canvas.update(
        size,
        eui::UiInput {
            pointer: Some(eui::PointerState {
                position: btn_pos,
                pressed: false,
                released: true,
            }),
            ..Default::default()
        },
    );
    let after_click = views.inspector_snapshot().unwrap().selected;
    assert_eq!(
        after_click, button_id,
        "选中 BorderBeam 后点击画布上的 Button 应能切换选中到 Button"
    );

    // 4. 极小尺寸（1×1 / 2×2）渲染 BorderBeam 不应 panic
    let mut tiny_doc = (*doc).clone();
    if let Some(link) = tiny_doc
        .nodes
        .get_mut(&tiny_doc.root)
        .unwrap()
        .children
        .iter_mut()
        .find(|l| l.child == beam_id)
        && let StoredSlot::Anchor { item, .. } = &mut link.slot
    {
        item.width = StoredLength::Pixels(1.0);
        item.height = StoredLength::Pixels(1.0);
    }
    views.set_document(Some(Arc::new(tiny_doc)), 9);
    views.set_selection(Some(beam_id));
    inspector.sync(&mut ui, &views, Some(owner)).unwrap();
    canvas.update(size, Default::default());
    canvas.render(size);

    // 5. 切换选中到 content_id 再切回 beam_id
    views.set_selection(Some(content_id));
    inspector.sync(&mut ui, &views, Some(owner)).unwrap();
    views.set_selection(Some(beam_id));
    inspector.sync(&mut ui, &views, Some(owner)).unwrap();
}

#[test]
fn border_beam_preview_mode_frames_semantics_and_render_do_not_crash() {
    use cell_id::IdGeneratorExt;
    use cell_project::ProjectDomainAdapter;

    for parent_tag in ["AnchorPanel", "OverlayPanel"] {
        let (views, mut ui, mut inspector, original, _button_id, owner) = fixture(parent_tag);
        let adapter = ui_editor::UiProjectAdapter::new();
        let bytes = adapter.encode_layout(&original).unwrap();
        let request = cell_semantics::SemanticActionRequest {
            request_id: cell_id::SystemIdGenerator.generate(),
            target: ui_editor::widget_ref(owner.1, original.root),
            operation: "ui.widget_create".parse().unwrap(),
            arguments: BTreeMap::from([(
                "ui.widget_kind".parse().unwrap(),
                cell_semantics::SemanticValue::Text("BorderBeam".into()),
            )]),
            expected_revision: Some(7),
            dry_run: false,
        };
        let result = adapter
            .apply_action(owner.1, &bytes, 7, &request)
            .unwrap();
        let doc = adapter.decode_layout(&result.bytes).unwrap();
        let beam_id = doc
            .nodes
            .values()
            .find(|n| n.tag == "BorderBeam")
            .unwrap()
            .id;

        // 测试默认、hover-only、gradient、render-surface="cached" 四种配置
        for (variant, attrs) in [
            ("default", vec![]),
            ("hover_only", vec![("hover-only", "true")]),
            (
                "gradient",
                vec![("color-gradient", "#ff0000, #00ff00, #0000ff")],
            ),
            ("cached_surface", vec![("render-surface", "cached")]),
        ] {
            let mut variant_doc = doc.clone();
            for (k, v) in attrs {
                variant_doc
                    .nodes
                    .get_mut(&beam_id)
                    .unwrap()
                    .attributes
                    .insert(k.into(), v.into());
            }
            let doc_arc = Arc::new(variant_doc);
            let mut canvas = eui::UiScene::from_boxed(views.canvas_widget());
            views.set_resources(canvas.font_atlas(), canvas.image_atlas());
            views.set_document(Some(doc_arc), 8);
            views.set_selection(Some(beam_id));

            let size = Vec2::new(800., 600.);
            canvas.update(size, Default::default());
            canvas.render(size);
            inspector.sync(&mut ui, &views, Some(owner)).unwrap();

            // 切换到预览模式（与点击顶部标题栏“布局预览”按钮一致）
            views.activate_titlebar_mode(crate::author_view::UiAuthorMode::Preview);
            views.invalidate_changed_views(&mut canvas);
            inspector.sync(&mut ui, &views, Some(owner)).unwrap();

            let (bounds, pan, zoom) = views.preview_canvas_transform();
            let beam_center = bounds.min + pan + Vec2::new(60., 40.) * zoom;

            for i in 0..8 {
                let pointer = match i {
                    1 => Some(eui::PointerState {
                        position: beam_center,
                        pressed: false,
                        released: false,
                    }),
                    2 => Some(eui::PointerState {
                        position: beam_center,
                        pressed: true,
                        released: false,
                    }),
                    3 => Some(eui::PointerState {
                        position: beam_center,
                        pressed: false,
                        released: true,
                    }),
                    _ => None,
                };
                let frame = canvas.update(
                    size,
                    eui::UiInput {
                        delta_seconds: 1.0 / 60.0,
                        window_focused: Some(true),
                        pointer,
                        pointer_pressed: i == 2,
                        ..Default::default()
                    },
                );
                let _ = canvas.semantics_tree();
                let _ = views.observe_preview_automation();
                let mesh = canvas.render(size);
                assert!(
                    !mesh.vertices.is_empty() || !mesh.primitives.is_empty(),
                    "parent={parent_tag} variant={variant} frame={i} produced empty mesh"
                );
                let _ = frame;
            }

            // 切回设计模式再切回预览模式
            views.activate_titlebar_mode(crate::author_view::UiAuthorMode::Design);
            views.invalidate_changed_views(&mut canvas);
            canvas.update(size, Default::default());
            canvas.render(size);
        }
    }
}
