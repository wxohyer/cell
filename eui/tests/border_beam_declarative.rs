#![cfg(feature = "border-beam")]
//! BorderBeam 纯作者与真实声明式构建的独立回归。
use eui::*;

fn validate_and_build(xml: &str, css: &str, valid: bool) {
    let document = UiDocument::parse(xml).unwrap();
    let stylesheet = StyleSheet::parse(css).unwrap();
    let registry = WidgetFactoryRegistry::new();
    assert_eq!(
        document.validate_authoring(&stylesheet, &registry).is_ok(),
        valid,
        "author: {xml}"
    );
    assert_eq!(
        document.build(&stylesheet, &registry).is_ok(),
        valid,
        "build: {xml}"
    );
}

#[test]
fn author_and_build_reject_the_same_invalid_parameters_and_child_cardinality() {
    for attributes in [
        "count=\"0\"",
        "count=\"17\"",
        "duration=\"NaN\"",
        "size=\"4097\"",
        "line-width=\"-1\"",
        "border-radius=\"-1\"",
        "outset=\"inf\"",
        "color=\"#１２３４５６\"",
        "color-gradient=\"0:#1677ff,101:#ffffff\"",
        "color=\"#1677ff\" color-gradient=\"0:#1677ff,100:#ffffff\"",
        "hover-only=\"perhaps\"",
        "on-click=\"bad\"",
        "bind-value=\"bad\"",
    ] {
        validate_and_build(
            &format!("<BorderBeam {attributes}><Label text=\"child\"/></BorderBeam>"),
            "",
            false,
        );
    }
    validate_and_build("<BorderBeam/>", "", false);
    validate_and_build("<BorderBeam><Label/><Label/></BorderBeam>", "", false);
}

#[test]
fn square_size_is_consumed_as_beam_config_instead_of_layout_size() {
    for (xml, css) in [
        (
            "<BorderBeam id=\"beam\" size=\"120px\" count=\"2\"><Label text=\"child\"/></BorderBeam>",
            "",
        ),
        (
            "<BorderBeam id=\"beam\"><Label text=\"child\"/></BorderBeam>",
            "BorderBeam { size: 120px; count: 2; }",
        ),
    ] {
        validate_and_build(xml, css, true);
        let mut output = UiDocument::parse(xml)
            .unwrap()
            .build(
                &StyleSheet::parse(css).unwrap(),
                &WidgetFactoryRegistry::new(),
            )
            .unwrap();
        let id = output.id("beam").unwrap();
        let scene = UiScene::from_boxed(output.take_root());
        scene
            .with_widget(id, |w| {
                let beam = w.as_any().downcast_ref::<BorderBeam>().unwrap();
                assert_eq!(beam.config().size, 120.);
                assert_eq!(beam.config().count, 2);
            })
            .unwrap();
    }
}

#[test]
fn host_configuration_survives_theme_refresh_without_declarative_overrides() {
    let mut ui = DeclarativeUi::new_with_theme(
        "<BorderBeam id=\"beam\"><Checkbox text=\"child\"/></BorderBeam>",
        "",
        &WidgetFactoryRegistry::new(),
        Default::default(),
        Theme::dark(),
        FontAtlas::default(),
    )
    .unwrap();
    let id = ui.output().id("beam").unwrap();
    ui.runtime_mut().scene_mut().with_widget_mut(id, |w| {
        let beam = w.as_any_mut().downcast_mut::<BorderBeam>().unwrap();
        let mut config = beam.config().clone();
        config.count = 3;
        config.enabled = false;
        beam.set_config(config).unwrap();
    });
    ui.set_theme(Theme::light()).unwrap();
    ui.runtime()
        .scene()
        .with_widget(id, |w| {
            let beam = w.as_any().downcast_ref::<BorderBeam>().unwrap();
            assert_eq!(beam.config().count, 3);
            assert!(!beam.config().enabled);
        })
        .unwrap();
}

#[test]
fn published_xml_example_is_valid_authoring_and_builds() {
    validate_and_build(
        r##"<BorderBeam id="featured" count="2" duration="6" size="100"
        line-width="1" outset="0" border-radius="8"
        color-gradient="0:#1677ff,52:#36cfc9,100:#95de64">
      <Frame id="example-frame" background="#18222e" border-color="#425166" border-width="1" corner-radius="8" padding="16">
        <Button text="打开项目"/>
      </Frame>
    </BorderBeam>"##,
        "",
        true,
    );
}

#[cfg(feature = "all-widgets")]
#[test]
fn builtin_registry_count_matches_published_catalog() {
    let registry = WidgetFactoryRegistry::new();
    assert_eq!(registry.descriptors().len(), 62);
    assert!(registry.descriptor("BorderBeam").is_some());
}

#[test]
fn published_frame_corner_radius_reaches_the_real_frame() {
    let mut output = UiDocument::parse(r#"<BorderBeam><Frame id="frame" corner-radius="8"><Button text="打开项目"/></Frame></BorderBeam>"#).unwrap().build(&StyleSheet::parse("").unwrap(), &WidgetFactoryRegistry::new()).unwrap();
    let frame = output.id("frame").unwrap();
    let scene = UiScene::from_boxed(output.take_root());
    scene
        .with_widget(frame, |w| {
            assert_eq!(
                w.as_any()
                    .downcast_ref::<FrameContainer>()
                    .unwrap()
                    .frame()
                    .rounding(),
                math::CornerRadii::same(8.)
            );
        })
        .unwrap();
}
