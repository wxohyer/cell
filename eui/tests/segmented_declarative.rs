use eui::declarative::StyleSource;
use eui::*;
use math::{Color32, Vec2};
use std::collections::BTreeMap;

const SIZE: Vec2 = Vec2::new(600., 300.);
const ITEMS: &str =
    r#"<Item text="Day" key="day"/><Item text="Week" key="week"/><Item text="Month" key="month"/>"#;

fn build(xml: &str, css: &str) -> BuildOutput {
    UiDocument::parse(xml)
        .unwrap()
        .build(
            &StyleSheet::parse(css).unwrap(),
            &WidgetFactoryRegistry::new(),
        )
        .unwrap()
}
fn inspect<T>(scene: &UiScene, id: WidgetId, f: impl FnOnce(&SegmentedControl) -> T) -> T {
    scene
        .with_widget(id, |widget| {
            f(widget.as_any().downcast_ref::<SegmentedControl>().unwrap())
        })
        .unwrap()
}
fn with_control(scene: &mut UiScene, id: WidgetId, f: impl FnOnce(&mut SegmentedControl)) {
    scene
        .with_widget_mut(id, |widget| {
            f(widget
                .as_any_mut()
                .downcast_mut::<SegmentedControl>()
                .unwrap())
        })
        .unwrap();
}
fn refresh(output: &mut BuildOutput, scene: &mut UiScene, theme: Theme) {
    let prepared = output.prepare_theme_update(scene, &theme).unwrap();
    scene.set_theme(theme).unwrap();
    output.apply_theme_update(scene, prepared);
}

#[test]
fn segmented_xml_and_css_share_presets_and_configuration_with_real_item_content() {
    for css in [false, true] {
        let properties = r#"size="large" orientation="vertical" shape="round" block="true" disabled="true" semantics-label="  token(no.such.token)  ""#;
        let xml = format!(
            r#"<SegmentedControl id="s" selected="1" {}><Item key="  day  " text="  Day  " icon-ref="cell/actions/save" semantics-label="  保存视图  "/><Item key="week" text="Week" disabled="true"/></SegmentedControl>"#,
            if css { "" } else { properties }
        );
        let sheet = if css {
            "SegmentedControl { size: large; orientation: vertical; shape: round; block: true; disabled: true; semantics-label: Group; font-size: 17; icon-size: 15; icon-gap: 7; control-padding: 3 4; segment-padding: 5 6; selected-color: #112233; }"
        } else {
            ""
        };
        let document = UiDocument::parse(&xml).unwrap();
        let stylesheet = StyleSheet::parse(sheet).unwrap();
        let registry = WidgetFactoryRegistry::new();
        document.validate_authoring(&stylesheet, &registry).unwrap();
        let mut output = document.build(&stylesheet, &registry).unwrap();
        let id = output.id("s").unwrap();
        let mut scene = UiScene::from_boxed(output.take_root());
        for theme in [Theme::light(), Theme::dark()] {
            refresh(&mut output, &mut scene, theme);
            inspect(&scene, id, |control| {
                assert_eq!(control.size(), SegmentedSize::Large);
                assert_eq!(control.orientation(), SegmentedOrientation::Vertical);
                assert_eq!(control.shape(), SegmentedShape::Round);
                assert!(control.is_block());
                assert!(!control.is_enabled());
                assert_eq!(
                    control.selected_index(),
                    Some(1),
                    "a silent Host may retain a disabled current value"
                );
                assert_eq!(control.segments()[0].label, "  Day  ");
                assert_eq!(
                    control.segments()[0].semantics_label.as_deref(),
                    Some("  保存视图  ")
                );
                assert_eq!(
                    control.segments()[0].icon.as_ref(),
                    Some(&cell_icons::IconRef::from_static("cell/actions/save"))
                );
                assert!(!control.segments()[1].enabled);
                assert_eq!(
                    control.segments()[0].id.as_uuid(),
                    uuid::Uuid::new_v5(&control.id(), b"  day  ")
                );
                if css {
                    assert_eq!(control.semantics_label(), Some("Group"));
                    assert_eq!(control.style().font_size, 17.);
                    assert_eq!(control.style().icon_size, 15.);
                    assert_eq!(control.style().icon_gap, 7.);
                    assert_eq!(control.style().control_padding, Vec2::new(4., 3.));
                    assert_eq!(control.style().segment_padding, Vec2::new(6., 5.));
                    assert_eq!(
                        control.style().visuals.selected.text,
                        Color32::from_rgb(0x11, 0x22, 0x33)
                    );
                } else {
                    assert_eq!(control.semantics_label(), Some("  token(no.such.token)  "));
                }
            });
        }
    }
}

