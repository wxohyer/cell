use crate::widgets::widget::BoundedSemanticsWidget;
use super::super::*;

fn build(source: &str) -> Result<BuildOutput, DeclarativeError> {
    UiDocument::parse(source)?.build(&StyleSheet::default(), &WidgetFactoryRegistry::new())
}

#[test]
fn switch_xml_literal_text_precedes_css_survives_theme_and_reset_restores_css() {
    let literal = "  token(no.such.token)  ";
    let registry = WidgetFactoryRegistry::new();
    let document = UiDocument::parse(&format!(r#"<Switch id="entry" checked-text="{literal}" unchecked-text="{literal}" semantics-label="{literal}"/>"#)).unwrap();
    let sheet = StyleSheet::parse("Switch { checked-text: CSS on; unchecked-text: CSS off; semantics-label: CSS name; on-color: token(color.accent); }").unwrap();
    registry.validate_author_properties(&document.root).unwrap();
    registry
        .validate_author_style(&document.root, &sheet.resolve(&document.root).unwrap())
        .unwrap();
    document.validate_authoring(&sheet, &registry).unwrap();
    let descriptor = registry.descriptor("Switch").unwrap();
    let (resolved, _, _) = super::super::layout_validation::resolve_layout(
        &document.root,
        &sheet,
        &Theme::default(),
        Some(&descriptor),
    )
    .unwrap();
    for field in ["checked-text", "unchecked-text", "semantics-label"] {
        assert_eq!(resolved.attribute(field), Some(literal));
    }
    let mut output = document.build(&sheet, &registry).unwrap();
    let id = output.id("entry").unwrap();
    for field in ["checked-text", "unchecked-text", "semantics-label"] {
        assert_eq!(
            output.style_source(id, field),
            StyleSource::Literal(literal.into())
        );
    }
    let mut scene = UiScene::from_boxed(output.take_root());
    for theme in [Theme::light(), Theme::dark()] {
        let patches = output.prepare_theme_styles(&scene, &theme).unwrap();
        scene.set_theme(theme).unwrap();
        output.apply_theme_styles(&mut scene, patches);
        scene
            .with_widget(id, |widget| {
                let control = widget.as_any().downcast_ref::<Switch>().unwrap();
                assert_eq!(control.checked_text(), literal);
                assert_eq!(control.unchecked_text(), literal);
                assert_eq!(control.semantics_label(), Some(literal));
                assert_eq!(control.style().background_on, theme.palette.accent);
            })
            .unwrap();
    }
    // 作者重置只删除指定 XML 覆盖，恢复原 CSS 来源。
    for (field, expected) in [
        ("checked-text", "CSS on"),
        ("unchecked-text", "CSS off"),
        ("semantics-label", "CSS name"),
    ] {
        let mut reset = document.clone();
        reset.root.attributes.remove(field);
        reset.validate_authoring(&sheet, &registry).unwrap();
        let mut output = reset.build(&sheet, &registry).unwrap();
        let root = output.take_root();
        let control = root.as_any().downcast_ref::<Switch>().unwrap();
        let value = match field {
            "checked-text" => control.checked_text(),
            "unchecked-text" => control.unchecked_text(),
            "semantics-label" => control.semantics_label().unwrap(),
            _ => unreachable!(),
        };
        assert_eq!(value, expected);
        assert_eq!(document.root.attribute(field), Some(literal));
    }
    // 先检查长度预算再裁剪空白，不能把超预算的全空白 XML 值当成合法空值。
    for field in ["checked-text", "unchecked-text", "semantics-label"] {
        let invalid =
            UiDocument::parse(&format!("<Switch {field}=\"{}\"/>", " ".repeat(1025))).unwrap();
        assert!(invalid.build(&StyleSheet::default(), &registry).is_err());
        assert!(
            invalid
                .validate_authoring(&StyleSheet::default(), &registry)
                .is_err()
        );
    }
}

#[test]
fn switch_xml_and_css_share_bounded_content_size_and_interaction_parameters() {
    let registry = WidgetFactoryRegistry::new();
    for css in [false, true] {
        let xml = if css {
            r#"<Switch id="entry" class="state" checked="true"/>"#
        } else {
            r#"<Switch id="entry" checked="true" size="small" loading="true" read-only="true" checked-text="  开启  " unchecked-text="关闭" checked-icon="cell/actions/save" unchecked-icon="none" semantics-label="通知开关" font-size="11" content-margin="4" content-gap="3" icon-size="10" disabled-opacity="0.4"/>"#
        };
        let sheet = if css {
            StyleSheet::parse(".state { size: small; loading: true; read-only: true; checked-text:   开启  ; unchecked-text: 关闭; checked-icon: cell/actions/save; unchecked-icon: none; semantics-label: 通知开关; font-size: 11; content-margin: 4; content-gap: 3; icon-size: 10; disabled-opacity: 0.4; }").unwrap()
        } else {
            StyleSheet::default()
        };
        let document = UiDocument::parse(xml).unwrap();
        registry.validate_author_properties(&document.root).unwrap();
        let resolved = sheet.resolve(&document.root).unwrap();
        registry
            .validate_author_style(&document.root, &resolved)
            .unwrap();
        let mut output = document.build(&sheet, &registry).unwrap();
        let root = output.take_root();
        let control = root.as_any().downcast_ref::<Switch>().unwrap();
        assert_eq!(control.size(), crate::SwitchSize::Small);
        assert_eq!(control.style().size, Vec2::new(28., 16.));
        assert_eq!(control.style().knob_size, 12.);
        assert_eq!(control.style().content_font_size, 11.);
        assert_eq!(control.style().content_margin, 4.);
        assert_eq!(control.style().content_gap, 3.);
        assert_eq!(control.style().icon_size, 10.);
        assert_eq!(control.style().disabled_opacity, 0.4);
        assert!(control.checked() && control.is_enabled());
        assert!(control.is_loading() && control.is_read_only());
        assert_eq!(control.checked_text().trim(), "开启");
        if !css {
            assert_eq!(control.checked_text(), "  开启  ");
        }
        assert_eq!(control.unchecked_text(), "关闭");
        assert!(control.checked_icon().is_some());
        assert!(control.unchecked_icon().is_none());
        assert_eq!(control.semantics().label.as_deref(), Some("通知开关"));
    }
}

#[test]
fn switch_pure_and_runtime_parsers_reject_the_same_invalid_xml_and_css() {
    let registry = WidgetFactoryRegistry::new();
    for (name, value) in [
        ("size", "large"),
        ("size", "44 22"),
        ("loading", "1"),
        ("read-only", "TRUE"),
        ("checked-icon", "bad key"),
        ("unchecked-icon", "bad key"),
        ("knob-size", "-1"),
        ("content-margin", "-1"),
        ("icon-size", "NaN"),
        ("content-gap", "-1"),
        ("font-size", "0"),
        ("disabled-opacity", "1.1"),
        ("focus-ring-width", "-1"),
        ("focus-ring-gap", "-1"),
    ] {
        let xml = format!("<Switch {name}=\"{value}\"/>");
        assert!(build(&xml).is_err(), "runtime accepted {xml}");
        let doc = UiDocument::parse(&xml).unwrap();
        assert!(
            registry
                .validate_author_properties(&doc.root)
                .and_then(|_| registry.validate_author_style(&doc.root, &ResolvedStyle::default()))
                .is_err(),
            "author accepted {xml}"
        );
        let sheet = StyleSheet::parse(&format!("Switch {{ {name}: {value}; }}")).unwrap();
        let doc = UiDocument::parse("<Switch/>").unwrap();
        assert!(
            doc.build(&sheet, &registry).is_err(),
            "runtime accepted CSS {name}: {value}"
        );
        assert!(
            registry
                .validate_author_style(&doc.root, &sheet.resolve(&doc.root).unwrap())
                .is_err(),
            "author accepted CSS {name}: {value}"
        );
    }
    for name in ["checked-text", "unchecked-text", "semantics-label"] {
        let value = "中".repeat(342);
        assert!(build(&format!("<Switch {name}=\"{value}\"/>")).is_err());
        let doc = UiDocument::parse("<Switch/>").unwrap();
        let sheet = StyleSheet::parse(&format!("Switch {{ {name}: {value}; }}")).unwrap();
        assert!(
            registry
                .validate_author_style(&doc.root, &sheet.resolve(&doc.root).unwrap())
                .is_err()
        );
    }
    for value in ["medium", "default", "small"] {
        assert!(build(&format!("<Switch size=\"{value}\"/>")).is_ok());
    }
}

#[test]
fn switch_explicit_rust_style_before_first_theme_preparation_is_preserved() {
    let mut output = build(r#"<Switch id="entry"/>"#).unwrap();
    let id = output.id("entry").unwrap();
    let mut root = output.take_root();
    let control = root.as_any_mut().downcast_mut::<Switch>().unwrap();
    control.set_size(crate::SwitchSize::Small);
    let style = control.style_mut();
    style.size = Vec2::new(57., 25.);
    style.knob_size = 13.;
    style.background_on = Color32::from_rgb(19, 47, 83);
    let before = *style;
    let mut scene = UiScene::from_boxed(root);
    for theme in [Theme::light(), Theme::dark()] {
        let patches = output.prepare_theme_styles(&scene, &theme).unwrap();
        scene.set_theme(theme).unwrap();
        output.apply_theme_styles(&mut scene, patches);
        scene
            .with_widget(id, |widget| {
                let control = widget.as_any().downcast_ref::<Switch>().unwrap();
                assert_eq!(control.size(), crate::SwitchSize::Small);
                assert_eq!(control.style(), &before);
            })
            .unwrap();
    }
}

#[test]
fn switch_undeclared_runtime_configuration_survives_theme_and_css_reset_restores_defaults() {
    let mut output = build(r#"<Switch id="entry"/>"#).unwrap();
    let id = output.id("entry").unwrap();
    let mut scene = UiScene::from_boxed(output.take_root());
    scene
        .with_widget_mut(id, |widget| {
            let control = widget.as_any_mut().downcast_mut::<Switch>().unwrap();
            control.set_size(crate::SwitchSize::Small);
            control.set_loading(true);
            control.set_read_only(true);
            control.set_checked_text("Host text");
            control.set_semantics_label(Some("Host name".into()));
        })
        .unwrap();
    let patches = output
        .prepare_theme_styles(&scene, &Theme::light())
        .unwrap();
    scene.set_theme(Theme::light()).unwrap();
    output.apply_theme_styles(&mut scene, patches);
    scene
        .with_widget(id, |widget| {
            let control = widget.as_any().downcast_ref::<Switch>().unwrap();
            assert_eq!(control.size(), crate::SwitchSize::Small);
            assert_eq!(control.style().size, Vec2::new(28., 16.));
            assert_eq!(control.style().background_on, Theme::light().palette.accent);
            assert!(control.is_loading() && control.is_read_only());
            assert_eq!(control.checked_text(), "Host text");
            assert_eq!(control.semantics_label(), Some("Host name"));
        })
        .unwrap();
    output
        .update_style_field(
            &mut scene,
            id,
            "loading",
            StyleSource::Literal("true".into()),
        )
        .unwrap();
    output
        .update_style_field(&mut scene, id, "loading", StyleSource::Inherited)
        .unwrap();
    scene
        .with_widget(id, |widget| {
            let control = widget.as_any().downcast_ref::<Switch>().unwrap();
            assert!(!control.is_loading());
            assert!(control.is_read_only());
            assert_eq!(control.size(), crate::SwitchSize::Small);
            assert_eq!(control.checked_text(), "Host text");
        })
        .unwrap();
    scene
        .with_widget_mut(id, |widget| {
            let style = widget
                .as_any_mut()
                .downcast_mut::<Switch>()
                .unwrap()
                .style_mut();
            style.size = Vec2::new(51., 25.);
            style.background_on = Color32::from_rgb(10, 20, 30);
        })
        .unwrap();
    let patches = output.prepare_theme_styles(&scene, &Theme::dark()).unwrap();
    scene.set_theme(Theme::dark()).unwrap();
    output.apply_theme_styles(&mut scene, patches);
    scene
        .with_widget(id, |widget| {
            let control = widget.as_any().downcast_ref::<Switch>().unwrap();
            assert_eq!(control.style().size, Vec2::new(51., 25.));
            assert_eq!(control.style().background_on, Color32::from_rgb(10, 20, 30));
        })
        .unwrap();
}

#[test]
fn switch_theme_and_in_place_css_updates_preserve_enum_and_custom_geometry_atomically() {
    let mut output =
        build(r#"<Switch id="entry" size="small" width="42" height="24" checked-text="开"/>"#)
            .unwrap();
    let id = output.id("entry").unwrap();
    let mut scene = UiScene::from_boxed(output.take_root());
    for theme in [Theme::light(), Theme::dark()] {
        let patches = output.prepare_theme_styles(&scene, &theme).unwrap();
        scene.set_theme(theme).unwrap();
        output.apply_theme_styles(&mut scene, patches);
        scene
            .with_widget(id, |widget| {
                let control = widget.as_any().downcast_ref::<Switch>().unwrap();
                assert_eq!(control.size(), crate::SwitchSize::Small);
                assert_eq!(control.style().size, Vec2::new(42., 24.));
                assert_eq!(control.style().knob_size, 12.);
                assert_eq!(control.style().background_on, theme.palette.accent);
                assert_eq!(control.checked_text(), "开");
            })
            .unwrap();
    }
    let before = scene
        .with_widget(id, |widget| {
            *widget.as_any().downcast_ref::<Switch>().unwrap().style()
        })
        .unwrap();
    assert!(
        output
            .update_style_field(&mut scene, id, "size", StyleSource::Literal("large".into()))
            .is_err()
    );
    scene
        .with_widget(id, |widget| {
            assert_eq!(
                widget.as_any().downcast_ref::<Switch>().unwrap().style(),
                &before
            )
        })
        .unwrap();
    output
        .update_style_field(
            &mut scene,
            id,
            "size",
            StyleSource::Literal("medium".into()),
        )
        .unwrap();
    scene
        .with_widget(id, |widget| {
            let control = widget.as_any().downcast_ref::<Switch>().unwrap();
            assert_eq!(control.size(), crate::SwitchSize::Medium);
            assert_eq!(control.style().size, Vec2::new(42., 24.));
            assert_eq!(control.style().knob_size, 18.);
        })
        .unwrap();
}

#[test]
fn input_number_declarations_preserve_f64_values_bounds_and_real_step_actions() {
    for css in [false, true] {
        for (base, step, expected, min, max) in [
            (0.15_f64, 0.1_f64, 0.25_f64, -1.0_f64, 1.0_f64),
            (2e-18, 1e-18, 3e-18, -1e-17, 1e-17),
            (1e100, 1e99, 1.1e100, -2e100, 2e100),
        ] {
            let props = format!("value=\"{base}\" step=\"{step}\" min=\"{min}\" max=\"{max}\"");
            let source = if css {
                "<InputNumber class=\"precise\"/>".to_owned()
            } else {
                format!("<InputNumber {props}/>")
            };
            let styles = if css {
                StyleSheet::parse(&format!(
                    ".precise {{ value: {base}; step: {step}; min: {min}; max: {max}; }}"
                ))
                .unwrap()
            } else {
                StyleSheet::default()
            };
            let mut output = UiDocument::parse(&source)
                .unwrap()
                .build(&styles, &WidgetFactoryRegistry::new())
                .unwrap();
            let root = output.take_root();
            let id = root.id();
            assert_eq!(
                root.as_any()
                    .downcast_ref::<InputNumber>()
                    .unwrap()
                    .value()
                    .to_bits(),
                base.to_bits()
            );
            let mut runtime = crate::UiRuntime::new(crate::UiScene::from_boxed(root));
            let size = Vec2::new(260.0, 50.0);
            runtime.update(size);
            let point = runtime
                .scene()
                .with_widget(id, |w| {
                    Vec2::new(w.bounds().max.x - 10.0, w.bounds().min.y + 8.0)
                })
                .unwrap();
            let mut collector = input::UiInputCollector::default();
            collector.pointer_moved(point);
            collector.primary_pressed();
            collector.primary_released();
            let frame =
                runtime.update_with_input(size, &collector.next_frame_with_delta(None, 0.0));
            let actual = runtime
                .scene()
                .with_widget(id, |w| {
                    w.as_any().downcast_ref::<InputNumber>().unwrap().value()
                })
                .unwrap();
            assert_eq!(
                actual.to_bits(),
                expected.to_bits(),
                "css={css}, base={base}, step={step}"
            );
            assert_eq!(
                frame
                    .actions
                    .iter()
                    .filter(|a| a.kind == crate::UiActionKind::EditConfirmed)
                    .count(),
                1
            );
            runtime.scene_mut().with_widget_mut(id, |w| {
                w.as_any_mut()
                    .downcast_mut::<InputNumber>()
                    .unwrap()
                    .set_value(f64::MAX)
            });
            assert_eq!(
                runtime
                    .scene()
                    .with_widget(id, |w| w
                        .as_any()
                        .downcast_ref::<InputNumber>()
                        .unwrap()
                        .value())
                    .unwrap()
                    .to_bits(),
                max.to_bits()
            );
            runtime.scene_mut().with_widget_mut(id, |w| {
                w.as_any_mut()
                    .downcast_mut::<InputNumber>()
                    .unwrap()
                    .set_value(-f64::MAX)
            });
            assert_eq!(
                runtime
                    .scene()
                    .with_widget(id, |w| w
                        .as_any()
                        .downcast_ref::<InputNumber>()
                        .unwrap()
                        .value())
                    .unwrap()
                    .to_bits(),
                min.to_bits()
            );
        }
    }
    for property in ["value", "step", "min", "max"] {
        for invalid in ["NaN", "inf", "-inf", "1e999"] {
            assert!(build(&format!("<InputNumber {property}=\"{invalid}\"/>")).is_err());
            let styles =
                StyleSheet::parse(&format!(".precise {{ {property}: {invalid}; }}")).unwrap();
            assert!(
                UiDocument::parse("<InputNumber class=\"precise\"/>")
                    .unwrap()
                    .build(&styles, &WidgetFactoryRegistry::new())
                    .is_err()
            );
        }
    }
}

#[test]
fn current_read_only_parameters_and_password_are_real() {
    let registry = WidgetFactoryRegistry::new();
    for tag in ["TextInput", "InputNumber"] {
        let descriptor = registry.descriptor(tag).unwrap();
        assert!(descriptor.properties.iter().any(|name| name == "read-only"));
        assert!(!descriptor.properties.iter().any(|name| name == "readonly"));
    }
    for value in [false, true] {
        let mut output = build(&format!(
            "<TextInput read-only=\"{value}\" password=\"true\" submit-on-blur=\"true\"/>"
        ))
        .unwrap();
        let root = output.take_root();
        let input = root.as_any().downcast_ref::<TextInput>().unwrap();
        assert_eq!(input.is_read_only(), value);
        assert!(input.is_password());
        let mut output = build(&format!("<InputNumber read-only=\"{value}\"/>")).unwrap();
        let root = output.take_root();
        let input = root.as_any().downcast_ref::<InputNumber>().unwrap();
        assert_eq!(input.is_read_only(), value);
    }
    assert!(build("<TextInput read-only=\"maybe\"/>").is_err());
    assert!(build("<InputNumber read-only=\"maybe\"/>").is_err());
    assert!(build("<TextInput password=\"maybe\"/>").is_err());
}

#[test]
fn input_number_legacy_drag_snap_boolean_keeps_whole_step_behavior() {
    for (attribute, expected) in [
        ("", true),
        ("drag-snap-to-step=\"false\"", true),
        ("drag-snap-to-step=\"true\"", true),
    ] {
        let mut output = build(&format!(
            "<InputNumber {attribute} step=\"1\" value=\"12.5\"/>"
        ))
        .unwrap();
        let root = output.take_root();
        let input = root.as_any().downcast_ref::<InputNumber>().unwrap();
        assert_eq!(input.drag_snap_to_step(), expected);
        assert_eq!(input.value(), 12.5);
    }
    assert!(build("<InputNumber drag-snap-to-step=\"maybe\"/>").is_err());
}

#[test]
fn text_input_contract_parses_size_variant_decorations_and_limits() {
    let mut output = build(r#"<TextInput id="entry" size="large" variant="filled" status="warning" text="A🔥中" prefix="https://" suffix=".com" prefix-icon="cell/navigation/search" suffix-icon="cell/actions/copy" allow-clear="true" show-count="true" max-length="0" count-max="3" count-mode="graphemes" password="true" password-reveal="true"/>"#).unwrap();
    let root = output.take_root();
    let input = root.as_any().downcast_ref::<TextInput>().unwrap();
    assert_eq!(input.size(), crate::TextInputSize::Large);
    assert_eq!(input.variant(), crate::TextInputVariant::Filled);
    assert_eq!(input.status(), crate::TextInputStatus::Warning);
    assert_eq!(input.style().min_size.y, 40.);
    assert_eq!(input.prefix(), Some("https://"));
    assert_eq!(input.suffix(), Some(".com"));
    assert!(input.prefix_icon().is_some() && input.suffix_icon().is_some());
    assert!(input.allow_clear() && input.show_count() && input.has_password_reveal());
    assert_eq!(input.max_length(), Some(0));
    assert_eq!(input.count_max(), Some(3));
    assert_eq!(input.count_mode(), crate::TextInputCountMode::Graphemes);
    assert_eq!(
        input.text(),
        "A🔥中",
        "host initial value must remain complete"
    );
}

#[test]
fn text_input_invalid_values_are_rejected_by_runtime_and_pure_author_contracts() {
    let registry = WidgetFactoryRegistry::new();
    for (name, value) in [
        ("size", "huge"),
        ("variant", "flat"),
        ("status", "success"),
        ("count-mode", "bytes"),
        ("allow-clear", "maybe"),
        ("show-count", "1"),
        ("password-reveal", "yes"),
        ("password-visible", "yes"),
        ("max-length", "-1"),
        ("max-length", "1.5"),
        ("max-length", "+1"),
        ("max-length", "1px"),
        ("count-max", "NaN"),
        ("count-max", "184467440737095516160"),
        ("max-length", "4294967296"),
        ("prefix-icon", "bad key"),
    ] {
        let xml = format!("<TextInput {name}=\"{value}\"/>");
        let document = UiDocument::parse(&xml).unwrap();
        assert!(build(&xml).is_err(), "runtime accepted {xml}");
        assert!(
            registry.validate_author_properties(&document.root).is_err(),
            "author accepted {xml}"
        );
    }
    for name in [
        "multiline",
        "disabled",
        "read-only",
        "password",
        "submit-on-blur",
        "allow-clear",
        "show-count",
        "password-reveal",
        "password-visible",
    ] {
        for value in ["1", "0", "TRUE", "False", " true ", "yes", ""] {
            let xml = format!("<TextInput {name}=\"{value}\"/>");
            let document = UiDocument::parse(&xml).unwrap();
            assert!(build(&xml).is_err(), "runtime accepted {xml}");
            assert!(
                registry.validate_author_properties(&document.root).is_err(),
                "author accepted {xml}"
            );
        }
    }
    let descriptor = registry.descriptor("TextInput").unwrap();
    assert!(descriptor.actions.contains(&crate::UiActionKind::Cleared));
}

#[test]
fn text_input_final_style_preserves_explicit_geometry_and_rejects_partial_updates() {
    let mut output = build(r##"<TextInput id="entry" size="large" variant="filled" width="220" height="27" padding="2 7" font-size="12" background="#123456" text="保留 A🔥中"/>"##).unwrap();
    let id = output.id("entry").unwrap();
    let mut scene = UiScene::from_boxed(output.take_root());
    let before = scene
        .with_widget(id, |w| {
            *w.as_any().downcast_ref::<TextInput>().unwrap().style()
        })
        .unwrap();
    assert_eq!(before.min_size, Vec2::new(220., 27.));
    assert_eq!(before.padding, Vec2::new(7., 2.));
    assert_eq!(
        before.background_filled,
        Color32::from_rgb(0x12, 0x34, 0x56)
    );
    assert!(
        output
            .update_style_field(&mut scene, id, "size", StyleSource::Literal("huge".into()))
            .is_err()
    );
    scene
        .with_widget(id, |w| {
            let input = w.as_any().downcast_ref::<TextInput>().unwrap();
            assert_eq!(input.style(), &before);
            assert_eq!(input.text(), "保留 A🔥中");
            assert_eq!(input.size(), crate::TextInputSize::Large);
        })
        .unwrap();
    output
        .update_style_field(
            &mut scene,
            id,
            "variant",
            StyleSource::Literal("underlined".into()),
        )
        .unwrap();
    scene
        .with_widget(id, |w| {
            let input = w.as_any().downcast_ref::<TextInput>().unwrap();
            assert_eq!(input.variant(), crate::TextInputVariant::Underlined);
            assert_eq!(input.style().min_size, Vec2::new(220., 27.));
            assert_eq!(input.style().padding, Vec2::new(7., 2.));
        })
        .unwrap();
}

#[test]
fn text_input_theme_colors_do_not_schedule_layout_through_temporary_size_presets() {
    let mut output = build(r##"<TextInput id="entry" size="large" variant="filled" width="220" height="27" padding="2 7" font-size="12" text="保持输入状态"/>"##).unwrap();
    let scene = UiScene::from_boxed(output.take_root());
    let mut runtime = crate::UiRuntime::new(scene);
    let size = Vec2::new(300., 80.);
    runtime.update(size);
    assert_eq!(runtime.update(size).timings.layout_passes, 0);
    for theme in [Theme::light(), Theme::dark()] {
        let prepared = output
            .prepare_theme_update(runtime.scene(), &theme)
            .unwrap();
        output.apply_theme_update(runtime.scene_mut(), prepared);
        assert_eq!(
            runtime.update(size).timings.layout_passes,
            0,
            "only final colors changed; no transient preset may force Layout"
        );
    }
}

#[test]
fn author_visual_fields_apply_and_reject_fake_values() {
    let mut output =
        build(r#"<Label text="login" text-align="center" font-weight="600"/>"#).unwrap();
    let root = output.take_root();
    let label = root.as_any().downcast_ref::<Label>().unwrap();
    assert_eq!(label.style().font_weight, crate::FontWeight::SEMIBOLD);
    assert_eq!(
        label.style().text_align,
        crate::widgets::HorizontalAlignment::Center
    );
    for kind in ["primary", "secondary", "text"] {
        let mut output = build(&format!(
            "<Button type=\"{kind}\" font-weight=\"semibold\"/>"
        ))
        .unwrap();
        let root = output.take_root();
        let button = root.as_any().downcast_ref::<Button>().unwrap();
        assert_eq!(button.style().font_weight, crate::FontWeight::SEMIBOLD);
        if kind == "primary" {
            assert_eq!(
                button.style().normal.background,
                Theme::default().palette.accent
            );
        }
        if kind == "text" {
            assert!(button.style().normal.border_color.is_none());
        }
    }
    assert!(build("<Button type=\"fake\"/>").is_err());
    assert!(build("<Button type=\"default\"/>").is_ok());
    assert!(build("<Label text-align=\"justify\"/>").is_err());
    assert!(build("<Label font-weight=\"500\"/>").is_ok());
    assert!(build("<Label font-weight=\"medium\"/>").is_ok());
    assert!(build("<Label font-weight=\"700\"/>").is_ok());
    assert!(build("<Label font-weight=\"bold\"/>").is_ok());
    assert!(build("<Label font-weight=\"900\"/>").is_err());
    let mut output = build(r##"<TextInput disabled="true" background="#ff0000" background-disabled="#112233" text-disabled="#445566" font-weight="600"/>"##).unwrap();
    let root = output.take_root();
    let input = root.as_any().downcast_ref::<TextInput>().unwrap();
    assert!(!input.is_enabled());
    assert_eq!(
        input.style().background_disabled,
        Color32::from_rgb(0x11, 0x22, 0x33)
    );
    assert_eq!(input.style().font_weight, crate::FontWeight::SEMIBOLD);
}
#[test]
fn button_semantic_options_parse_and_validate() {
    let mut output = build(r#"<Button type="dashed" size="small" shape="round" icon-placement="end" danger="true" ghost="true" block="true" loading="true" disabled="true" semantics-label="保存"/>"#).unwrap();
    let root = output.take_root();
    let button = root.as_any().downcast_ref::<Button>().unwrap();
    assert_eq!(button.kind(), crate::widgets::ButtonKind::Dashed);
    assert_eq!(button.size(), crate::widgets::ButtonSize::Small);
    assert_eq!(button.shape(), crate::widgets::ButtonShape::Round);
    assert_eq!(
        button.icon_placement(),
        crate::widgets::ButtonIconPlacement::End
    );
    assert!(button.is_danger() && button.is_ghost() && button.is_block() && button.is_loading());
    assert!(!button.is_enabled());
    for xml in [
        r#"<Button size="huge"/>"#,
        r#"<Button shape="square"/>"#,
        r#"<Button icon-placement="top"/>"#,
        r#"<Button loading="maybe"/>"#,
    ] {
        assert!(build(xml).is_err(), "{xml}");
    }
}

#[test]
fn button_variant_updates_and_inheritance_keep_identity_and_theme() {
    let mut output =
        build(r#"<Button id="login" text="login" type="primary" font-weight="600"/>"#).unwrap();
    let id = output.id("login").unwrap();
    let mut root = Panel::new();
    let mut holder = SizeBox::new();
    holder.set_child(output.take_root());
    root.push(holder);
    let mut scene = UiScene::new(root);
    scene.update(Vec2::new(300., 100.), Default::default());
    output
        .update_style_field(&mut scene, id, "type", StyleSource::Literal("text".into()))
        .unwrap();
    assert_eq!(
        scene.with_widget(id, |w| w
            .as_any()
            .downcast_ref::<Button>()
            .unwrap()
            .style()
            .kind),
        Some(crate::widgets::ButtonKind::Text)
    );
    output
        .update_style_field(&mut scene, id, "type", StyleSource::Inherited)
        .unwrap();
    assert_eq!(
        scene.with_widget(id, |w| w
            .as_any()
            .downcast_ref::<Button>()
            .unwrap()
            .style()
            .kind),
        Some(crate::widgets::ButtonKind::Secondary)
    );
    output
        .update_style_field(&mut scene, id, "font-weight", StyleSource::Inherited)
        .unwrap();
    assert_eq!(
        scene.with_widget(id, |w| w
            .as_any()
            .downcast_ref::<Button>()
            .unwrap()
            .style()
            .font_weight),
        Some(crate::FontWeight::REGULAR)
    );
    output
        .update_style_field(
            &mut scene,
            id,
            "type",
            StyleSource::Literal("primary".into()),
        )
        .unwrap();
    let theme = Theme::light();
    let patches = output.prepare_theme_styles(&scene, &theme).unwrap();
    output.apply_theme_styles(&mut scene, patches);
    assert_eq!(
        scene.with_widget(id, |w| w
            .as_any()
            .downcast_ref::<Button>()
            .unwrap()
            .style()
            .normal
            .background),
        Some(theme.palette.accent)
    );
}
#[test]
fn numeric_author_fields_share_finite_and_range_validation() {
    for tag in ["Label", "Button", "TextInput"] {
        for value in ["NaN", "inf", "-1", "0"] {
            assert!(
                build(&format!("<{tag} font-size=\"{value}\"/>")).is_err(),
                "{tag} {value}"
            );
        }
        for property in ["border-width", "corner-radius", "padding"] {
            // Label 不支持 corner-radius，也不对外登记该属性。
            if tag == "Label" && property == "corner-radius" {
                continue;
            }
            assert!(
                build(&format!("<{tag} {property}=\"-1\"/>")).is_err(),
                "{tag} {property}"
            );
        }
    }
    assert!(build("<Frame border-width=\"-1\"><Label/></Frame>").is_err());
    assert!(build("<Frame padding=\"NaN\"><Label/></Frame>").is_err());
}
#[test]
fn supported_style_query_reports_actual_owner_contract() {
    let registry = WidgetFactoryRegistry::new();
    let label = registry.supported_style_fields("Label").unwrap();
    assert!(label.contains(&"text-align".into()) && label.contains(&"font-weight".into()));
    let button = registry.supported_style_fields("Button").unwrap();
    assert!(button.contains(&"type".into()));
    assert!(!button.contains(&"font-family".into()));
    assert_eq!(
        registry.descriptor("Button").unwrap().style_properties,
        button
    );
    assert!(registry.supported_style_fields("Unknown").is_none());
}
