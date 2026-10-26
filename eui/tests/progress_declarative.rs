//! 真实构建、纯作者校验、绑定和换肤共用 Progress 有界参数合同。
use eui::*;
use math::{Color32, Vec2};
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
fn read<T>(ui: &DeclarativeUi, f: impl FnOnce(&ProgressBar) -> T) -> T {
    ui.runtime()
        .scene()
        .with_widget(ui.output().id("p").unwrap(), |w| {
            f(w.as_any().downcast_ref::<ProgressBar>().unwrap())
        })
        .unwrap()
}

#[test]
fn declared_config_and_pure_author_validation_share_the_complete_schema() {
    let xml = r##"<ProgressBar id="p" type="dashboard" status="exception" size="small" value="62"
      show-info="true" info-text="上传中" success-percent="20" success-color="#52c41a"
      stroke-gradient="90|0:#1677ff,0.5:#ff0000,0.5:#52c41a,1:#52c41a"
      stroke-width="7" stroke-linecap="butt" info-placement="outer" info-align="center"
      steps="12" step-gap="2px" gap-degree="90" gap-placement="bottom" animate="false"/>"##;
    let document = UiDocument::parse(xml).unwrap();
    document
        .validate_authoring(
            &StyleSheet::parse("").unwrap(),
            &WidgetFactoryRegistry::new(),
        )
        .unwrap();
    let ui = build(xml, "", BTreeMap::new()).unwrap();
    read(&ui, |p| {
        assert_eq!(p.value(), 62.);
        let c = p.config();
        assert_eq!(c.kind, ProgressKind::Dashboard);
        assert_eq!(c.status, ProgressStatus::Exception);
        assert_eq!(c.size, ProgressSize::Small);
        assert_eq!(c.info_text.as_deref(), Some("上传中"));
        assert_eq!(c.success_percent, Some(20.));
        assert_eq!(c.stroke_width, Some(7.));
        assert_eq!(c.linecap, ProgressLinecap::Butt);
        assert_eq!(c.steps, Some(ProgressSteps { count: 12, gap: 2. }));
        assert_eq!(
            c.percent_position,
            ProgressPercentPosition {
                placement: ProgressInfoPlacement::Outer,
                align: ProgressInfoAlign::Center
            }
        );
        assert!(!c.animate);
        assert!(
            matches!(&c.stroke,ProgressStroke::Gradient {stops,angle} if stops.len()==4 && *angle==90.)
        );
    });
}

#[test]
fn invalid_attributes_fail_both_author_validation_and_real_build_without_panicking() {
    let invalid = [
        "type=\"donut\"",
        "status=\"busy\"",
        "size=\"huge\"",
        "unknown-progress=\"1\"",
        "show-info=\"perhaps\"",
        "show-info=\"true\" show-value=\"false\"",
        "min=\"10\" max=\"2\"",
        "min=\"NaN\"",
        "max=\"inf\"",
        "value=\"NaN\"",
        "success-percent=\"101\"",
        "success-percent=\"2px\"",
        "stroke-width=\"0\"",
        "stroke-width=\"4097\"",
        "stroke-linecap=\"triangle\"",
        "info-placement=\"aside\"",
        "info-align=\"middle\"",
        "steps=\"0\"",
        "steps=\"257\"",
        "steps=\"1.5\"",
        "step-gap=\"1\"",
        "steps=\"3\" step-gap=\"-1\"",
        "steps=\"3\" step-gap=\"4097\"",
        "gap-degree=\"296\"",
        "gap-degree=\"20px\"",
        "gap-placement=\"diagonal\"",
        "gap-placement=\"bottom\" gap-position=\"bottom\"",
        "stroke-color=\"#ff0000\" stroke-colors=\"#00ff00\"",
        "stroke-gradient=\"90|0:#1677ff\" stroke-color=\"#ff0000\"",
        "stroke-gradient=\"90px|0:#1677ff\"",
        "stroke-gradient=\"90|1px:#1677ff\"",
        "stroke-gradient=\"90|0.8:#1677ff,0.2:#52c41a\"",
        "stroke-color=\"#你好\"",
        "stroke-color=\"#你你\"",
        "stroke-color=\"#ff😀\"",
        "animate=\"sometimes\"",
    ];
    for attributes in invalid {
        let xml = format!("<ProgressBar id=\"p\" {attributes}/>");
        let document = UiDocument::parse(&xml).unwrap();
        assert!(
            document
                .validate_authoring(
                    &StyleSheet::parse("").unwrap(),
                    &WidgetFactoryRegistry::new()
                )
                .is_err(),
            "pure author accepted {attributes}"
        );
        assert!(
            build(&xml, "", BTreeMap::new()).is_err(),
            "runtime accepted {attributes}"
        );
    }
    for xml in [
        "<ProgressBar><Label>child</Label></ProgressBar>",
        "<ProgressBar info-text=\"x\"><Item/></ProgressBar>",
    ] {
        assert!(build(xml, "", BTreeMap::new()).is_err());
    }
}

