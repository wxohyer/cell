use eui::BoundedSemanticsWidget;
#[path = "../inspector_cross_axis_tests.rs"]
mod cross_axis;
#[path = "../inspector_mixed_boolean_tests.rs"]
mod mixed_boolean;

mod color;
mod events;
mod layout_and_margin;
mod projection_and_widgets;
mod submission_and_fields;

use super::*;
use eui::{FontAtlas, Theme, UiValue, Widget};
use math::Vec2;
use std::{collections::BTreeMap, sync::Arc};
use ui_editor::layout_document::{
    ChildLink, EuiSlotExt, LayoutDocument, StoredAlign, StoredItemLayout, StoredSlot, UiLayoutNode,
};

type InspectorFixture = (
    UiAuthorViews,
    DeclarativeUi,
    UiWidgetInspector,
    Arc<LayoutDocument>,
    UiNodeId,
    (ProjectId, AssetId),
);

fn fixture(parent_tag: &str) -> InspectorFixture {
    fixture_with_theme(parent_tag, Theme::dark())
}

fn fixture_with_theme(parent_tag: &str, theme: Theme) -> InspectorFixture {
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
        theme,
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

