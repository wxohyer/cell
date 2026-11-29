use super::*;
use eui::{FontAtlas, Theme, UiValue};
use math::Vec2;
use std::{collections::BTreeMap, sync::Arc};
use ui_editor::layout_document::{
    ChildLink, LayoutDocument, StoredAlign, StoredItemLayout, StoredSlot, UiLayoutNode,
};

fn fixture() -> (
    UiAuthorViews,
    DeclarativeUi,
    UiWidgetInspector,
    Arc<LayoutDocument>,
    UiNodeId,
    (ProjectId, AssetId),
) {
    let views = UiAuthorViews::new();
    let mut document = LayoutDocument::new("Formula Inspector", UiLayoutNode::new("OverlayPanel"));
    let mut formula = UiLayoutNode::new("MathFormula");
    formula.text = "x^2".into();
    let node = formula.id;
    document.nodes.insert(node, formula);
    document
        .nodes
        .get_mut(&document.root)
        .unwrap()
        .children
        .push(ChildLink {
            public_slot: None,
            child: node,
            slot: StoredSlot::Overlay {
                item: StoredItemLayout::default(),
                horizontal: StoredAlign::Start,
                vertical: StoredAlign::Start,
            },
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
    rows.set_author_project_context(Some(cell_project::ProjectRevision::new(1)));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(360., 600.), Default::default());
    (views, ui, rows, document, node, owner)
}
fn control(rows: &mut UiWidgetInspector, name: &str) -> WidgetId {
    let key = rows
        .current
        .iter()
        .find(|key| key.field == "widget.text")
        .unwrap()
        .clone();
    rows.rows.row(&key).unwrap().id(name).unwrap()
}
fn activate(
    rows: &mut UiWidgetInspector,
    ui: &mut DeclarativeUi,
    views: &UiAuthorViews,
    name: &str,
) {
    let id = control(rows, name);
    rows.handle_action(&UiAction::new(id, UiActionKind::Activated), views, ui);
}
fn source(
    rows: &mut UiWidgetInspector,
    ui: &mut DeclarativeUi,
    views: &UiAuthorViews,
    text: &str,
    kind: UiActionKind,
) {
    let id = control(rows, "ui-row-text");
    rows.handle_action(
        &UiAction::new(id, kind).with_value(UiActionValue::Text(text.into())),
        views,
        ui,
    );
}
#[test]
fn formula_newline_and_enter_only_change_draft_and_explicit_confirm_queues_once() {
    let (views, mut ui, mut rows, document, node, _) = fixture();
    activate(&mut rows, &mut ui, &views, "ui-formula-open");
    let candidate = "y=x^2\n+2x+1";
    source(
        &mut rows,
        &mut ui,
        &views,
        candidate,
        UiActionKind::ValueChanged,
    );
    source(
        &mut rows,
        &mut ui,
        &views,
        candidate,
        UiActionKind::Submitted,
    );
    assert!(views.drain_actions().is_empty());
    assert_eq!(document.nodes[&node].text.as_str(), "x^2");
    assert!(rows.formula_has_unconfirmed_draft());
    activate(&mut rows, &mut ui, &views, "ui-formula-confirm");
    let actions = views.drain_actions();
    assert!(
        matches!(actions.as_slice(),[crate::UiAuthorAction::SetProperty { value, .. }] if value==&cell_semantics::SemanticValue::Text(candidate.into())),
        "{actions:?}"
    );
    activate(&mut rows, &mut ui, &views, "ui-formula-confirm");
    assert!(views.drain_actions().is_empty());
}
#[test]
fn formula_invalid_confirm_and_cancel_leave_authority_untouched() {
    let (views, mut ui, mut rows, document, node, _) = fixture();
    activate(&mut rows, &mut ui, &views, "ui-formula-open");
    source(
        &mut rows,
        &mut ui,
        &views,
        r"\frac{",
        UiActionKind::ValueChanged,
    );
    activate(&mut rows, &mut ui, &views, "ui-formula-confirm");
    assert!(views.drain_actions().is_empty());
    assert!(rows.formula_has_unconfirmed_draft());
    activate(&mut rows, &mut ui, &views, "ui-formula-cancel");
    assert!(!rows.formula_has_unconfirmed_draft());
    assert!(views.drain_actions().is_empty());
    assert_eq!(document.nodes[&node].text.as_str(), "x^2");
}
#[test]
fn formula_stale_document_draft_cannot_confirm() {
    let (views, mut ui, mut rows, document, node, owner) = fixture();
    activate(&mut rows, &mut ui, &views, "ui-formula-open");
    source(
        &mut rows,
        &mut ui,
        &views,
        "x^3",
        UiActionKind::ValueChanged,
    );
    let mut next = (*document).clone();
    next.nodes.get_mut(&node).unwrap().text = "x^4".into();
    views.set_document(Some(Arc::new(next)), 8);
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    activate(&mut rows, &mut ui, &views, "ui-formula-confirm");
    assert!(views.drain_actions().is_empty());
}