#[test]
fn segmented_parser_rejects_duplicate_keys_invalid_data_and_resource_budgets() {
    let registry = WidgetFactoryRegistry::new();
    for xml in [
        r#"<SegmentedControl size="44 22"><Item text="A"/></SegmentedControl>"#.to_owned(),
        r#"<SegmentedControl size="middle"><Item text="A"/></SegmentedControl>"#.to_owned(),
        r#"<SegmentedControl orientation="diagonal"><Item text="A"/></SegmentedControl>"#.to_owned(),
        r#"<SegmentedControl shape="circle"><Item text="A"/></SegmentedControl>"#.to_owned(),
        r#"<SegmentedControl disabled="1"><Item text="A"/></SegmentedControl>"#.to_owned(),
        r#"<SegmentedControl block="yes"><Item text="A"/></SegmentedControl>"#.to_owned(),
        r#"<SegmentedControl selected="2"><Item text="A"/></SegmentedControl>"#.to_owned(),
        r#"<SegmentedControl selected="0"/>"#.to_owned(),
        r#"<SegmentedControl><Item key="same" text="A"/><Item key="same" text="B"/></SegmentedControl>"#.to_owned(),
        r#"<SegmentedControl><Item key="" text="A"/></SegmentedControl>"#.to_owned(),
        r#"<SegmentedControl><Item disabled="yes" text="A"/></SegmentedControl>"#.to_owned(),
        r#"<SegmentedControl><Item icon-ref="not an icon" text="A"/></SegmentedControl>"#.to_owned(),
        r#"<SegmentedControl><Item bind="data" text="A"/></SegmentedControl>"#.to_owned(),
        r#"<SegmentedControl><Item><Label text="A"/></Item></SegmentedControl>"#.to_owned(),
        r#"<SegmentedControl><Option text="A"/></SegmentedControl>"#.to_owned(),
        format!(r#"<SegmentedControl semantics-label="{}"><Item text="A"/></SegmentedControl>"#, " ".repeat(1025)),
        format!(r#"<SegmentedControl><Item text="{}"/></SegmentedControl>"#, "中".repeat(342)),
        format!(r#"<SegmentedControl><Item semantics-label="{}"/></SegmentedControl>"#, "中".repeat(342)),
        format!(r#"<SegmentedControl><Item key="{}"/></SegmentedControl>"#, "k".repeat(1025)),
        format!("<SegmentedControl>{}</SegmentedControl>", "<Item/>".repeat(257)),
    ] {
        let doc = UiDocument::parse(&xml).unwrap();
        assert!(doc.build(&StyleSheet::default(), &registry).is_err(), "runtime accepted {xml}");
        assert!(doc.validate_authoring(&StyleSheet::default(), &registry).is_err(), "pure construction accepted {xml}");
    }
    let document =
        UiDocument::parse("<SegmentedControl><Item text=\"A\"/></SegmentedControl>").unwrap();
    for field in [
        "size: huge",
        "orientation: diagonal",
        "shape: circle",
        "block: yes",
        "disabled: 1",
        "icon-size: -1",
        "icon-gap: -1",
        "segment-spacing: -1",
        "segment-size: -1 20",
        "control-padding: -1",
        "segment-padding: -1",
        "font-size: 0",
        "focus-ring-width: -1",
        "selection-radius: -1",
    ] {
        let stylesheet = StyleSheet::parse(&format!("SegmentedControl {{ {field}; }}")).unwrap();
        assert!(
            document.build(&stylesheet, &registry).is_err(),
            "runtime accepted CSS {field}"
        );
        assert!(
            document.validate_authoring(&stylesheet, &registry).is_err(),
            "pure construction accepted CSS {field}"
        );
    }
    for size in ["small", "medium", "default", "large"] {
        let mut output = build(
            &format!("<SegmentedControl size=\"{size}\"><Item text=\"A\"/></SegmentedControl>"),
            "",
        );
        let control = output.take_root();
        assert!(control.as_any().is::<SegmentedControl>());
    }
    assert!(
        UiDocument::parse("<SegmentedControl/>")
            .unwrap()
            .build(&StyleSheet::default(), &registry)
            .is_ok()
    );
}

#[test]
fn segmented_numeric_binding_and_stable_id_action_contract_stay_compatible() {
    let xml = format!(r#"<SegmentedControl id="s" bind="mode">{ITEMS}</SegmentedControl>"#);
    let mut ui = DeclarativeUi::new_with_theme(
        &xml,
        "",
        &WidgetFactoryRegistry::new(),
        BTreeMap::from([("mode".into(), UiValue::Number(0.))]),
        Theme::light(),
        FontAtlas::default(),
    )
    .unwrap();
    let id = ui.output().id("s").unwrap();
    ui.runtime_mut().update(SIZE);
    let ids = inspect(ui.runtime().scene(), id, |control| {
        control.segments().iter().map(|s| s.id).collect::<Vec<_>>()
    });
    for (host, selected) in [
        (UiValue::Number(1.), 1),
        (UiValue::Number(2.), 2),
        (UiValue::Text("0".into()), 0),
    ] {
        let before = inspect(ui.runtime().scene(), id, SegmentedControl::selected_index);
        ui.view_model_mut().insert("mode".into(), host);
        assert_eq!(ui.apply_bindings(), before != Some(selected));
        assert_eq!(
            inspect(ui.runtime().scene(), id, SegmentedControl::selected_index),
            Some(selected)
        );
        assert!(
            ui.runtime_mut().update(SIZE).actions.is_empty(),
            "Host projection is silent"
        );
        let target = (selected + 1) % 3;
        let bounds = inspect(ui.runtime().scene(), id, |control| {
            control.segment_bounds(ids[target]).unwrap()
        });
        let p = (bounds.min + bounds.max) * 0.5;
        ui.runtime_mut().pointer_moved(p);
        ui.runtime_mut().pointer_pressed();
        ui.runtime_mut().pointer_released();
        let frame = ui.runtime_mut().update(SIZE);
        let changes: Vec<_> = frame
            .actions
            .iter()
            .filter(|a| a.source == id && a.kind == UiActionKind::SelectionChanged)
            .collect();
        assert_eq!(changes.len(), 1);
        assert_eq!(
            changes[0].value,
            UiActionValue::Selection {
                index: target,
                key: Some(UiSelectionKey::StableId(ids[target].as_uuid()))
            }
        );
        assert!(ui.capture_bindings(&frame));
        assert_eq!(ui.view_model()["mode"], UiValue::Number(target as f64));
    }
    let current = inspect(ui.runtime().scene(), id, SegmentedControl::selected_index);
    for invalid in [
        UiValue::Number(-1.),
        UiValue::Number(0.5),
        UiValue::Number(3.),
        UiValue::Number(f64::INFINITY),
        UiValue::Number(f64::NAN),
        UiValue::Text("not an index".into()),
        UiValue::Bool(true),
    ] {
        ui.view_model_mut().insert("mode".into(), invalid);
        assert!(!ui.apply_bindings());
        assert_eq!(
            inspect(ui.runtime().scene(), id, SegmentedControl::selected_index),
            current
        );
        assert!(ui.runtime_mut().update(SIZE).actions.is_empty());
    }
}

#[test]
fn segmented_style_refresh_retains_host_configuration_identity_and_custom_geometry() {
    let mut output = build(
        &format!(r#"<SegmentedControl id="s">{ITEMS}</SegmentedControl>"#),
        "",
    );
    let id = output.id("s").unwrap();
    let mut scene = UiScene::from_boxed(output.take_root());
    let ids = inspect(&scene, id, |control| {
        control.segments().iter().map(|s| s.id).collect::<Vec<_>>()
    });
    with_control(&mut scene, id, |control| {
        control.set_size(SegmentedSize::Large);
        control.set_orientation(SegmentedOrientation::Vertical);
        control.set_shape(SegmentedShape::Round);
        control.set_block(true);
        control.set_semantics_label(Some("Host label".into()));
        control.set_selected(ids[2]);
    });
    for theme in [Theme::light(), Theme::dark()] {
        refresh(&mut output, &mut scene, theme);
        inspect(&scene, id, |control| {
            assert_eq!(control.size(), SegmentedSize::Large);
            assert_eq!(control.orientation(), SegmentedOrientation::Vertical);
            assert_eq!(control.shape(), SegmentedShape::Round);
            assert!(control.is_block());
            assert_eq!(control.semantics_label(), Some("Host label"));
            assert_eq!(
                control.style().background,
                if theme.mode == ThemeMode::Light {
                    eui::style::color_from_srgb(245, 245, 245)
                } else {
                    theme.palette.field
                }
            );
            assert_eq!(control.selected(), Some(ids[2]));
            assert_eq!(
                control.segments().iter().map(|s| s.id).collect::<Vec<_>>(),
                ids
            );
        });
    }
    output
        .update_style_field(&mut scene, id, "size", StyleSource::Literal("small".into()))
        .unwrap();
    assert_eq!(
        inspect(&scene, id, SegmentedControl::size),
        SegmentedSize::Small
    );
    output
        .update_style_field(&mut scene, id, "size", StyleSource::Inherited)
        .unwrap();
    assert_eq!(
        inspect(&scene, id, SegmentedControl::size),
        SegmentedSize::Medium
    );
    with_control(&mut scene, id, |control| {
        let style = control.style_mut();
        style.min_size = Vec2::new(211., 37.);
        style.background = Color32::from_rgb(10, 20, 30);
    });
    refresh(&mut output, &mut scene, Theme::light());
    inspect(&scene, id, |control| {
        assert_eq!(control.style().min_size, Vec2::new(211., 37.));
        assert_eq!(control.style().background, Color32::from_rgb(10, 20, 30));
        assert_eq!(control.selected(), Some(ids[2]));
    });
    let before = inspect(&scene, id, |control| (*control.style(), control.size()));
    assert!(
        output
            .update_style_field(
                &mut scene,
                id,
                "size",
                StyleSource::Literal("invalid".into())
            )
            .is_err()
    );
    assert_eq!(
        inspect(&scene, id, |control| (*control.style(), control.size())),
        before
    );
}

#[test]
fn segmented_xml_preset_and_custom_css_geometry_survive_theme_switches() {
    let mut output = build(
        &format!(
            r#"<SegmentedControl id="s" size="small" width="88" height="32">{ITEMS}</SegmentedControl>"#
        ),
        "SegmentedControl { selected-background: #123456; selected-color: #fafafa; background: token(color.elevated); }",
    );
    let id = output.id("s").unwrap();
    let mut scene = UiScene::from_boxed(output.take_root());
    for theme in [Theme::light(), Theme::dark()] {
        refresh(&mut output, &mut scene, theme);
        inspect(&scene, id, |control| {
            assert_eq!(control.size(), SegmentedSize::Small);
            assert_eq!(control.style().min_size, Vec2::new(88., 32.));
            assert_eq!(control.style().background, theme.palette.elevated);
            assert_eq!(
                control.style().visuals.selected.fill,
                Color32::from_rgb(0x12, 0x34, 0x56)
            );
            assert_eq!(
                control.style().visuals.selected.text,
                Color32::from_rgb(250, 250, 250)
            );
        });
    }
    let descriptor = WidgetFactoryRegistry::new()
        .descriptor("SegmentedControl")
        .unwrap();
    assert_eq!(descriptor.actions, vec![UiActionKind::SelectionChanged]);
    assert!(!descriptor.properties.contains(&"selected-key".to_owned()));
    assert!(!descriptor.properties.contains(&"items".to_owned()));
}

#[test]
fn segmented_rust_style_before_first_theme_preparation_is_not_reclassified_as_managed() {
    let mut output = build(
        &format!(r#"<SegmentedControl id="s">{ITEMS}</SegmentedControl>"#),
        "",
    );
    let id = output.id("s").unwrap();
    let mut scene = UiScene::from_boxed(output.take_root());
    with_control(&mut scene, id, |control| {
        let style = control.style_mut();
        style.min_segment_size = Vec2::new(42., 26.);
        style.min_size = Vec2::new(126., 28.);
        style.background = Color32::from_rgb(11, 22, 33);
    });
    output
        .update_style_field(&mut scene, id, "icon-gap", StyleSource::Literal("7".into()))
        .unwrap();
    for theme in [Theme::light(), Theme::dark()] {
        refresh(&mut output, &mut scene, theme);
        inspect(&scene, id, |control| {
            assert_eq!(control.style().min_segment_size, Vec2::new(42., 26.));
            assert_eq!(control.style().min_size, Vec2::new(126., 28.));
            assert_eq!(control.style().background, Color32::from_rgb(11, 22, 33));
        });
    }
}
