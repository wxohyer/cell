//! 每次独立 Cargo invocation 验证当前编译的注册表、作者校验与构建能力。
use eui::{StyleSheet, UiDocument, WidgetFactoryRegistry};

#[test]
fn optional_widget_tags_follow_the_actual_cargo_feature_set() {
    let registry = WidgetFactoryRegistry::new();
    let stylesheet = StyleSheet::parse("").unwrap();
    for (feature, enabled, xml) in [
        (
            "border-beam",
            cfg!(feature = "border-beam"),
            "<BorderBeam><Label text=\"child\"/></BorderBeam>",
        ),
        (
            "color-picker",
            cfg!(feature = "color-picker"),
            "<ColorPicker/>",
        ),
        (
            "date-picker",
            cfg!(feature = "date-picker"),
            "<DatePicker/>",
        ),
        (
            "time-picker",
            cfg!(feature = "time-picker"),
            "<TimePicker/>",
        ),
        (
            "math-formula",
            cfg!(feature = "math-formula"),
            "<MathFormula text=\"x^2\"/>",
        ),
        ("inspector", cfg!(feature = "inspector"), "<Inspector/>"),
        (
            "floating-window",
            cfg!(feature = "floating-window"),
            "<Window><Label text=\"child\"/></Window>",
        ),
        (
            "retainer",
            cfg!(feature = "retainer"),
            "<Retainer><Label text=\"child\"/></Retainer>",
        ),
    ] {
        let document = UiDocument::parse(xml).unwrap();
        let tag = xml
            .split(['<', '>', ' ', '/'])
            .find(|part| !part.is_empty())
            .unwrap();
        assert_eq!(
            registry.descriptor(tag).is_some(),
            enabled,
            "{feature}: registry"
        );
        let author = document.validate_authoring(&stylesheet, &registry);
        let built = document.build(&stylesheet, &registry);
        if enabled {
            assert!(author.is_ok(), "{feature}: {author:?}");
            assert!(
                built.is_ok(),
                "{feature}: runtime build rejected enabled tag"
            );
        } else {
            let author_error = author.unwrap_err().to_string();
            let build_error = built
                .err()
                .expect("disabled tag must fail real build")
                .to_string();
            for message in [author_error, build_error] {
                assert!(
                    message.contains(tag),
                    "disabled error must identify {tag}: {message}"
                );
                assert!(
                    message.contains(feature),
                    "disabled error must name enabling feature {feature}: {message}"
                );
            }
        }
    }
}

#[test]
fn minimal_controls_remain_available_without_optional_widgets() {
    let registry = WidgetFactoryRegistry::new();
    let document = UiDocument::parse(
        "<VBox><Button text=\"Go\"/><TextInput value=\"kept\"/><Checkbox text=\"check\"/></VBox>",
    )
    .unwrap();
    let stylesheet = StyleSheet::parse("").unwrap();
    document.validate_authoring(&stylesheet, &registry).unwrap();
    assert!(document.build(&stylesheet, &registry).is_ok());
}
