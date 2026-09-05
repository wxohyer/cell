use eui::declarative::{StyleSource, WidgetFactoryRegistry};
use eui::*;
use math::{Color32, Vec2};
use std::collections::BTreeMap;

#[test]
fn theme_tokens_update_in_place_and_xml_literals_keep_precedence() {
    let mut ui = DeclarativeUi::new_with_theme(
        r##"<VBox><Label id="token">Token</Label><Label id="literal" color="#123456">Literal</Label><TextInput id="input" text="unsaved"/></VBox>"##,
        "Label { color: token(color.text); font-size: token(typography.text-size); } TextInput { color: token(color.text); }",
        &WidgetFactoryRegistry::new(), BTreeMap::new(), Theme::default(), FontAtlas::default(),
    ).unwrap();
    let token = ui.output().id("token").unwrap();
    let literal = ui.output().id("literal").unwrap();
    let input = ui.output().id("input").unwrap();
    assert_eq!(
        ui.output().style_source(token, "color"),
        StyleSource::ThemeToken("color.text".into())
    );
    assert_eq!(
        ui.output().style_source(literal, "color"),
        StyleSource::Literal("#123456".into())
    );
    assert_eq!(
        ui.output().style_source(token, "padding"),
        StyleSource::Inherited
    );
    ui.runtime_mut().focus_widget(input);
    ui.runtime_mut().update(Vec2::new(500.0, 250.0));
    for mut theme in [Theme::light(), Theme::default(), Theme::light()] {
        theme.typography.text.font_size = 22.0;
        ui.set_theme(theme).unwrap();
        ui.runtime()
            .scene()
            .with_widget(token, |widget| {
                let label = widget.as_any().downcast_ref::<Label>().unwrap();
                assert_eq!(label.style().text_color, theme.palette.text);
                assert_eq!(label.style().font_size, 22.0);
            })
            .unwrap();
        ui.runtime()
            .scene()
            .with_widget(literal, |widget| {
                assert_eq!(
                    widget
                        .as_any()
                        .downcast_ref::<Label>()
                        .unwrap()
                        .style()
                        .text_color,
                    Color32::from_rgb(0x12, 0x34, 0x56)
                );
            })
            .unwrap();
        ui.runtime()
            .scene()
            .with_widget(input, |widget| {
                let input = widget.as_any().downcast_ref::<TextInput>().unwrap();
                assert_eq!(input.text(), "unsaved");
                assert_eq!(input.style().text_color, theme.palette.text);
            })
            .unwrap();
        assert_eq!(ui.runtime().scene().focused_widget(), Some(input));
    }
}

#[test]
fn inactive_content_and_size_only_overrides_inherit_theme_without_rebuilding() {
    let xml = r#"<VBox><Label id="size" font-size="26">Size</Label><TabView selected-key="one"><Tab key="one" title="One"><Label>Active</Label></Tab><Tab key="two" title="Two"><TextInput id="inactive" text="draft" color="token(color.text)"/></Tab></TabView><Collapse><CollapseItem key="closed" label="Closed"><Label id="closed" color="token(color.text)">Hidden</Label></CollapseItem></Collapse></VBox>"#;
    let mut ui = DeclarativeUi::new_with_theme(
        xml,
        "",
        &WidgetFactoryRegistry::new(),
        BTreeMap::new(),
        Theme::light(),
        FontAtlas::default(),
    )
    .unwrap();
    let size = ui.output().id("size").unwrap();
    let inactive = ui.output().id("inactive").unwrap();
    let closed = ui.output().id("closed").unwrap();
    for theme in [Theme::light(), Theme::default(), Theme::light()] {
        ui.set_theme(theme).unwrap();
        for id in [size, closed] {
            ui.runtime()
                .scene()
                .with_widget(id, |widget| {
                    let label = widget.as_any().downcast_ref::<Label>().unwrap();
                    assert_eq!(label.style().text_color, theme.palette.text);
                    if id == size {
                        assert_eq!(label.style().font_size, 26.0);
                    }
                })
                .expect("inactive widget remains addressable");
        }
        ui.runtime()
            .scene()
            .with_widget(inactive, |widget| {
                let input = widget.as_any().downcast_ref::<TextInput>().unwrap();
                assert_eq!(input.text(), "draft");
                assert_eq!(input.style().text_color, theme.palette.text);
            })
            .unwrap();
    }
    let owned = ui
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(size, |widget| {
            let label = widget.as_any_mut().downcast_mut::<Label>().unwrap();
            label.style_mut().font_size = 31.0;
            label.style().clone()
        })
        .unwrap();
    ui.set_theme(Theme::default()).unwrap();
    ui.runtime()
        .scene()
        .with_widget(size, |widget| {
            assert_eq!(
                widget.as_any().downcast_ref::<Label>().unwrap().style(),
                &owned
            )
        })
        .unwrap();
}

