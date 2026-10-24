use eui::declarative::StyleSource;
use eui::*;
use math::{Color32, Vec2};

const SIZE: Vec2 = Vec2::new(600., 240.);
const PANELS: &str = r#"<SplitterPanel default-size="40%" min="10%" max="80%" collapsible="true"><Label id="first" text="First"/></SplitterPanel><SplitterPanel min="30px"><Label id="second" text="Second"/></SplitterPanel>"#;

fn build(xml: &str, css: &str) -> BuildOutput {
    UiDocument::parse(xml)
        .unwrap()
        .build(
            &StyleSheet::parse(css).unwrap(),
            &WidgetFactoryRegistry::new(),
        )
        .unwrap()
}
fn inspect<T>(scene: &UiScene, id: WidgetId, f: impl FnOnce(&Splitter) -> T) -> T {
    scene
        .with_widget(id, |widget| {
            f(widget.as_any().downcast_ref::<Splitter>().unwrap())
        })
        .unwrap()
}
fn mutate(scene: &mut UiScene, id: WidgetId, f: impl FnOnce(&mut Splitter)) {
    scene
        .with_widget_mut(id, |widget| {
            f(widget.as_any_mut().downcast_mut::<Splitter>().unwrap())
        })
        .unwrap();
}
fn refresh(output: &mut BuildOutput, scene: &mut UiScene, theme: Theme) {
    let prepared = output.prepare_theme_update(scene, &theme).unwrap();
    scene.set_theme(theme).unwrap();
    output.apply_theme_update(scene, prepared);
}
fn scene(output: &mut BuildOutput) -> UiScene {
    let mut scene = UiScene::from_boxed(output.take_root());
    scene.set_root_slot_layout(true);
    scene.update(SIZE, UiInput::default());
    scene
}
fn near(left: &[f32], right: &[f32]) {
    assert_eq!(left.len(), right.len());
    assert!(
        left.iter().zip(right).all(|(a, b)| (a - b).abs() < 0.01),
        "{left:?} != {right:?}"
    );
}