#[test]
fn declarative_resource_limits_are_exact_and_utf8_safe() {
    for (attribute, valid, invalid) in [
        (
            "stroke-colors",
            vec!["#1677ff"; PROGRESS_MAX_COLORS].join(","),
            vec!["#1677ff"; PROGRESS_MAX_COLORS + 1].join(","),
        ),
        (
            "info-text",
            "x".repeat(PROGRESS_MAX_TEXT_BYTES),
            "中".repeat(PROGRESS_MAX_TEXT_BYTES / 3 + 1),
        ),
        (
            "stroke-gradient",
            format!(
                "90|{}",
                (0..PROGRESS_MAX_GRADIENT_STOPS)
                    .map(|i| format!(
                        "{}:#1677ff",
                        i as f32 / (PROGRESS_MAX_GRADIENT_STOPS - 1) as f32
                    ))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            format!(
                "90|{}",
                vec!["0:#1677ff"; PROGRESS_MAX_GRADIENT_STOPS + 1].join(",")
            ),
        ),
    ] {
        let xml = |value: &str| format!("<ProgressBar id=\"p\" {attribute}=\"{value}\"/>");
        assert!(
            build(&xml(&valid), "", BTreeMap::new()).is_ok(),
            "valid boundary {attribute}"
        );
        assert!(
            build(&xml(&invalid), "", BTreeMap::new()).is_err(),
            "overbudget {attribute}"
        );
    }
}

#[test]
fn numeric_binding_keeps_legacy_value_type_rejects_nonfinite_and_emits_no_user_actions() {
    let mut ui = build(
        r#"<ProgressBar id="p" bind="number" min="0" max="100" value="20"/>"#,
        "",
        BTreeMap::from([("number".into(), UiValue::Number(40.))]),
    )
    .unwrap();
    assert_eq!(read(&ui, ProgressBar::value), 40.);
    for invalid in [
        UiValue::Number(f64::NAN),
        UiValue::Number(f64::INFINITY),
        UiValue::Number(f64::MAX),
        UiValue::Text("not-number".into()),
        UiValue::Bool(true),
    ] {
        ui.view_model_mut().insert("number".into(), invalid);
        assert!(!ui.apply_bindings());
        assert_eq!(read(&ui, ProgressBar::value), 40.);
    }
    ui.view_model_mut()
        .insert("number".into(), UiValue::Text("50".into()));
    assert!(ui.apply_bindings());
    assert_eq!(read(&ui, ProgressBar::value), 50.);
    ui.view_model_mut()
        .insert("number".into(), UiValue::Number(1000.));
    assert!(ui.apply_bindings());
    assert_eq!(read(&ui, ProgressBar::value), 100.);
    ui.view_model_mut()
        .insert("number".into(), UiValue::Number(2000.));
    assert!(!ui.apply_bindings(), "same normalized host echo is idle");
    assert!(
        ui.runtime_mut()
            .update(Vec2::new(240., 40.))
            .actions
            .is_empty()
    );
}

#[test]
fn sparse_runtime_config_survives_theme_while_declared_token_color_still_updates() {
    let mut ui = build(
        r#"<ProgressBar id="p" status="normal" stroke-color="token(color.accent)" value="62"/>"#,
        "",
        BTreeMap::new(),
    )
    .unwrap();
    let id = ui.output().id("p").unwrap();
    ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
        let progress = widget.as_any_mut().downcast_mut::<ProgressBar>().unwrap();
        let mut config = progress.config().clone();
        config.status = ProgressStatus::Active;
        progress.set_config(config).unwrap();
    });
    for theme in [Theme::light(), Theme::dark()] {
        ui.set_theme(theme).unwrap();
        read(&ui, |progress| {
            assert_eq!(progress.config().status, ProgressStatus::Active);
            assert_eq!(
                progress.config().stroke,
                ProgressStroke::Solid(theme.palette.accent)
            );
            assert_eq!(progress.value(), 62.);
        });
    }
    ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<ProgressBar>()
            .unwrap()
            .set_stroke(ProgressStroke::Solid(Color32::from_rgb(1, 2, 3)))
            .unwrap();
    });
    ui.set_theme(Theme::light()).unwrap();
    assert_eq!(
        read(&ui, |p| p.config().stroke.clone()),
        ProgressStroke::Solid(Color32::from_rgb(1, 2, 3))
    );
}

