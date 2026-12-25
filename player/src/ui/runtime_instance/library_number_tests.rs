//! Numeric library reads borrow the authoritative model before inspecting values.
use super::*;
use cell_ui::{LayoutBudget, UiLayoutNode};
type RuntimeUiInstance = super::RuntimeUiInstance<()>;

fn instance(tag: &str) -> (RuntimeUiInstance, UiNodeId) {
    instance_with_attributes(tag, BTreeMap::new())
}

fn instance_with_attributes(
    tag: &str,
    attributes: BTreeMap<String, String>,
) -> (RuntimeUiInstance, UiNodeId) {
    let registry = WidgetFactoryRegistry::new();
    let mut node: UiLayoutNode<()> = UiLayoutNode::new(tag);
    if tag == "Slider" {
        node.attributes.insert("min".into(), "0".into());
        node.attributes.insert("max".into(), "10".into());
        node.attributes.insert("step".into(), "2".into());
    }
    if tag == "TextInput" {
        node.text = "private seed".into();
    }
    node.attributes.extend(attributes);
    let id = node.id;
    let document = cell_ui::runtime::UiRuntimeData {
        plot_curves: vec![],
        property_bindings: vec![],
        root: id,
        nodes: BTreeMap::from([(id, node)]),
        stylesheet: String::new(),
        public_slots: BTreeMap::new(),
    };
    let prepared = PreparedUiDocument::from_runtime_data(
        &document,
        7,
        None,
        &registry,
        LayoutBudget::default(),
    )
    .unwrap();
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

#[test]
fn render_refresh_keeps_private_empty_preedit_receipt_until_text_commit() {
    let (mut driver, node) = instance("TextInput");
    driver.set_input_gate(RuntimeInputGate::Running).unwrap();
    driver.arrange(Vec2::new(200., 40.)).unwrap();
    driver.focus(node).unwrap();
    driver.set_host_focus(true).unwrap();
    for preedit in ["拼音", ""] {
        driver
            .update_event(
                Vec2::new(200., 40.),
                UiInput::default(),
                UiEventKind::Ime(eui::UiImeEvent {
                    preedit: preedit.into(),
                    cursor: None,
                }),
            )
            .unwrap();
    }
    let receipt = driver.pending_ime_commit;
    assert!(receipt.is_some());
    driver.refresh_view(node, None).unwrap();
    assert_eq!(driver.pending_ime_commit, receipt);
    let frame = driver
        .update_event(
            Vec2::new(200., 40.),
            UiInput::default(),
            UiEventKind::Text(eui::UiTextEvent {
                text: "中文".into(),
            }),
        )
        .unwrap();
    assert_eq!(frame.events.len(), 1);
    assert!(driver.get_text(node).unwrap().contains("中文"));
}

#[test]
fn renderer_replacement_withdraws_all_view_surfaces_without_retiring_focus() {
    let (main, main_root) = instance("TextInput");
    let (partition, partition_root) = instance("TextInput");
    let mut prepared = main.prepared.clone();
    prepared.parts.push(partition.prepared);
    let mut driver = RuntimeUiInstance::build(
        &prepared,
        &WidgetFactoryRegistry::new(),
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
        Theme::dark(),
    )
    .unwrap();
    let views = [main_root, partition_root];
    let size = Vec2::new(200., 40.);
    for view in views {
        driver.arrange_view(view, size).unwrap();
        driver
            .with_view(view, |driver| {
                let scene = &mut driver.built.scene;
                assert!(scene.set_surface_policy(scene.root().id(), eui::UiSurfacePolicy::Cached));
                Ok(())
            })
            .unwrap();
    }
    driver.set_input_gate(RuntimeInputGate::Running).unwrap();
    driver.set_host_focus(true).unwrap();
    driver.focus(main_root).unwrap();
    let plans = views.map(|view| {
        driver.refresh_view(view, None).unwrap();
        let plan = &driver.view_scene(view).unwrap().surface_plans()[0];
        (plan.image, plan.generation)
    });
    for (view, (image, generation)) in views.into_iter().zip(plans) {
        assert!(driver.set_surface_ready(image, generation, true));
        driver.refresh_view(view, None).unwrap();
        assert!(driver.view_scene(view).unwrap().surface_plans()[0].sampled);
    }
    let focused = driver.view_lease(main_root).unwrap();
    assert_eq!(focused.focused, driver.widget_for(main_root));

    driver.invalidate_surface_residency();

    for (view, (image, generation)) in views.into_iter().zip(plans) {
        driver.refresh_view(view, None).unwrap();
        let plan = &driver.view_scene(view).unwrap().surface_plans()[0];
        assert!(!plan.sampled);
        assert_eq!((plan.image, plan.generation), (image, generation));
        assert!(driver.set_surface_ready(image, generation, true));
    }
    assert_eq!(driver.view_lease(main_root).unwrap(), focused);
}

#[cfg(feature = "math-formula")]
#[test]
fn formula_runtime_write_validates_before_mutating_model_widget_or_retained_accounting() {
    let (mut ui, node) = instance("MathFormula");
    let legal = r"y=\frac{x^2}{2}+1";
    ui.set_text(node, legal).unwrap();
    let retained = ui.retained_value_bytes();
    let widget_id = ui.widget_for(node).unwrap();
    for invalid in [r"\frac{", r"\unknown", &"x".repeat(8193)] {
        let error = ui.set_text(node, invalid).unwrap_err();
        assert_eq!(error.field, "runtime.formula");
        assert_eq!(ui.get_text(node).unwrap(), legal);
        assert_eq!(ui.retained_value_bytes(), retained);
        let displayed = ui
            .built
            .scene
            .with_widget(widget_id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::MathFormula>()
                    .unwrap()
                    .text()
                    .unwrap()
                    .to_string()
            })
            .unwrap();
        assert_eq!(displayed, legal);
    }
    let replacement = r"y=\sqrt{x}+2";
    ui.set_text(node, replacement).unwrap();
    assert_eq!(ui.get_text(node).unwrap(), replacement);
    assert!(ui.arrange(Vec2::new(640., 400.)).unwrap().events.is_empty());
}

