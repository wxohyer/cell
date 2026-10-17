//! Numeric library reads borrow the authoritative model before inspecting values.
use super::*;
use ui_editor::layout_document::{LayoutBudget, LayoutDocument, UiLayoutNode};

fn instance(tag: &str) -> (RuntimeUiInstance, UiNodeId) {
    let registry = WidgetFactoryRegistry::new();
    let mut node = UiLayoutNode::new(tag);
    if tag == "Slider" {
        node.attributes.insert("min".into(), "0".into());
        node.attributes.insert("max".into(), "10".into());
        node.attributes.insert("step".into(), "2".into());
    }
    if tag == "TextInput" {
        node.text = "private seed".into();
    }
    let id = node.id;
    let document = LayoutDocument::new("Library number", node);
    let prepared =
        PreparedUiDocument::from_layout(&document, 7, &registry, LayoutBudget::default()).unwrap();
    let instance = RuntimeUiInstance::build(
        &prepared,
        &registry,
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
        Theme::dark(),
    )
    .unwrap();
    (instance, id)
}

#[test]
fn number_getter_reads_model_and_real_normalized_silent_writes() {
    let (mut ui, node) = instance("Slider");
    let initial = ui.get_number(node).unwrap();
    // A presentation change alone cannot become the library's model value.
    let widget = ui.widget_for(node).unwrap();
    ui.built
        .scene
        .with_widget_mut_preserving_structure(widget, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::Slider>()
                .unwrap()
                .set_value(9.);
        });
    assert_eq!(ui.get_number(node).unwrap(), initial);
    assert_eq!(
        ui.set_value(node, UiValue::Number(7.1)).unwrap(),
        UiValue::Number(8.)
    );
    assert_eq!(ui.get_number(node).unwrap(), 8.);
    assert_eq!(
        ui.set_value(node, UiValue::Number(99.)).unwrap(),
        UiValue::Number(10.)
    );
    assert_eq!(ui.get_number(node).unwrap(), 10.);
    assert!(ui.arrange(Vec2::new(480., 400.)).unwrap().events.is_empty());
    assert!(ui.set_value(node, UiValue::Number(f64::NAN)).is_err());
    assert_eq!(ui.get_number(node).unwrap(), 10.);
    let (other, other_node) = instance("Slider");
    assert_eq!(other.get_number(other_node).unwrap(), initial);
}

#[test]
fn number_getter_rejects_large_text_and_other_non_numeric_models() {
    let (mut ui, node) = instance("TextInput");
    ui.set_text(node, &"x".repeat(MAX_RUNTIME_VALUE_BYTES))
        .unwrap();
    let bytes = ui.retained_value_bytes();
    let state = ui.state.node(node).unwrap();
    let Some(UiValue::Text(text)) = state.value.as_ref() else {
        panic!()
    };
    let original_allocation = text.as_ptr();
    let rejected = ui.get_number(node).unwrap_err();
    assert_eq!(rejected.field, "runtime.type");
    assert!(rejected.reason.len() < 100);
    assert_eq!(ui.retained_value_bytes(), bytes);
    let Some(UiValue::Text(text)) = ui.state.node(node).unwrap().value.as_ref() else {
        panic!()
    };
    assert_eq!(text.as_ptr(), original_allocation);
    assert_eq!(text.len(), MAX_RUNTIME_VALUE_BYTES);
    for tag in ["Checkbox", "Label", "Button"] {
        let (ui, node) = instance(tag);
        assert_eq!(ui.get_number(node).unwrap_err().field, "runtime.type");
    }
}

#[test]
fn sensitive_and_non_finite_number_reads_have_typed_redacted_errors() {
    let (mut ui, node) = instance("Slider");
    // Defense at the borrow boundary even if an internal producer violates the
    // normal finite state invariant. Sensitive data is rejected first.
    let state = ui.state.nodes.get_mut(&node).unwrap();
    state.value = Some(UiValue::Number(f64::NAN));
    state.sensitive = true;
    let rejected = ui.get_number(node).unwrap_err();
    assert_eq!(rejected.field, "runtime.sensitive");
    assert!(!rejected.reason.contains("NaN"));
    ui.state.nodes.get_mut(&node).unwrap().sensitive = false;
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        ui.state.nodes.get_mut(&node).unwrap().value = Some(UiValue::Number(value));
        assert_eq!(ui.get_number(node).unwrap_err().field, "runtime.value");
    }
}

#[test]
fn number_getter_preserves_original_capacity_and_live_instance_guards() {
    let (mut ui, node) = instance("Slider");
    let value = ui.get_number(node).unwrap();
    assert_eq!(
        ui.set_state_budget(0).unwrap_err().field,
        "runtime.capacity"
    );
    assert_eq!(ui.get_number(node).unwrap(), value);
    let foreign = SystemIdGenerator.generate();
    assert_eq!(ui.get_number(foreign).unwrap_err().field, "runtime.target");
    ui.close().unwrap();
    assert_eq!(ui.get_number(node).unwrap_err().field, "runtime.closed");
    assert_eq!(ui.get_number(foreign).unwrap_err().field, "runtime.closed");
}