#[test]
fn legacy_boolean_and_gap_aliases_are_accepted_and_normalized() {
    for value in ["true", "1", "yes", " TRUE "] {
        let ui = build(
            &format!("<ProgressBar id=\"p\" show-info=\"{value}\"/>"),
            "",
            BTreeMap::new(),
        )
        .unwrap();
        assert!(read(&ui, ProgressBar::show_info));
    }
    for value in ["false", "0", "no", " False "] {
        let ui = build(
            &format!("<ProgressBar id=\"p\" show-info=\"{value}\"/>"),
            "",
            BTreeMap::new(),
        )
        .unwrap();
        assert!(!read(&ui, ProgressBar::show_info));
    }
    for (value, expected) in [
        ("left", ProgressGapPlacement::Start),
        ("right", ProgressGapPlacement::End),
    ] {
        let ui = build(
            &format!("<ProgressBar id=\"p\" gap-position=\"{value}\"/>"),
            "",
            BTreeMap::new(),
        )
        .unwrap();
        assert_eq!(read(&ui, |p| p.config().gap_placement), expected);
    }
}

#[test]
fn stroke_width_units_follow_declared_shape_and_host_kind_change_keeps_theme_valid() {
    for kind in ["circle", "dashboard"] {
        for value in ["6px", "6%"] {
            let xml = format!("<ProgressBar id=\"p\" type=\"{kind}\" stroke-width=\"{value}\"/>");
            let doc = UiDocument::parse(&xml).unwrap();
            assert!(
                doc.validate_authoring(
                    &StyleSheet::parse("").unwrap(),
                    &WidgetFactoryRegistry::new()
                )
                .is_err()
            );
            assert!(build(&xml, "", BTreeMap::new()).is_err());
        }
        assert!(
            build(
                &format!("<ProgressBar id=\"p\" type=\"{kind}\" stroke-width=\"6\"/>"),
                "",
                BTreeMap::new()
            )
            .is_ok()
        );
    }
    let mut ui = build(
        r#"<ProgressBar id="p" stroke-width="6px" value="42"/>"#,
        "",
        BTreeMap::new(),
    )
    .unwrap();
    let id = ui.output().id("p").unwrap();
    ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<ProgressBar>()
            .unwrap()
            .set_kind(ProgressKind::Circle)
    });
    ui.set_theme(Theme::light()).unwrap();
    read(&ui, |p| {
        assert_eq!(p.kind(), ProgressKind::Circle);
        assert_eq!(p.config().stroke_width, Some(6.));
        assert_eq!(p.value(), 42.);
    });
}

#[test]
fn ring_font_source_is_preserved_by_css_theme_and_style_removal() {
    use eui::declarative::StyleSource;
    let bounds = |mesh: &cell_graphics::UiMesh| {
        mesh.glyphs
            .iter()
            .map(|g| (g.min, g.max))
            .collect::<Vec<_>>()
    };
    let document = UiDocument::parse(
        r#"<ProgressBar id="p" type="circle" value="50" status="normal" animate="false"/>"#,
    )
    .unwrap();
    let mut output = document
        .build(
            &StyleSheet::parse("ProgressBar {background:#112233;}").unwrap(),
            &WidgetFactoryRegistry::new(),
        )
        .unwrap();
    let id = output.id("p").unwrap();
    let mut runtime = UiRuntime::new(UiScene::from_boxed(output.take_root()));
    let automatic = runtime.update(Vec2::splat(120.));
    output
        .update_style_field(
            runtime.scene_mut(),
            id,
            "font-size",
            StyleSource::Literal("14".into()),
        )
        .unwrap();
    let explicit = runtime.update(Vec2::splat(120.));
    assert_ne!(bounds(&automatic.mesh), bounds(&explicit.mesh));
    let theme = Theme::light();
    let prepared = output
        .prepare_theme_update(runtime.scene(), &theme)
        .unwrap();
    runtime.scene_mut().set_theme(theme).unwrap();
    output.apply_theme_update(runtime.scene_mut(), prepared);
    let themed = runtime.update(Vec2::splat(120.));
    assert_eq!(bounds(&explicit.mesh), bounds(&themed.mesh));
    output
        .update_style_field(runtime.scene_mut(), id, "font-size", StyleSource::Inherited)
        .unwrap();
    let restored = runtime.update(Vec2::splat(120.));
    assert_eq!(bounds(&automatic.mesh), bounds(&restored.mesh));
    runtime.scene_mut().with_widget_mut(id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<ProgressBar>()
            .unwrap()
            .style_mut()
            .font_size = 14.
    });
    output
        .update_style_field(runtime.scene_mut(), id, "font-size", StyleSource::Inherited)
        .unwrap();
    let rust_explicit = runtime.update(Vec2::splat(120.));
    assert_eq!(bounds(&explicit.mesh), bounds(&rust_explicit.mesh));
}
