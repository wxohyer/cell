use super::*;
use crate::FontAtlas;
use crate::declarative::DeclarativeUi;
use math::Rect;

fn ui(xml: &str, css: &str) -> DeclarativeUi {
    DeclarativeUi::new_with_theme(
        xml,
        css,
        &WidgetFactoryRegistry::new(),
        BTreeMap::new(),
        Theme::dark(),
        FontAtlas::default(),
    )
    .unwrap()
}

fn bounds(ui: &DeclarativeUi, id: WidgetId) -> Rect {
    ui.runtime()
        .scene()
        .with_widget(id, |widget| widget.bounds())
        .unwrap()
}

#[test]
fn slot_theme_updates_actual_geometry_and_retains_css_xml_sources() {
    let mut ui = ui(
        "<OverlayPanel id='parent'><Button id='child' slot-height='20' slot-width='token(metric.control-height)'/></OverlayPanel>",
        "Button { slot-width: token(metric.corner-radius); slot-margin: token(metric.spacing); background: token(color.accent); }",
    );
    let child = ui.output().id("child").unwrap();
    let parent = ui.output().id("parent").unwrap();
    ui.runtime_mut().update(Vec2::new(400.0, 300.0));
    assert_eq!(
        bounds(&ui, child).size().x,
        ui.theme().metrics.control_height
    );
    let source = StyleSource::ThemeToken("metric.control-height".into());
    assert_eq!(ui.output().slot_style_source(child, "slot-width"), source);
    assert_eq!(ui.output().style_source(child, "slot-width"), source);
    assert_eq!(ui.output().slot_parent(child), Some(parent));
    assert!(ui.output().style_diagnostics().is_empty());
    let mut theme = ui.theme();
    theme.metrics.control_height = 72.0;
    theme.metrics.spacing = 11.0;
    ui.set_theme(theme).unwrap();
    ui.runtime_mut().update(Vec2::new(400.0, 300.0));
    assert_eq!(bounds(&ui, child).size(), Vec2::new(72.0, 20.0));
    assert_eq!(ui.output().slot_style_source(child, "slot-width"), source);
    ui.runtime()
        .scene()
        .with_widget(parent, |widget| {
            assert_eq!(
                widget
                    .as_any()
                    .downcast_ref::<crate::OverlayPanel>()
                    .unwrap()
                    .slot(child)
                    .unwrap()
                    .item
                    .margin
                    .left,
                11.0
            );
        })
        .unwrap();
}

#[test]
fn invalid_slot_theme_is_atomic_and_repair_clears_diagnostic() {
    let mut ui = ui(
        "<OverlayPanel><Button id='child' slot-min-width='token(metric.corner-radius)' slot-max-width='10' slot-height='20'/></OverlayPanel>",
        "",
    );
    let child = ui.output().id("child").unwrap();
    let parent = ui.output().slot_parent(child).unwrap();
    ui.runtime_mut().update(Vec2::new(300.0, 200.0));
    let old_bounds = bounds(&ui, child);
    let old_theme = ui.theme();
    let mut invalid = old_theme;
    invalid.metrics.corner_radius = 20.0;
    assert!(ui.set_theme(invalid).is_err());
    assert_eq!(
        ui.theme().metrics.corner_radius,
        old_theme.metrics.corner_radius
    );
    assert_eq!(bounds(&ui, child), old_bounds);
    assert!(ui.output().slot_style_diagnostics()[&child].contains("max"));
    ui.runtime()
        .scene()
        .with_widget(parent, |widget| {
            assert_eq!(
                widget
                    .as_any()
                    .downcast_ref::<crate::OverlayPanel>()
                    .unwrap()
                    .slot(child)
                    .unwrap()
                    .item
                    .limits
                    .min
                    .x,
                old_theme.metrics.corner_radius
            );
        })
        .unwrap();
    let mut repaired = old_theme;
    repaired.metrics.corner_radius = 8.0;
    ui.set_theme(repaired).unwrap();
    assert!(ui.output().slot_style_diagnostics().is_empty());
    assert_eq!(
        ui.output().slot_style_source(child, "slot-min-width"),
        StyleSource::ThemeToken("metric.corner-radius".into())
    );
}

#[test]
fn unchanged_slot_does_not_prepare_parent_mutation() {
    let mut output = UiDocument::parse(
        "<AnchorPanel><Button id='child' slot-width='token(metric.control-height)'/></AnchorPanel>",
    )
    .unwrap()
    .build(&StyleSheet::default(), &WidgetFactoryRegistry::new())
    .unwrap();
    let child = output.id("child").unwrap();
    let parent = output.slot_parent(child).unwrap();
    // Use a real scene containing the built root.
    let root = output.take_root();
    let mut wrapper = crate::Panel::new();
    let mut size_box = SizeBox::new();
    size_box.set_child(root);
    wrapper.push(size_box);
    let mut scene = UiScene::with_font(wrapper, FontAtlas::default());
    scene.with_widget_mut_preserving_structure(parent, |widget| widget.mark_clean());
    let patches = output
        .prepare_slot_styles(&scene, &Theme::default())
        .unwrap();
    assert!(patches.is_empty());
    output.apply_slot_styles(&mut scene, patches);
    assert!(
        !scene
            .with_widget(parent, |widget| widget.is_dirty())
            .unwrap()
    );
    let mut changed = Theme::default();
    changed.metrics.control_height += 8.0;
    let patches = output.prepare_slot_styles(&scene, &changed).unwrap();
    assert_eq!(patches.len(), 1);
    output.apply_slot_styles(&mut scene, patches);
    assert!(
        scene
            .with_widget(parent, |widget| widget.invalidation().needs_layout())
            .unwrap()
    );
}

#[test]
fn all_supported_parent_kinds_bind_and_literal_xml_overrides_theme_css() {
    for tag in ["AnchorPanel", "OverlayPanel", "HBox", "VBox"] {
        let xml = format!(
            "<{tag}><Button id='child' slot-width='token(metric.control-height)' slot-height='21'/></{tag}>"
        );
        let mut ui = ui(&xml, "Button { slot-height: token(metric.corner-radius); }");
        let child = ui.output().id("child").unwrap();
        let mut theme = ui.theme();
        theme.metrics.control_height = 80.0;
        ui.set_theme(theme).unwrap();
        ui.runtime_mut().update(Vec2::new(300.0, 200.0));
        assert_eq!(bounds(&ui, child).size(), Vec2::new(80.0, 21.0), "{tag}");
        assert_eq!(
            ui.output().slot_style_source(child, "slot-height"),
            StyleSource::Literal("21".into())
        );
    }
}

#[test]
fn parent_slot_tokens_do_not_require_custom_visual_style_adapter() {
    let mut registry = WidgetFactoryRegistry::new();
    registry
        .register("Custom", |_, _| Ok(Box::new(Button::new("custom"))))
        .unwrap();
    let mut ui = DeclarativeUi::new_with_theme(
        "<OverlayPanel><Custom id='child'/></OverlayPanel>",
        "Custom { slot-width: token(metric.control-height); slot-height: 24; }",
        &registry,
        BTreeMap::new(),
        Theme::dark(),
        FontAtlas::default(),
    )
    .unwrap();
    let child = ui.output().id("child").unwrap();
    let mut theme = ui.theme();
    theme.metrics.control_height = 60.0;
    ui.set_theme(theme).unwrap();
    ui.runtime_mut().update(Vec2::new(300.0, 200.0));
    assert_eq!(bounds(&ui, child).size(), Vec2::new(60.0, 24.0));
    assert!(ui.output().style_diagnostics().is_empty());
}
