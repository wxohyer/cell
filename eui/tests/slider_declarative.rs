use eui::*;
use std::collections::BTreeMap;

fn build(
    xml: &str,
    css: &str,
    model: BTreeMap<String, UiValue>,
) -> Result<DeclarativeUi, DeclarativeError> {
    DeclarativeUi::new_with_theme(
        xml,
        css,
        &WidgetFactoryRegistry::new(),
        model,
        Theme::dark(),
        FontAtlas::default(),
    )
}
fn inspect<T>(ui: &DeclarativeUi, read: impl FnOnce(&Slider) -> T) -> T {
    let id = ui.output().id("s").unwrap();
    ui.runtime()
        .scene()
        .with_widget(id, |w| read(w.as_any().downcast_ref::<Slider>().unwrap()))
        .unwrap()
}

#[test]
fn partial_physical_dimensions_survive_orientation_and_runtime_theme_changes() {
    for vertical in [false, true] {
        for width_only in [false, true] {
            let xml = format!(
                "<Slider id=\"s\" class=\"physical\" orientation=\"{}\"/>",
                if vertical { "vertical" } else { "horizontal" }
            );
            let css = format!(
                ".physical {{ {}: 47; }}",
                if width_only { "width" } else { "height" }
            );
            let mut ui = build(&xml, &css, BTreeMap::new()).unwrap();
            for mut theme in [Theme::dark(), Theme::light()] {
                theme.metrics.control_height_compact = 39.0;
                ui.set_theme(theme).unwrap();
                let expected = if width_only {
                    math::Vec2::new(47.0, if vertical { 200.0 } else { 39.0 })
                } else {
                    math::Vec2::new(if vertical { 39.0 } else { 200.0 }, 47.0)
                };
                assert_eq!(
                    inspect(&ui, |s| s.style().preferred_size),
                    expected,
                    "vertical={vertical}, width_only={width_only}"
                );
            }
        }
    }
}

#[test]
fn range_bindings_keep_typed_values_and_reject_nonfinite_or_inverted_updates() {
    let xml = "<Slider id=\"s\" range=\"true\" min=\"0\" max=\"100\" range-start=\"20\" range-end=\"80\" bind=\"limits\"/>";
    let mut model = BTreeMap::from([(
        "limits".into(),
        UiValue::Range {
            start: 30.0,
            end: 70.0,
        },
    )]);
    let mut ui = build(xml, "", model.clone()).unwrap();
    assert_eq!(inspect(&ui, Slider::range_values), Some([30.0, 70.0]));
    for invalid in [
        UiValue::Range {
            start: f64::NAN,
            end: 80.0,
        },
        UiValue::Range {
            start: 20.0,
            end: f64::INFINITY,
        },
        UiValue::Range {
            start: 80.0,
            end: 20.0,
        },
    ] {
        ui.view_model_mut().insert("limits".into(), invalid);
        assert!(!ui.apply_bindings());
        assert_eq!(inspect(&ui, Slider::range_values), Some([30.0, 70.0]));
    }
    model.insert(
        "limits".into(),
        UiValue::Range {
            start: 25.0,
            end: 75.0,
        },
    );
    ui.view_model_mut().clone_from(&model);
    assert!(ui.apply_bindings());
    assert_eq!(inspect(&ui, Slider::range_values), Some([25.0, 75.0]));
    let rebuilt = build(xml, "", model).unwrap();
    assert_eq!(inspect(&rebuilt, Slider::range_values), Some([25.0, 75.0]));
}

#[test]
fn invalid_range_and_marks_declarations_fail_before_mounting_widgets() {
    for xml in [
        "<Slider range=\"true\" range-start=\"20\"/>",
        "<Slider range=\"true\" range-start=\"80\" range-end=\"20\"/>",
        "<Slider range-start=\"20\" range-end=\"80\"/>",
        "<Slider min=\"0\" max=\"100\" marks=\"25:a;25:b\"/>",
        "<Slider min=\"0\" max=\"100\" marks=\"101:outside\"/>",
        "<Slider marks=\"NaN:invalid\"/>",
        "<Slider step=\"0\"/>",
    ] {
        assert!(build(xml, "", BTreeMap::new()).is_err(), "{xml}");
    }
}