#[test]
fn range_slider_lifecycle_cancellation_restores_typed_model_and_survives_rebuild() {
    for paused in [false, true] {
        let (mut ui, node) = instance_with_attributes(
            "Slider",
            BTreeMap::from([
                ("range".into(), "true".into()),
                ("range-start".into(), "2".into()),
                ("range-end".into(), "8".into()),
            ]),
        );
        let size = Vec2::new(300.0, 80.0);
        ui.arrange(size).unwrap();
        ui.set_input_gate(RuntimeInputGate::Running).unwrap();
        ui.set_host_focus(true).unwrap();
        let widget = ui.widget_for(node).unwrap();
        let point = |ui: &RuntimeUiInstance, fraction: f32| {
            ui.built
                .scene
                .with_widget(widget, |w| {
                    let slider = w.as_any().downcast_ref::<eui::Slider>().unwrap();
                    let b = w.bounds();
                    Vec2::new(
                        b.min.x
                            + slider.style().padding.x
                            + (b.width() - 2.0 * slider.style().padding.x) * fraction,
                        (b.min.y + b.max.y) * 0.5,
                    )
                })
                .unwrap()
        };
        ui.update(
            size,
            UiInput {
                pointer: Some(eui::PointerState {
                    position: point(&ui, 0.2),
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..Default::default()
            },
        )
        .unwrap();
        ui.update(
            size,
            UiInput {
                pointer: Some(eui::PointerState {
                    position: point(&ui, 0.4),
                    pressed: true,
                    released: false,
                }),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            ui.get_value(node).unwrap(),
            UiValue::Range {
                start: 4.0,
                end: 8.0
            }
        );
        if paused {
            ui.set_input_gate(RuntimeInputGate::Paused).unwrap();
            let idle = ui.update(size, UiInput::default()).unwrap();
            assert!(idle.events.is_empty());
        } else {
            ui.set_host_focus(false).unwrap();
        }
        assert_eq!(
            ui.get_value(node).unwrap(),
            UiValue::Range {
                start: 2.0,
                end: 8.0
            }
        );
        ui.rebuild_retaining_state(&WidgetFactoryRegistry::new())
            .unwrap();
        assert_eq!(
            ui.get_value(node).unwrap(),
            UiValue::Range {
                start: 2.0,
                end: 8.0
            }
        );
        assert_eq!(
            ui.built
                .scene
                .with_widget(ui.widget_for(node).unwrap(), |w| w
                    .as_any()
                    .downcast_ref::<eui::Slider>()
                    .unwrap()
                    .range_values())
                .unwrap(),
            Some([2.0, 8.0])
        );
    }
}

#[test]
fn invalid_typed_ranges_cannot_change_runtime_model_or_widget() {
    let (mut ui, node) = instance_with_attributes(
        "Slider",
        BTreeMap::from([
            ("range".into(), "true".into()),
            ("range-start".into(), "2".into()),
            ("range-end".into(), "8".into()),
        ]),
    );
    for invalid in [
        UiValue::Range {
            start: f64::NAN,
            end: 8.0,
        },
        UiValue::Range {
            start: 2.0,
            end: f64::INFINITY,
        },
        UiValue::Range {
            start: 8.0,
            end: 2.0,
        },
    ] {
        assert!(ui.set_value(node, invalid).is_err());
        assert_eq!(
            ui.get_value(node).unwrap(),
            UiValue::Range {
                start: 2.0,
                end: 8.0
            }
        );
        assert_eq!(
            ui.built
                .scene
                .with_widget(ui.widget_for(node).unwrap(), |w| w
                    .as_any()
                    .downcast_ref::<eui::Slider>()
                    .unwrap()
                    .range_values())
                .unwrap(),
            Some([2.0, 8.0])
        );
    }
}

#[cfg(feature = "color-picker")]
#[test]
fn color_picker_css_runtime_roundtrip_clear_and_invalid_write_are_atomic() {
    let (mut ui, node) = instance_with_attributes(
        "ColorPicker",
        BTreeMap::from([("mode".into(), "both".into())]),
    );
    for value in [
        "#F008",
        "linear-gradient(90deg, #FF0000 0%, #0000FF80 100%)",
    ] {
        ui.set_text(node, value).unwrap();
        let canonical = ui.get_text(node).unwrap();
        let parsed = eui::ColorPickerValue::parse_css(&canonical).unwrap();
        assert!(parsed.is_some());
        let bytes = ui.retained_value_bytes();
        for invalid in [
            "invalid",
            "linear-gradient(90deg, #fff 0%)",
            "rgba(0,0,0,NaN)",
        ] {
            assert!(ui.set_text(node, invalid).is_err());
            assert_eq!(ui.get_text(node).unwrap(), canonical);
            assert_eq!(ui.retained_value_bytes(), bytes);
        }
        let widget = ui.widget_for(node).unwrap();
        assert_eq!(
            ui.built
                .scene
                .with_widget(widget, |w| w
                    .as_any()
                    .downcast_ref::<eui::ColorPicker>()
                    .unwrap()
                    .css_value())
                .unwrap(),
            canonical
        );
    }
    ui.set_text(node, "").unwrap();
    assert_eq!(ui.get_text(node).unwrap(), "");
    assert!(ui.arrange(Vec2::new(640., 400.)).unwrap().events.is_empty());
}

#[cfg(feature = "color-picker")]
#[test]
fn color_picker_disabled_alpha_runtime_normalizes_model_and_widget_together() {
    let (mut ui, node) = instance_with_attributes(
        "ColorPicker",
        BTreeMap::from([("disabled-alpha".into(), "true".into())]),
    );
    ui.set_text(node, "#12345680").unwrap();
    assert_eq!(ui.get_text(node).unwrap(), "#123456");
    let widget = ui.widget_for(node).unwrap();
    assert_eq!(
        ui.built
            .scene
            .with_widget(widget, |w| w
                .as_any()
                .downcast_ref::<eui::ColorPicker>()
                .unwrap()
                .color()
                .to_rgba()[3])
            .unwrap(),
        255
    );
    ui.set_text(node, "").unwrap();
    assert_eq!(ui.get_text(node).unwrap(), "");
    assert_eq!(
        ui.built
            .scene
            .with_widget(widget, |w| {
                let picker = w.as_any().downcast_ref::<eui::ColorPicker>().unwrap();
                (picker.picker_value().cloned(), picker.css_value())
            })
            .unwrap(),
        (None, String::new())
    );
}

#[cfg(feature = "color-picker")]
#[test]
fn color_picker_runtime_budget_failure_preserves_model_widget_and_accounting() {
    let (mut ui, node) = instance_with_attributes(
        "ColorPicker",
        BTreeMap::from([("mode".into(), "both".into())]),
    );
    ui.set_text(node, "#123456").unwrap();
    let before = ui.get_text(node).unwrap();
    let bytes = ui.retained_value_bytes();
    ui.set_state_budget(bytes).unwrap();
    assert!(
        ui.set_text(node, "linear-gradient(90deg, #FF0000 0%, #0000FF 100%)")
            .is_err()
    );
    assert_eq!(ui.get_text(node).unwrap(), before);
    assert_eq!(ui.retained_value_bytes(), bytes);
    let widget = ui.widget_for(node).unwrap();
    assert_eq!(
        ui.built
            .scene
            .with_widget(widget, |w| w
                .as_any()
                .downcast_ref::<eui::ColorPicker>()
                .unwrap()
                .css_value())
            .unwrap(),
        before
    );
}
