#![cfg(feature = "math-formula")]
use eui::declarative::{StyleSheet, UiDocument, WidgetFactoryRegistry};
use eui::*;
use math::Vec2;
use std::collections::BTreeMap;

fn build(xml: &str, css: &str, model: BTreeMap<String, UiValue>) -> DeclarativeUi {
    DeclarativeUi::new_with_theme(
        xml,
        css,
        &WidgetFactoryRegistry::new(),
        model,
        Theme::default(),
        FontAtlas::with_manager(FontManager::new()),
    )
    .unwrap()
}
fn inspect<R>(ui: &DeclarativeUi, action: impl FnOnce(&MathFormula) -> R) -> R {
    let id = ui.output().id("f").unwrap();
    ui.runtime()
        .scene()
        .with_widget(id, |widget| {
            action(widget.as_any().downcast_ref::<MathFormula>().unwrap())
        })
        .unwrap()
}
#[test]
fn xml_entities_and_formula_styles_reach_the_builtin() {
    let mut ui = build(
        r#"<MathFormula id="f" math-style="text" font-size="24" formula-align="center" semantics-label="分段函数" text="\begin{cases}x^2&amp;x\geq0\\-x&amp;x&lt;0\end{cases}"/>"#,
        "",
        BTreeMap::new(),
    );
    ui.runtime_mut().render(Vec2::new(600.0, 300.0));
    inspect(&ui, |formula| {
        assert_eq!(formula.math_style(), MathStyle::Text);
        assert_eq!(formula.style().font_size, 24.0);
        assert_eq!(formula.style().align, MathFormulaAlign::Center);
        assert!(formula.text().unwrap().contains("&x<0"));
        assert_eq!(formula.status(), MathFormulaStatus::Ready);
        assert_eq!(formula.semantics().label.as_deref(), Some("分段函数"));
    });
}
#[test]
fn dynamic_invalid_wrong_type_and_oversize_values_clear_geometry_then_recover() {
    let mut ui = build(
        r#"<MathFormula id="f" bind="source"/>"#,
        "",
        BTreeMap::from([("source".into(), UiValue::Text("x^2".into()))]),
    );
    ui.apply_bindings();
    ui.runtime_mut().render(Vec2::new(600.0, 300.0));
    assert_eq!(inspect(&ui, MathFormula::status), MathFormulaStatus::Ready);
    assert!(!ui.apply_bindings());
    for value in [
        UiValue::Text(r"\frac{".into()),
        UiValue::Number(2.0),
        UiValue::Text("x".repeat(8193)),
    ] {
        ui.view_model_mut().insert("source".into(), value);
        assert!(ui.apply_bindings());
        assert_eq!(inspect(&ui, MathFormula::status), MathFormulaStatus::Error);
        assert!(inspect(&ui, MathFormula::formula_metrics).is_none());
        assert!(!ui.apply_bindings());
    }
    ui.view_model_mut()
        .insert("source".into(), UiValue::Text(r"\sqrt{x}".into()));
    assert!(ui.apply_bindings());
    ui.runtime_mut().render(Vec2::new(600.0, 300.0));
    assert_eq!(inspect(&ui, MathFormula::status), MathFormulaStatus::Ready);
}
#[test]
fn author_validation_is_pure_and_rejects_invalid_source_and_constraints() {
    let registry = WidgetFactoryRegistry::new();
    let styles = StyleSheet::default();
    let valid = UiDocument::parse(r#"<MathFormula text="x=\frac12"/>"#).unwrap();
    assert!(valid.validate_authoring(&styles, &registry).is_ok());
    for xml in [
        r#"<MathFormula text="\frac{"/>"#,
        r#"<MathFormula font-size="7"/>"#,
        r#"<MathFormula math-style="inline"/>"#,
        r#"<MathFormula formula-align="left"/>"#,
        r#"<MathFormula><Text>child</Text></MathFormula>"#,
    ] {
        let document = UiDocument::parse(xml).unwrap();
        assert!(
            document.validate_authoring(&styles, &registry).is_err(),
            "{xml}"
        );
    }
}
#[test]
fn theme_updates_inherited_fields_and_keeps_xml_literal_overrides() {
    let mut ui = build(
        r#"<MathFormula id="f" font-size="24" text="x^2"/>"#,
        "MathFormula { color: token(color.text); }",
        BTreeMap::new(),
    );
    ui.set_theme(Theme::light()).unwrap();
    inspect(&ui, |formula| {
        assert_eq!(formula.style().font_size, 24.0);
        assert_eq!(formula.style().color, Theme::light().palette.text);
    });
}
