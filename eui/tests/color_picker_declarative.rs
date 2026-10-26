#![cfg(feature = "color-picker")]
use eui::*;
use std::collections::BTreeMap;

fn build(xml: &str, css: &str) -> Result<DeclarativeUi, DeclarativeError> {
    DeclarativeUi::new_with_theme(
        xml,
        css,
        &WidgetFactoryRegistry::new(),
        BTreeMap::new(),
        Theme::dark(),
        FontAtlas::default(),
    )
}

#[test]
fn invalid_color_picker_declarations_fail_before_mounting() {
    for property in [
        "mode=\"invalid\"",
        "size=\"huge\"",
        "trigger=\"keypress\"",
        "placement=\"sideways\"",
        "format=\"cmyk\"",
        "value=\"wat\"",
        "arrow=\"perhaps\"",
        "disabled-format=\"perhaps\"",
        "presets=\"#ff0000,invalid\"",
        "value=\"linear-gradient(90deg, #ff0000 0%)\"",
        "value=\"linear-gradient(NaNdeg, #ff0000 0%, #0000ff 100%)\"",
        "preset-groups='{}'",
        "preset-groups='[{\"label\":42,\"colors\":[]}]'",
        "preset-groups='[{\"label\":\"x\",\"colors\":[\"invalid\"]}]'",
        "presets=\"#ff0000\" preset-groups='[]'",
    ] {
        let xml = format!("<ColorPicker {property}/>");
        assert!(
            build(&xml, "").is_err(),
            "accepted invalid declaration: {xml}"
        );
    }
    assert!(build("<ColorPicker><Text text=\"child\"/></ColorPicker>", "").is_err());
}

#[test]
fn preset_resource_limits_reject_oversized_authoring() {
    let many_colors = vec!["#ff0000"; 257].join(",");
    let xml = format!("<ColorPicker presets=\"{many_colors}\"/>");
    assert!(build(&xml, "").is_err());
    let long_text = "x".repeat(16385);
    let xml = format!("<ColorPicker preset-groups='{long_text}'/>");
    assert!(build(&xml, "").is_err());
    let groups = serde_json::Value::Array(
        (0..17)
            .map(|_| serde_json::json!({"label":"x", "colors":[]}))
            .collect(),
    )
    .to_string();
    let xml = format!("<ColorPicker preset-groups='{groups}'/>");
    assert!(build(&xml, "").is_err());
}

#[test]
fn disabled_alpha_empty_bound_model_does_not_resurrect_single_or_gradient() {
    for initial in [
        "#12345680",
        "linear-gradient(90deg, #FF000080 0%, #0000FF40 100%)",
    ] {
        let mut ui = DeclarativeUi::new_with_theme(
            "<ColorPicker id=\"picker\" mode=\"both\" disabled-alpha=\"true\" bind=\"color\"/>",
            "",
            &WidgetFactoryRegistry::new(),
            BTreeMap::from([("color".into(), UiValue::Text(initial.into()))]),
            Theme::dark(),
            FontAtlas::default(),
        )
        .unwrap();
        let id = ui.output().id("picker").unwrap();
        ui.runtime_mut().update(math::Vec2::new(600., 600.));
        ui.view_model_mut()
            .insert("color".into(), UiValue::Text(String::new()));
        ui.apply_bindings();
        ui.runtime_mut().update(math::Vec2::new(600., 600.));
        assert_eq!(
            ui.view_model().get("color"),
            Some(&UiValue::Text(String::new()))
        );
        assert_eq!(
            ui.runtime()
                .scene()
                .with_widget(id, |w| {
                    let picker = w.as_any().downcast_ref::<ColorPicker>().unwrap();
                    (picker.picker_value().cloned(), picker.css_value())
                })
                .unwrap(),
            (None, String::new())
        );
    }
}