#[test]
fn custom_adapter_validates_before_any_widget_or_theme_changes() {
    use eui::declarative::{PreparedWidgetStyle, WidgetStyleAdapter};
    use std::{cell::Cell, rc::Rc};
    let factory_calls = Rc::new(Cell::new(0));
    let counter = factory_calls.clone();
    let mut registry = WidgetFactoryRegistry::new();
    let mut descriptor = WidgetDescriptor::custom("Custom");
    descriptor.style_properties = vec!["color".into()];
    registry
        .register_descriptor(descriptor, move |_, _| {
            counter.set(counter.get() + 1);
            Ok(Box::new(Label::new("Custom")))
        })
        .unwrap();
    let xml = r#"<VBox><Label id="normal" color="token(color.text)"/><Custom id="custom" color="token(color.text)"/></VBox>"#;
    let document = UiDocument::parse(xml).unwrap();
    let error = document
        .build(&StyleSheet::parse("").unwrap(), &registry)
        .err()
        .expect("missing adapter must fail at construction");
    assert!(error.to_string().contains("dynamic style adapter"));
    let allow = Rc::new(Cell::new(false));
    let flag = allow.clone();
    registry
        .register_style_adapter(
            "Custom",
            WidgetStyleAdapter::new(move |_, _, theme| {
                if theme.palette.text == Theme::light().palette.text && !flag.get() {
                    return Err(DeclarativeError::Build {
                        tag: "Custom".into(),
                        message: "theme rejected by custom style validator".into(),
                    });
                }
                let color = theme.palette.text;
                Ok(PreparedWidgetStyle::new(move |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<Label>()
                        .unwrap()
                        .style_mut()
                        .text_color = color
                }))
            }),
        )
        .unwrap();
    let mut ui = DeclarativeUi::new_with_theme(
        xml,
        "",
        &registry,
        BTreeMap::new(),
        Theme::default(),
        FontAtlas::default(),
    )
    .unwrap();
    assert_eq!(factory_calls.get(), 1);
    assert!(ui.set_theme(Theme::light()).is_err());
    assert_eq!(ui.theme().palette.text, Theme::default().palette.text);
    for name in ["normal", "custom"] {
        ui.runtime()
            .scene()
            .with_widget(ui.output().id(name).unwrap(), |widget| {
                assert_eq!(
                    widget
                        .as_any()
                        .downcast_ref::<Label>()
                        .unwrap()
                        .style()
                        .text_color,
                    Theme::default().palette.text
                );
            })
            .unwrap();
    }
    allow.set(true);
    ui.set_theme(Theme::light()).unwrap();
    assert_eq!(
        factory_calls.get(),
        1,
        "theme updates must not invoke factories"
    );
    let mut invalid = Theme::default();
    invalid.typography.text.font_size = f32::NAN;
    assert!(ui.set_theme(invalid).is_err());
    assert_eq!(ui.theme().palette.text, Theme::light().palette.text);
}