#[test]
fn splitter_xml_and_css_configuration_keep_real_child_sources_bindings_and_commands() {
    for css in [false, true] {
        let document = UiDocument::parse(&format!(r#"<Splitter id="s" {}><SplitterPanel size="120px" min="10%" max="80%" resizable="false" collapsible="true"><TextInput id="entry" bind="name"/></SplitterPanel><SplitterPanel><Button id="save" text="Save" on-click="save"/></SplitterPanel></Splitter>"#,
            if css { "" } else { r#"orientation="vertical" lazy="true" disabled="true" collapse-icons="always" semantics-label="  token(no.such.token)  ""# })).unwrap();
        let stylesheet = StyleSheet::parse(if css { "Splitter { orientation: vertical; lazy: true; disabled: true; collapse-icons: always; semantics-label: Region; bar-size: 3; trigger-size: 8; grip-size: 24; keyboard-step: 7; bar-color: #123456; hover-color: token(color.accent); }" } else { "" }).unwrap();
        let registry = WidgetFactoryRegistry::new();
        document.validate_authoring(&stylesheet, &registry).unwrap();
        let mut output = document.build(&stylesheet, &registry).unwrap();
        let id = output.id("s").unwrap();
        let first = output.id("entry").unwrap();
        let save = output.id("save").unwrap();
        assert_eq!(
            output.source_widget(document.root.children[0].children[0].source_key.unwrap()),
            Some(first)
        );
        assert!(
            output
                .source_widget(document.root.children[0].source_key.unwrap())
                .is_none(),
            "structural wrapper is not a second factory"
        );
        assert_eq!(output.bindings().len(), 1);
        assert_eq!(output.bindings()[0].widget, first);
        assert_eq!(output.commands().command_for(save), Some("save"));
        let mut scene = scene(&mut output);
        for theme in [Theme::light(), Theme::dark()] {
            refresh(&mut output, &mut scene, theme);
            inspect(&scene, id, |splitter| {
                assert_eq!(splitter.orientation(), SplitterOrientation::Vertical);
                assert!(splitter.is_lazy());
                assert!(!splitter.is_enabled());
                assert_eq!(
                    splitter.collapse_icon_mode(),
                    SplitterCollapseIconMode::Always
                );
                assert_eq!(
                    splitter.semantics_label(),
                    Some(if css {
                        "Region"
                    } else {
                        "  token(no.such.token)  "
                    })
                );
                assert_eq!(splitter.panel(0).unwrap().content_id(), first);
                assert_eq!(splitter.panel(1).unwrap().content_id(), save);
                let config = splitter.panel(0).unwrap().config();
                assert_eq!(config.default_size, Some(SplitterSize::Pixels(120.)));
                assert_eq!(config.min, SplitterSize::Percent(0.1));
                assert_eq!(config.max, Some(SplitterSize::Percent(0.8)));
                assert!(!config.resizable);
                assert!(config.collapsible);
                if css {
                    assert_eq!(splitter.style().bar_size, 3.);
                    assert_eq!(splitter.style().trigger_size, 8.);
                    assert_eq!(splitter.style().grip_size, 24.);
                    assert_eq!(splitter.style().keyboard_step, 7.);
                    assert_eq!(
                        splitter.style().bar_color,
                        Color32::from_rgb(0x12, 0x34, 0x56)
                    );
                    assert_eq!(splitter.style().hover_color, theme.palette.accent);
                }
            });
        }
    }
}

#[test]
fn splitter_invalid_panel_parameters_budgets_and_slots_are_rejected_in_both_entry_points() {
    let registry = WidgetFactoryRegistry::new();
    let mut invalid = vec![
        "<Splitter orientation='diagonal'/>".to_owned(),
        "<Splitter lazy='1'/>".to_owned(),
        "<Splitter disabled='yes'/>".to_owned(),
        "<Splitter collapse-icons='true'/>".to_owned(),
        "<Splitter bind='sizes'/>".to_owned(),
        "<Splitter bind-property='value'/>".to_owned(),
        "<Splitter typo='ignored'/>".to_owned(),
        "<Splitter>text<SplitterPanel><Label/></SplitterPanel></Splitter>".to_owned(),
        "<Splitter><Label/></Splitter>".to_owned(),
        "<Splitter><SplitterPanel/></Splitter>".to_owned(),
        "<Splitter><SplitterPanel><Label/><Label/></SplitterPanel></Splitter>".to_owned(),
        "<Splitter><SplitterPanel default-size='20' size='30'><Label/></SplitterPanel></Splitter>"
            .to_owned(),
        "<Splitter><SplitterPanel min='40%' max='20%'><Label/></SplitterPanel></Splitter>"
            .to_owned(),
        "<Splitter><SplitterPanel min='40' max='20'><Label/></SplitterPanel></Splitter>".to_owned(),
        "<Splitter><SplitterPanel slot-width='20px'><Label/></SplitterPanel></Splitter>".to_owned(),
        "<Splitter><SplitterPanel><Label slot-width='20px'/></SplitterPanel></Splitter>".to_owned(),
        "<Splitter><SplitterPanel><Label class='bad'/></SplitterPanel></Splitter>".to_owned(),
        format!("<Splitter semantics-label='{}'/>", "中".repeat(342)),
        format!(
            "<Splitter>{}</Splitter>",
            "<SplitterPanel><Label/></SplitterPanel>".repeat(65)
        ),
    ];
    // The .bad case above receives a real CSS Slot source, not a fake parser field.
    let slot_css = StyleSheet::parse(".bad { slot-width: 20px; }").unwrap();
    for (name, value) in [
        ("default-size", "NaN"),
        ("default-size", "inf"),
        ("size", "-1"),
        ("min", "-1%"),
        ("max", "101%"),
        ("min", "20fr"),
        ("resizable", "1"),
        ("collapsible", "yes"),
        ("bind", "model"),
        ("key", "unused"),
        ("id", "unused"),
        ("unknown", "ignored"),
    ] {
        invalid.push(format!(
            "<Splitter><SplitterPanel {name}='{value}'><Label/></SplitterPanel></Splitter>"
        ));
    }
    for xml in invalid {
        let document = UiDocument::parse(&xml).unwrap();
        assert!(
            document.build(&slot_css, &registry).is_err(),
            "runtime accepted {xml}"
        );
        assert!(
            document.validate_authoring(&slot_css, &registry).is_err(),
            "author validation accepted {xml}"
        );
    }
    let document = UiDocument::parse(&format!("<Splitter>{PANELS}</Splitter>")).unwrap();
    for field in [
        "orientation: diagonal",
        "lazy: 1",
        "disabled: yes",
        "collapse-icons: true",
        "bar-size: -1",
        "trigger-size: NaN",
        "grip-size: -2",
        "keyboard-step: 0",
        "width: -1",
        "bar-color: nonsense",
    ] {
        let stylesheet = StyleSheet::parse(&format!("Splitter {{ {field}; }}")).unwrap();
        assert!(
            document.build(&stylesheet, &registry).is_err(),
            "runtime CSS accepted {field}"
        );
        assert!(
            document.validate_authoring(&stylesheet, &registry).is_err(),
            "author CSS accepted {field}"
        );
    }
    let mut duplicate = document.clone();
    duplicate.root.children[1].children[0].source_key = duplicate.root.children[0].source_key;
    assert!(duplicate.build(&StyleSheet::default(), &registry).is_err());
    assert!(
        duplicate
            .validate_authoring(&StyleSheet::default(), &registry)
            .is_err()
    );
    assert!(
        UiDocument::parse("<Splitter/>")
            .unwrap()
            .build(&StyleSheet::default(), &registry)
            .is_ok()
    );
    assert!(
        UiDocument::parse("<Splitter><SplitterPanel><Label/></SplitterPanel></Splitter>")
            .unwrap()
            .build(&StyleSheet::default(), &registry)
            .is_ok()
    );
}

#[test]
fn splitter_theme_refresh_preserves_host_sizes_configs_identity_and_undeclared_root_state() {
    let mut output = build(&format!(r#"<Splitter id="s">{PANELS}</Splitter>"#), "");
    let id = output.id("s").unwrap();
    let mut scene = scene(&mut output);
    let ids = inspect(&scene, id, |s| {
        s.panels()
            .iter()
            .map(|p| (p.id(), p.content_id()))
            .collect::<Vec<_>>()
    });
    mutate(&mut scene, id, |s| {
        s.set_orientation(SplitterOrientation::Vertical);
        s.set_lazy(true);
        s.set_enabled(false);
        s.set_collapse_icon_mode(SplitterCollapseIconMode::Hidden);
        s.set_semantics_label(Some("Host label".into()));
        let mut config = s.panel(0).unwrap().config();
        config.min = SplitterSize::Pixels(5.);
        s.set_panel_config(0, config).unwrap();
    });
    scene.update(SIZE, UiInput::default());
    mutate(&mut scene, id, |s| {
        s.set_sizes(&[90., 150.]).unwrap();
        s.set_panel_collapsed(0, true).unwrap();
    });
    let before_sizes = inspect(&scene, id, |s| s.sizes().to_vec());
    for theme in [Theme::light(), Theme::dark()] {
        refresh(&mut output, &mut scene, theme);
        let frame = scene.update(SIZE, UiInput::default());
        assert!(
            frame.actions.is_empty(),
            "theme and Host updates are silent"
        );
        inspect(&scene, id, |s| {
            assert_eq!(s.orientation(), SplitterOrientation::Vertical);
            assert!(s.is_lazy());
            assert!(!s.is_enabled());
            assert_eq!(s.collapse_icon_mode(), SplitterCollapseIconMode::Hidden);
            assert_eq!(s.semantics_label(), Some("Host label"));
            assert_eq!(s.panel(0).unwrap().config().min, SplitterSize::Pixels(5.));
            assert_eq!(s.collapsed(), vec![true, false]);
            near(s.sizes(), &before_sizes);
            assert_eq!(
                s.panels()
                    .iter()
                    .map(|p| (p.id(), p.content_id()))
                    .collect::<Vec<_>>(),
                ids
            );
            assert_eq!(s.style().hover_color, theme.palette.accent);
        });
    }
    output
        .update_style_field(&mut scene, id, "lazy", StyleSource::Literal("false".into()))
        .unwrap();
    assert!(!inspect(&scene, id, Splitter::is_lazy));
    output
        .update_style_field(&mut scene, id, "lazy", StyleSource::Inherited)
        .unwrap();
    assert!(
        !inspect(&scene, id, Splitter::is_lazy),
        "removing a declared field resets its default"
    );
    let before = inspect(&scene, id, |s| {
        (*s.style(), s.orientation(), s.sizes().to_vec())
    });
    assert!(
        output
            .update_style_field(
                &mut scene,
                id,
                "orientation",
                StyleSource::Literal("invalid".into())
            )
            .is_err()
    );
    assert_eq!(
        inspect(&scene, id, |s| (
            *s.style(),
            s.orientation(),
            s.sizes().to_vec()
        )),
        before
    );
}

#[test]
fn splitter_first_style_snapshot_preserves_explicit_rust_style_and_host_configuration() {
    let mut direct = UiDocument::parse("<Splitter/>")
        .unwrap()
        .build_with_theme(
            &StyleSheet::default(),
            &WidgetFactoryRegistry::new(),
            &Theme::light(),
        )
        .unwrap();
    assert_eq!(
        direct
            .take_root()
            .as_any()
            .downcast_ref::<Splitter>()
            .unwrap()
            .style()
            .bar_color,
        Theme::light().palette.border
    );
    let mut output = build(&format!(r#"<Splitter id="s">{PANELS}</Splitter>"#), "");
    let id = output.id("s").unwrap();
    let mut scene = scene(&mut output);
    mutate(&mut scene, id, |s| {
        s.style_mut().bar_color = Color32::from_rgb(11, 22, 33);
        s.style_mut().preferred_size = Vec2::new(211., 37.);
        s.set_lazy(true);
        s.set_semantics_label(Some("Host".into()));
    });
    output
        .update_style_field(
            &mut scene,
            id,
            "grip-size",
            StyleSource::Literal("24".into()),
        )
        .unwrap();
    for theme in [Theme::light(), Theme::dark()] {
        refresh(&mut output, &mut scene, theme);
        inspect(&scene, id, |s| {
            assert_eq!(s.style().bar_color, Color32::from_rgb(11, 22, 33));
            assert_eq!(s.style().preferred_size, Vec2::new(211., 37.));
            assert!(s.is_lazy());
            assert_eq!(s.semantics_label(), Some("Host"));
        });
    }
}

#[test]
fn splitter_real_routed_resize_emits_typed_candidate_confirm_and_silent_host_projection() {
    let mut output = build(&format!(r#"<Splitter id="s">{PANELS}</Splitter>"#), "");
    let id = output.id("s").unwrap();
    let mut runtime = UiRuntime::new(scene(&mut output));
    runtime.update(SIZE);
    let start = inspect(runtime.scene(), id, |s| {
        let b = s.separator_bounds(0).unwrap();
        (b.min + b.max) * 0.5
    });
    runtime.pointer_moved(start);
    runtime.pointer_pressed();
    let begin = runtime.update(SIZE);
    assert_eq!(
        begin
            .actions
            .iter()
            .filter(|a| a.source == id && a.kind == UiActionKind::EditStarted)
            .count(),
        1
    );
    runtime.pointer_moved(start + Vec2::new(60., 0.));
    let moved = runtime.update(SIZE);
    let resized = moved
        .actions
        .iter()
        .filter(|a| a.source == id && a.kind == UiActionKind::Resized)
        .collect::<Vec<_>>();
    assert_eq!(resized.len(), 1);
    let UiActionValue::Splitter {
        separator,
        sizes,
        collapsed,
    } = &resized[0].value
    else {
        panic!("wrong action payload")
    };
    assert_eq!(*separator, 0);
    assert_eq!(collapsed, &[false, false]);
    assert!(sizes[0] > 240.);
    near(sizes, &inspect(runtime.scene(), id, |s| s.sizes().to_vec()));
    assert!(!moved.actions.iter().any(|a| matches!(
        a.kind,
        UiActionKind::Completed | UiActionKind::EditConfirmed
    )));
    runtime.pointer_released();
    let ended = runtime.update(SIZE);
    for kind in [UiActionKind::Completed, UiActionKind::EditConfirmed] {
        assert_eq!(
            ended
                .actions
                .iter()
                .filter(|a| a.source == id && a.kind == kind)
                .count(),
            1
        );
    }
    runtime.pointer_released();
    assert!(!runtime.update(SIZE).actions.iter().any(|a| matches!(
        a.kind,
        UiActionKind::Completed | UiActionKind::EditConfirmed
    )));
    mutate(runtime.scene_mut(), id, |s| {
        s.set_sizes(&[180., 420.]).unwrap();
    });
    near(
        &inspect(runtime.scene(), id, |s| s.sizes().to_vec()),
        &[180., 420.],
    );
    assert!(runtime.update(SIZE).actions.is_empty());
    let before = inspect(runtime.scene(), id, |s| s.sizes().to_vec());
    mutate(runtime.scene_mut(), id, |s| {
        assert!(s.set_sizes(&[20.]).is_err());
        assert!(s.set_sizes(&[f32::NAN, 20.]).is_err());
        assert!(s.set_sizes(&[-1., 20.]).is_err());
    });
    near(
        &inspect(runtime.scene(), id, |s| s.sizes().to_vec()),
        &before,
    );
}

#[test]
fn splitter_nested_content_and_lazy_candidate_use_normal_source_and_layout_contracts() {
    let registry = WidgetFactoryRegistry::new();
    let document = UiDocument::parse(r#"<Splitter id="outer" lazy="true"><SplitterPanel default-size="40%"><Splitter id="inner" orientation="vertical"><SplitterPanel><Label id="top"/></SplitterPanel><SplitterPanel><Label id="bottom"/></SplitterPanel></Splitter></SplitterPanel><SplitterPanel><Label id="other"/></SplitterPanel></Splitter>"#).unwrap();
    let report = validate_layout_document(
        &document,
        &StyleSheet::default(),
        &registry,
        &Theme::default(),
    );
    assert!(report.is_valid(), "{:?}", report.diagnostics);
    let mut output = document.build(&StyleSheet::default(), &registry).unwrap();
    assert_eq!(
        output.source_widgets().len(),
        5,
        "two Splitters and three real labels, wrappers are not factories"
    );
    let outer = output.id("outer").unwrap();
    let inner = output.id("inner").unwrap();
    let mut runtime = UiRuntime::new(scene(&mut output));
    let initial = inspect(runtime.scene(), outer, |s| {
        (s.sizes().to_vec(), s.panel(0).unwrap().bounds())
    });
    let start = inspect(runtime.scene(), outer, |s| {
        let b = s.separator_bounds(0).unwrap();
        (b.min + b.max) * 0.5
    });
    runtime.pointer_moved(start);
    runtime.pointer_pressed();
    runtime.update(SIZE);
    runtime.pointer_moved(start + Vec2::new(55., 0.));
    let moved = runtime.update(SIZE);
    assert!(
        moved
            .actions
            .iter()
            .any(|a| a.source == outer && a.kind == UiActionKind::Resized)
    );
    inspect(runtime.scene(), outer, |s| {
        near(s.sizes(), &initial.0);
        assert_eq!(s.panel(0).unwrap().bounds(), initial.1);
        assert!(s.preview_sizes().unwrap()[0] > initial.0[0]);
    });
    runtime.pointer_released();
    let done = runtime.update(SIZE);
    assert!(
        done.actions
            .iter()
            .any(|a| a.source == outer && a.kind == UiActionKind::Completed)
    );
    let width = inspect(runtime.scene(), outer, |s| s.sizes()[0]);
    assert!(width > initial.0[0]);
    inspect(runtime.scene(), inner, |s| {
        near(s.sizes(), &[120., 120.]);
        assert!((s.panel(0).unwrap().bounds().width() - width).abs() < 0.01);
    });
    let descriptor = registry.descriptor("Splitter").unwrap();
    assert_eq!(descriptor.default_binding, None);
    assert!(descriptor.binding_properties.is_empty());
    assert!(!descriptor.properties.contains(&"bind".into()));
    assert!(descriptor.actions.contains(&UiActionKind::EditCancelled));
    assert!(registry.descriptor("SplitterPanel").is_none());
    assert_eq!(
        registry
            .layout_descriptor("Splitter")
            .unwrap()
            .child_topology,
        LayoutChildTopology::SingleContentRegions(&["SplitterPanel"])
    );
}