#[test]
fn unsupported_dynamic_fields_are_diagnosed_during_construction() {
    assert!(
        UiDocument::parse(r#"<Label font-size="token(color.text)"/>"#)
            .unwrap()
            .build(&StyleSheet::default(), &WidgetFactoryRegistry::new())
            .is_err()
    );
    let output = UiDocument::parse("<VBox/>")
        .unwrap()
        .build(
            &StyleSheet::parse("VBox { background: token(color.surface); }").unwrap(),
            &WidgetFactoryRegistry::new(),
        )
        .unwrap();
    assert_eq!(output.style_diagnostics().len(), 1);
}

#[test]
fn color_tokens_only_repaint_while_metric_tokens_relayout() {
    let mut ui = DeclarativeUi::new_with_theme(r#"<VBox><Label id="label" color="token(color.text)" font-size="token(typography.text-size)"/><TextInput id="input" color="token(color.text)"/><Button id="button" font-size="16"/><AutoComplete id="auto" color="token(color.text)"/></VBox>"#, "", &WidgetFactoryRegistry::new(), BTreeMap::new(), Theme::default(), FontAtlas::default()).unwrap();
    ui.runtime_mut().update(Vec2::new(500.0, 300.0));
    ui.set_theme(Theme::light()).unwrap();
    for name in ["label", "input", "button", "auto"] {
        ui.runtime()
            .scene()
            .with_widget(ui.output().id(name).unwrap(), |widget| {
                assert_eq!(widget.invalidation(), WidgetInvalidation::Paint, "{name}");
            })
            .unwrap();
    }
    ui.runtime()
        .scene()
        .with_widget(ui.output().id("button").unwrap(), |widget| {
            assert_eq!(
                widget
                    .as_any()
                    .downcast_ref::<Button>()
                    .unwrap()
                    .style()
                    .hover,
                ButtonStyle::from_theme(&Theme::light()).hover
            );
        })
        .unwrap();
    ui.runtime()
        .scene()
        .with_widget(ui.output().id("auto").unwrap(), |widget| {
            widget.visit_all_children(&mut |child| {
                if let Some(input) = child.as_any().downcast_ref::<TextInput>() {
                    assert_eq!(input.style().text_color, Theme::light().palette.text);
                }
            });
        })
        .unwrap();
    ui.runtime_mut().update(Vec2::new(500.0, 300.0));
    let mut theme = Theme::light();
    theme.typography.text.font_size = 21.0;
    ui.set_theme(theme).unwrap();
    ui.runtime()
        .scene()
        .with_widget(ui.output().id("label").unwrap(), |widget| {
            assert_eq!(widget.invalidation(), WidgetInvalidation::Layout)
        })
        .unwrap();
}

#[test]
fn svg_icon_draw_uses_current_token_color() {
    let mut ui = DeclarativeUi::new_with_theme(r#"<Icon id="icon" size="24" color="token(color.text)" svg-path="M 2 2 L 22 2 L 22 22 Z"/>"#, "", &WidgetFactoryRegistry::new(), BTreeMap::new(), Theme::default(), FontAtlas::default()).unwrap();
    for theme in [Theme::light(), Theme::default()] {
        ui.set_theme(theme).unwrap();
        let frame = ui.runtime_mut().update(Vec2::new(100.0, 100.0));
        assert!(
            frame
                .mesh
                .vertices
                .iter()
                .any(|vertex| vertex.color == theme.palette.text),
            "rendered SVG must use updated color"
        );
    }
}

#[test]
fn taking_style_mut_owns_the_style_even_without_changing_its_value() {
    let mut ui = DeclarativeUi::new_with_theme(
        r#"<Label id="label" color="token(color.text)"/>"#,
        "",
        &WidgetFactoryRegistry::new(),
        BTreeMap::new(),
        Theme::default(),
        FontAtlas::default(),
    )
    .unwrap();
    let id = ui.output().id("label").unwrap();
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut(id, |widget| {
            let _owned = widget
                .as_any_mut()
                .downcast_mut::<Label>()
                .unwrap()
                .style_mut();
        })
        .unwrap();
    ui.set_theme(Theme::light()).unwrap();
    ui.runtime()
        .scene()
        .with_widget(id, |widget| {
            assert_eq!(
                widget
                    .as_any()
                    .downcast_ref::<Label>()
                    .unwrap()
                    .style()
                    .text_color,
                Theme::default().palette.text
            )
        })
        .unwrap();
}
