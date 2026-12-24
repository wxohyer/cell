use crate::widgets::widget::WidgetExt;
use super::*;
use crate::{
    BadgeRibbonPlacement, BadgeSize, DropdownPlacement, FrameRole, MenuEntry, UiFrame,
};
use crate::{FontAtlas, Theme, UiRuntime};

fn build(source: &str) -> BuildOutput {
    UiDocument::parse(source)
        .unwrap()
        .build(&StyleSheet::default(), &WidgetFactoryRegistry::new())
        .unwrap()
}

fn scene_from(output: &mut BuildOutput) -> UiScene {
    let mut root = Panel::new();
    root.set_padding(0.0);
    let mut size_box = SizeBox::new();
    size_box.set_child(output.take_root());
    root.push(size_box);
    UiScene::with_font(root, FontAtlas::default())
}

#[test]
fn one_style_field_preserves_widget_input_and_theme_ownership() {
    let mut output = build(
        r#"<VBox><Label id="label" text="hello"/><TextInput id="input" text="draft"/></VBox>"#,
    );
    let label = output.id("label").unwrap();
    let input = output.id("input").unwrap();
    let mut scene = scene_from(&mut output);
    scene.request_focus(input);
    scene.update(Vec2::new(800., 600.), Default::default());
    assert_eq!(scene.focused_widget(), Some(input));
    let focus_generation = scene.focus_generation();
    let root = scene.root().id();
    output
        .update_style_field(
            &mut scene,
            label,
            "font-size",
            StyleSource::Literal("31".into()),
        )
        .unwrap();
    assert_eq!(
        scene.with_widget(label, |w| w
            .as_any()
            .downcast_ref::<Label>()
            .unwrap()
            .style()
            .font_size),
        Some(31.)
    );
    assert_eq!(scene.root().id(), root);
    assert_eq!(scene.focused_widget(), Some(input));
    assert_eq!(scene.focus_generation(), focus_generation);
    assert_eq!(
        scene.with_widget(input, |w| w
            .as_any()
            .downcast_ref::<TextInput>()
            .unwrap()
            .text()
            .to_string()),
        Some("draft".into())
    );
    output
        .update_style_field(
            &mut scene,
            label,
            "font-size",
            StyleSource::ThemeToken("typography.title-3-size".into()),
        )
        .unwrap();
    let theme = Theme::default();
    let patches = output.prepare_theme_styles(&scene, &theme).unwrap();
    output.apply_theme_styles(&mut scene, patches);
    assert_eq!(
        output.style_source(label, "font-size"),
        StyleSource::ThemeToken("typography.title-3-size".into())
    );
    assert_eq!(
        scene.with_widget(label, |w| w
            .as_any()
            .downcast_ref::<Label>()
            .unwrap()
            .style()
            .font_size),
        Some(24.)
    );
    assert!(
        output
            .update_style_field(
                &mut scene,
                label,
                "font-size",
                StyleSource::Literal("invalid".into())
            )
            .is_err()
    );
    assert_eq!(
        scene.with_widget(label, |w| w
            .as_any()
            .downcast_ref::<Label>()
            .unwrap()
            .style()
            .font_size),
        Some(24.)
    );
    output
        .update_style_field(&mut scene, label, "font-size", StyleSource::Inherited)
        .unwrap();
    assert_eq!(
        scene.with_widget(label, |w| w
            .as_any()
            .downcast_ref::<Label>()
            .unwrap()
            .style()
            .font_size),
        Some(LabelStyle::from_theme(&theme).font_size)
    );
    let mut next_theme = Theme::light();
    next_theme.typography.text.font_size = 37.;
    let patches = output.prepare_theme_styles(&scene, &next_theme).unwrap();
    output.apply_theme_styles(&mut scene, patches);
    assert_eq!(
        scene.with_widget(label, |w| {
            let style = w.as_any().downcast_ref::<Label>().unwrap().style();
            (style.font_size, style.text_color)
        }),
        Some((37., next_theme.palette.text))
    );
}

#[test]
fn registry_owns_builtin_and_custom_widget_descriptors() {
    let mut registry = WidgetFactoryRegistry::new();
    assert!(registry.contains("Panel"));
    assert!(registry.contains("Button"));
    assert_eq!(
        registry.contains("DetailsPanel"),
        cfg!(feature = "inspector")
    );
    assert!(!registry.contains("ProductCard"));

    registry
        .register("ProductCard", |_, _| Ok(Box::new(Label::new("Product"))))
        .unwrap();
    assert!(registry.contains("ProductCard"));

    let output = UiDocument::parse("<ProductCard id=\"card\"/>")
        .unwrap()
        .build(&StyleSheet::default(), &registry)
        .unwrap();
    assert!(output.id("card").is_some());
}

#[test]
fn optional_feature_mapping_remains_available_when_widgets_are_enabled_or_disabled() {
    for (tags, feature, enabled) in [
        (
            &["BorderBeam"][..],
            "border-beam",
            cfg!(feature = "border-beam"),
        ),
        (
            &["ColorPicker"][..],
            "color-picker",
            cfg!(feature = "color-picker"),
        ),
        (
            &["DatePicker"][..],
            "date-picker",
            cfg!(feature = "date-picker"),
        ),
        (
            &["TimePicker"][..],
            "time-picker",
            cfg!(feature = "time-picker"),
        ),
        (
            &["MathFormula"][..],
            "math-formula",
            cfg!(feature = "math-formula"),
        ),
        (
            &["Inspector", "DetailsPanel"][..],
            "inspector",
            cfg!(feature = "inspector"),
        ),
        (
            &["Window"][..],
            "floating-window",
            cfg!(feature = "floating-window"),
        ),
        (
            &["Retainer", "RetainerPanel"][..],
            "retainer",
            cfg!(feature = "retainer"),
        ),
        (
            &["Descriptions"][..],
            "descriptions",
            cfg!(feature = "descriptions"),
        ),
    ] {
        for tag in tags {
            assert_eq!(WidgetFactoryRegistry::optional_feature(tag), Some(feature));
            assert_eq!(
                WidgetFactoryRegistry::unavailable_feature(tag),
                (!enabled).then_some(feature),
            );
        }
    }
    for tag in ["Panel", "Button", "ProductCard", "Unknown"] {
        assert_eq!(WidgetFactoryRegistry::optional_feature(tag), None);
        assert_eq!(WidgetFactoryRegistry::unavailable_feature(tag), None);
    }
}

#[test]
fn application_layer_host_builds_one_content_tree_and_global_overlays() {
    let mut output = build(
        r#"
            <ApplicationLayerHost id="root-layers">
              <Content><Panel id="content"/></Content>
              <GlobalOverlays>
                <Modal id="project-modal" open="false"><Button text="Confirm"/></Modal>
              </GlobalOverlays>
            </ApplicationLayerHost>
            "#,
    );
    assert!(output.id("content").is_some());
    assert!(output.id("project-modal").is_some());
    let root = output.take_root();
    let host = root
        .as_any()
        .downcast_ref::<ApplicationLayerHost>()
        .unwrap();
    assert_eq!(host.global_overlays().len(), 1);
}

#[test]
fn application_layer_host_rejects_flow_widgets_in_global_overlays() {
    let document = UiDocument::parse(
        r#"
            <ApplicationLayerHost>
              <Content><Panel/></Content>
              <GlobalOverlays><Button text="Wrong"/></GlobalOverlays>
            </ApplicationLayerHost>
            "#,
    )
    .unwrap();
    let error = document
        .build(&StyleSheet::default(), &WidgetFactoryRegistry::new())
        .err()
        .expect("flow widget must be rejected from GlobalOverlays");
    assert!(error.to_string().contains("LayoutParticipation::Overlay"));
}

#[test]
fn label_accepts_css_font_family_fallback_stack() {
    let document = UiDocument::parse(r#"<Label id="localized">中文 Text</Label>"#).unwrap();
    let style = StyleSheet::parse(
        r#"Label { font-family: "PingFang SC", "Microsoft YaHei UI", system-ui, sans-serif; }"#,
    )
    .unwrap();
    let mut output = document
        .build(&style, &WidgetFactoryRegistry::new())
        .unwrap();
    let root = output.take_root();
    let label = root.as_any().downcast_ref::<Label>().unwrap();
    let families = label.style().font_families.as_ref().unwrap();
    assert_eq!(families.families().len(), 4);
    assert_eq!(
        families.families()[0],
        crate::FontFamily::named("PingFang SC")
    );
}

#[test]
fn registry_exposes_complete_deterministic_builtin_schema() {
    let registry = WidgetFactoryRegistry::new();
    let descriptors = registry.descriptors();
    let optional_counts = [
        (cfg!(feature = "border-beam"), 1),
        (cfg!(feature = "color-picker"), 1),
        (cfg!(feature = "date-picker"), 1),
        (cfg!(feature = "time-picker"), 1),
        (cfg!(feature = "math-formula"), 1),
        (cfg!(feature = "inspector"), 2),
        (cfg!(feature = "floating-window"), 1),
        (cfg!(feature = "retainer"), 2),
        (cfg!(feature = "descriptions"), 1),
    ];
    let enabled_optional: usize = optional_counts
        .into_iter()
        .filter(|(enabled, _)| *enabled)
        .map(|(_, count)| count)
        .sum();
    assert_eq!(descriptors.len(), 57 + enabled_optional);
    #[cfg(feature = "border-beam")]
    {
        let beam = registry.descriptor("BorderBeam").unwrap();
        assert_eq!(beam.default_binding, None);
        assert!(beam.binding_properties.is_empty());
        assert!(beam.actions.is_empty());
        assert_eq!(beam.child_policy, WidgetChildPolicy::Single);
    }
    let splitter = registry.descriptor("Splitter").unwrap();
    assert_eq!(splitter.default_binding, None);
    assert!(splitter.binding_properties.is_empty());
    assert_eq!(splitter.child_policy, WidgetChildPolicy::Multiple);
    assert!(splitter.actions.contains(&UiActionKind::Resized));
    assert!(descriptors.windows(2).all(|pair| pair[0].tag < pair[1].tag));
    assert!(descriptors.iter().all(|descriptor| descriptor.builtin));
    assert!(
        descriptors
            .iter()
            .all(|descriptor| !descriptor.style_properties.is_empty())
    );

    let button = registry.descriptor("Button").unwrap();
    assert_eq!(button.default_binding, Some(BindingProperty::Text));
    assert_eq!(button.binding_properties, vec![BindingProperty::Text]);
    assert!(
        button
            .properties
            .iter()
            .any(|property| property == "on-click")
    );
    #[cfg(feature = "math-formula")]
    {
        let formula = registry.descriptor("MathFormula").unwrap();
        assert_eq!(formula.default_binding, Some(BindingProperty::Text));
        assert_eq!(formula.binding_properties, vec![BindingProperty::Text]);
        assert_eq!(formula.child_policy, WidgetChildPolicy::None);
        assert!(formula.actions.is_empty());
    }
    let typography = registry.descriptor("Typography").unwrap();
    assert_eq!(typography.default_binding, Some(BindingProperty::Text));
    assert!(
        typography
            .style_properties
            .iter()
            .any(|property| property == "line-height")
    );
    assert_eq!(button.actions, vec![UiActionKind::Activated]);
    let auto_complete = registry.descriptor("AutoComplete").unwrap();
    assert_eq!(auto_complete.default_binding, Some(BindingProperty::Text));
    assert!(
        auto_complete
            .actions
            .contains(&UiActionKind::SelectionChanged)
    );
    assert_eq!(button.child_policy, WidgetChildPolicy::None);

    assert_eq!(
        registry.descriptor("Panel").unwrap().child_policy,
        WidgetChildPolicy::Multiple
    );
    assert_eq!(
        registry.descriptor("Frame").unwrap().child_policy,
        WidgetChildPolicy::Single
    );
    assert_eq!(
        registry.descriptor("Collapse").unwrap().child_policy,
        WidgetChildPolicy::KeyedMultiple
    );
    let drawer = registry.descriptor("Drawer").unwrap();
    assert_eq!(drawer.child_policy, WidgetChildPolicy::Single);
    assert_eq!(drawer.actions, vec![UiActionKind::Closed]);
}

#[test]
fn custom_descriptor_preserves_editor_contract() {
    let mut registry = WidgetFactoryRegistry::new();
    let descriptor = WidgetDescriptor {
        tag: "ProductCard".into(),
        default_binding: Some(BindingProperty::Text),
        binding_properties: vec![BindingProperty::Text],
        properties: vec!["title".into(), "price".into()],
        style_properties: vec!["background".into()],
        actions: vec![UiActionKind::Activated],
        child_policy: WidgetChildPolicy::OptionalSingle,
        builtin: true,
    };
    registry
        .register_bindable_descriptor(descriptor, label_binding(), |_, _| {
            Ok(Box::new(Label::new("Product")))
        })
        .unwrap();

    let descriptor = registry.descriptor("ProductCard").unwrap();
    assert!(!descriptor.builtin);
    assert_eq!(descriptor.default_binding, Some(BindingProperty::Text));
    assert_eq!(descriptor.properties, vec!["title", "price"]);
    assert_eq!(descriptor.actions, vec![UiActionKind::Activated]);
    assert_eq!(descriptor.child_policy, WidgetChildPolicy::OptionalSingle);
}

#[test]
fn custom_binding_uses_the_registered_adapter_without_builder_type_branches() {
    let mut registry = WidgetFactoryRegistry::new();
    let mut descriptor = WidgetDescriptor::custom("ProductTitle");
    descriptor.default_binding = Some(BindingProperty::Text);
    descriptor.binding_properties = vec![BindingProperty::Text];
    registry
        .register_bindable_descriptor(descriptor, label_binding(), |_, _| {
            Ok(Box::new(Label::new("initial")))
        })
        .unwrap();

    let document = UiDocument::parse(r#"<ProductTitle id="title" bind="product.title"/>"#).unwrap();
    let mut output = document.build(&StyleSheet::default(), &registry).unwrap();
    let title = output.id("title").unwrap();
    let mut scene = scene_from(&mut output);
    assert!(output.apply_bindings(
        &mut scene,
        &BTreeMap::from([("product.title".into(), UiValue::Text("Updated".into()))])
    ));
    assert_eq!(
        scene
            .with_widget(title, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Label>()
                    .map(|label| label.text().to_owned())
            })
            .flatten(),
        Some("Updated".into())
    );
}

#[test]
fn custom_composite_builds_children_through_the_shared_context() {
    let mut registry = WidgetFactoryRegistry::new();
    let mut descriptor = WidgetDescriptor::custom("ProductStack");
    descriptor.child_policy = WidgetChildPolicy::Multiple;
    registry
        .register_composite_descriptor(descriptor, |context, element, _| {
            let mut panel = Panel::new();
            panel.set_padding(0.0);
            for child in &element.children {
                panel.add_child(context.build_widget(child)?);
            }
            Ok(Box::new(panel))
        })
        .unwrap();

    let document = UiDocument::parse(
        r#"<ProductStack id="stack"><Label id="first"/><Label id="second"/></ProductStack>"#,
    )
    .unwrap();
    let output = document.build(&StyleSheet::default(), &registry).unwrap();
    assert!(output.id("stack").is_some());
    assert!(output.id("first").is_some());
    assert!(output.id("second").is_some());
}

#[test]
fn registry_rejects_duplicate_tags_and_binding_metadata_without_adapter() {
    let mut registry = WidgetFactoryRegistry::new();
    assert!(
        registry
            .register("Button", |_, _| Ok(Box::new(Label::new("x"))))
            .is_err()
    );

    let mut descriptor = WidgetDescriptor::custom("BrokenBinding");
    descriptor.default_binding = Some(BindingProperty::Text);
    descriptor.binding_properties = vec![BindingProperty::Text];
    assert!(
        registry
            .register_descriptor(descriptor, |_, _| Ok(Box::new(Label::new("x"))))
            .is_err()
    );
}

#[test]
fn descriptor_child_policy_is_enforced_before_factory_execution() {
    let registry = WidgetFactoryRegistry::new();
    let error = UiDocument::parse("<Button><Label/></Button>")
        .unwrap()
        .build(&StyleSheet::default(), &registry)
        .err()
        .expect("button child must be rejected");
    assert!(error.to_string().contains("accepts no children"));

    let error = UiDocument::parse("<Frame/>")
        .unwrap()
        .build(&StyleSheet::default(), &registry)
        .err()
        .expect("frame content is required");
    assert!(error.to_string().contains("exactly one child"));
}

#[test]
fn builds_managed_frame_with_margins_shadow_and_clip() {
    let mut output = build(
        r##"
            <Frame frame-role="surface" padding="4 8 6 10" outer-margin="3 5"
                   background="#112233" border-color="#445566" border-width="2"
                   corner-radius="7" shadow-color="#00000080" shadow-offset="2 4"
                   shadow-blur="12" shadow-spread="1" clip-content="true">
              <Label text="Content"/>
            </Frame>
            "##,
    );
    let root = output.take_root();
    let frame = root
        .as_any()
        .downcast_ref::<FrameContainer>()
        .expect("frame root");

    assert_eq!(frame.role(), Some(FrameRole::Surface));
    assert_eq!(frame.clip(), FrameClip::FillRect);
    assert_eq!(
        frame.frame().inner_margin(),
        Margin::new(10.0, 8.0, 4.0, 6.0)
    );
    assert_eq!(frame.frame().outer_margin(), Margin::symmetric(5.0, 3.0));
    assert_eq!(frame.frame().shadow().blur, 12.0);
    assert_eq!(frame.frame().shadow().offset, Vec2::new(2.0, 4.0));
}

#[test]
fn builds_named_nine_slice_frame_brush() {
    let mut atlas = crate::UiTextureAtlas::new(32, 32);
    let handle = atlas.insert_rgba8(16, 16, &[255; 16 * 16 * 4]);
    let mut registry = WidgetFactoryRegistry::new();
    registry.set_image_resource(
        "panel-skin",
        DeclarativeImageResource {
            handle,
            size: Vec2::new(16.0, 16.0),
            sdf_distance_range: None,
        },
    );
    let document = UiDocument::parse(
        r##"
            <Frame background-image="panel-skin" nine-slice="4" image-tint="#ccddee"
                   fill-center="false"><Label text="Content"/></Frame>
            "##,
    )
    .unwrap();
    let mut output = document.build(&StyleSheet::default(), &registry).unwrap();
    let root = output.take_root();
    let frame = root
        .as_any()
        .downcast_ref::<FrameContainer>()
        .expect("frame root");
    let FrameBrush::NineSlice(brush) = frame.frame().brush() else {
        panic!("nine-slice brush expected");
    };
    assert_eq!(brush.image, handle);
    assert_eq!(brush.slice.left, 4.0);
    assert!(!brush.slice.fill_center);
}

#[test]
fn builds_sdf_frame_brush_from_resource_metadata() {
    let mut atlas = crate::UiTextureAtlas::new(32, 32);
    let handle = atlas.insert_sdf_rgba8(16, 16, &[128; 16 * 16 * 4], 10.0);
    let mut registry = WidgetFactoryRegistry::new();
    registry.set_image_resource(
        "sdf-panel",
        DeclarativeImageResource {
            handle,
            size: Vec2::new(16.0, 16.0),
            sdf_distance_range: Some(10.0),
        },
    );
    let document = UiDocument::parse(
        r##"
            <Frame background-image="sdf-panel" nine-slice="4" sdf-fill="#112233"
                   sdf-stroke-color="#abcdef" sdf-stroke-width="2"
                   sdf-glow-color="#33669980" sdf-glow-width="6">
              <Label text="Content"/>
            </Frame>
            "##,
    )
    .unwrap();
    let mut output = document.build(&StyleSheet::default(), &registry).unwrap();
    let root = output.take_root();
    let frame = root
        .as_any()
        .downcast_ref::<FrameContainer>()
        .expect("frame root");
    let FrameBrush::SdfNineSlice(brush) = frame.frame().brush() else {
        panic!("SDF brush expected");
    };
    assert_eq!(brush.distance_range, 10.0);
    assert_eq!(brush.stroke.unwrap().width, 2.0);
    assert_eq!(brush.glow.unwrap().width, 6.0);
}

#[test]
fn builds_mvp_layout_and_indexes_ids() {
    let mut output = build(
        r#"
            <DockPanel id="shell" padding="0">
              <Top size="40"><HBox><Button id="save" text="Save" on-click="save"/></HBox></Top>
              <Left size="180"><VBox><Label text="Assets"/></VBox></Left>
              <Center><GridPanel><InputNumber id="height" row="0" column="1"/></GridPanel></Center>
            </DockPanel>
            "#,
    );
    assert!(output.id("shell").is_some());
    let save = output.id("save").unwrap();
    assert_eq!(output.commands().command_for(save), Some("save"));
    let scene = scene_from(&mut output);
    let mut runtime = UiRuntime::new(scene);
    let mesh = runtime.render(Vec2::new(800.0, 600.0));
    assert!(!mesh.vertices.is_empty() || !mesh.glyphs.is_empty());
}

#[test]
fn builds_dock_splitter_visual_and_hit_width_independently() {
    let mut output = build(
        r#"
            <DockPanel splitter-size="1" splitter-highlight-size="4" splitter-hit-extend="5">
              <Left size="180" resizable="true"><Label text="Side"/></Left>
              <Center><Label text="Content"/></Center>
            </DockPanel>
            "#,
    );
    let root = output.take_root();
    let dock = root
        .as_any()
        .downcast_ref::<DockPanel>()
        .expect("dock root");
    assert_eq!(dock.style().splitter_size, 1.0);
    assert_eq!(dock.style().splitter_highlight_size, 4.0);
    assert_eq!(dock.style().splitter_hit_extend, 5.0);
}

#[test]
fn builds_hidden_tab_view_with_stable_selected_key() {
    let mut output = build(
        r#"
            <TabView tab-bar="hidden" selected-key="search">
              <Tab key="explorer" title="Explorer"><Label text="Files"/></Tab>
              <Tab key="search" title="Search"><Label text="Results"/></Tab>
            </TabView>
            "#,
    );
    let root = output.take_root();
    let tabs = root
        .as_any()
        .downcast_ref::<TabView>()
        .expect("tab view root");
    assert_eq!(tabs.tab_bar_visibility(), TabBarVisibility::Hidden);
    assert_eq!(tabs.active_key(), Some("search"));
}

#[test]
fn rejects_duplicate_declarative_tab_keys() {
    let source = r#"
            <TabView>
              <Tab key="same" title="One"><Label text="One"/></Tab>
              <Tab key="same" title="Two"><Label text="Two"/></Tab>
            </TabView>
            "#;
    let error = match UiDocument::parse(source)
        .unwrap()
        .build(&StyleSheet::default(), &WidgetFactoryRegistry::new())
    {
        Ok(_) => panic!("duplicate keys must fail"),
        Err(error) => error,
    };
    assert!(error.to_string().contains("duplicate Tab key 'same'"));
}

#[cfg(feature = "retainer")]
#[test]
fn builds_retainer_with_indexed_content() {
    let mut output = build(
        r#"
            <Retainer id="preview-cache" clip-content="true">
              <Label id="preview-label" text="Cached preview"/>
            </Retainer>
            "#,
    );
    assert!(output.id("preview-cache").is_some());
    assert!(output.id("preview-label").is_some());
    let scene = scene_from(&mut output);
    let retainer = scene
        .widget(output.id("preview-cache").unwrap())
        .and_then(|widget| widget.as_any().downcast_ref::<RetainerPanel>())
        .expect("retainer exists");
    assert!(retainer.clip_content());
}

#[test]
fn builds_badge_count_status_and_wrapped_content() {
    let styles =
        StyleSheet::parse(".inbox-badge { color: #eb5d64; text-color: #ffffff; dot-size: 8; }")
            .unwrap();
    let mut output = UiDocument::parse(
        r#"
            <HBox>
              <Badge id="inbox" class="inbox-badge" count="128" overflow-count="99"
                     size="small" offset="4 -2">
                <Button id="inbox-button" text="Inbox"/>
              </Badge>
              <Badge id="health" status="success" text="Ready"/>
              <BadgeRibbon id="promo" text="NEW" placement="start">
                <Button id="promo-content" text="Feature"/>
              </BadgeRibbon>
            </HBox>
            "#,
    )
    .unwrap()
    .build(&styles, &WidgetFactoryRegistry::new())
    .unwrap();

    let inbox_id = output.id("inbox").unwrap();
    let health_id = output.id("health").unwrap();
    let promo_id = output.id("promo").unwrap();
    assert!(output.id("inbox-button").is_some());
    assert!(output.id("promo-content").is_some());
    let scene = scene_from(&mut output);
    let inbox = scene
        .widget(inbox_id)
        .and_then(|widget| widget.as_any().downcast_ref::<Badge>())
        .expect("count Badge exists");
    assert_eq!(inbox.display_text().as_deref(), Some("99+"));
    assert_eq!(inbox.size(), BadgeSize::Small);
    assert_eq!(inbox.offset(), Vec2::new(4.0, -2.0));
    assert!(inbox.content().is_some());

    let health = scene
        .widget(health_id)
        .and_then(|widget| widget.as_any().downcast_ref::<Badge>())
        .expect("status Badge exists");
    assert_eq!(
        health.indicator(),
        crate::widgets::BadgeIndicator::Status(BadgeStatus::Success)
    );
    assert_eq!(health.status_text(), "Ready");

    let promo = scene
        .widget(promo_id)
        .and_then(|widget| widget.as_any().downcast_ref::<BadgeRibbon>())
        .expect("BadgeRibbon exists");
    assert_eq!(promo.text(), "NEW");
    assert_eq!(promo.placement(), BadgeRibbonPlacement::Start);
}

#[test]
fn badge_default_binding_updates_count() {
    let mut output = build(r#"<Badge id="count" count="1" bind="inbox.unread"/>"#);
    let badge_id = output.id("count").unwrap();
    let mut scene = scene_from(&mut output);
    let values = BTreeMap::from([("inbox.unread".into(), UiValue::Number(23.0))]);

    assert!(output.apply_bindings(&mut scene, &values));
    let badge = scene
        .widget(badge_id)
        .and_then(|widget| widget.as_any().downcast_ref::<Badge>())
        .unwrap();
    assert_eq!(badge.count(), Some(23));
    assert_eq!(badge.display_text().as_deref(), Some("23"));
}

#[test]
fn builds_navigation_menu_from_xml() {
    let styles = StyleSheet::parse(
        ".main-menu { background: #001529; color: #ffffff; selected-background: #1677ff; }",
    )
    .unwrap();
    let mut output = UiDocument::parse(
        r#"
            <Menu id="navigation" class="main-menu" mode="inline" selected-key="home">
              <MenuItem key="home" label="首页" icon="⌂"/>
              <SubMenu key="assets" label="素材" open="true">
                <MenuItem key="models" label="模型" extra="⌘M"/>
                <MenuItem key="delete" label="删除" danger="true"/>
              </SubMenu>
              <MenuDivider/>
              <MenuGroup label="系统">
                <MenuItem key="settings" label="设置" disabled="true"/>
              </MenuGroup>
            </Menu>
            "#,
    )
    .unwrap()
    .build(&styles, &WidgetFactoryRegistry::new())
    .unwrap();

    assert!(output.id("navigation").is_some());
    let root = output.take_root();
    let menu = root
        .as_any()
        .downcast_ref::<Menu>()
        .expect("Menu XML should build a Menu widget");
    assert_eq!(menu.mode(), MenuMode::Inline);
    assert_eq!(menu.selected_key(), Some("home"));
    assert_eq!(menu.entries().len(), 4);
    assert_eq!(menu.style().background, Color32::from_rgb(0, 21, 41));
}

#[test]
fn builds_list_view_with_secondary_text_selection_and_disabled_item() {
    let mut output = build(
        r#"
            <ListView id="events" selected="print">
              <ListItem key="begin" label="BeginPlay" secondary="事件"/>
              <ListItem key="print" label="Print String" secondary="工具"/>
              <ListItem key="disabled" label="Unavailable" disabled="true"/>
            </ListView>
            "#,
    );
    let root = output.take_root();
    let list = root
        .as_any()
        .downcast_ref::<ListView>()
        .expect("ListView XML should build a ListView widget");
    assert_eq!(list.items().len(), 3);
    assert_eq!(list.items()[0].secondary.as_deref(), Some("事件"));
    assert_eq!(list.selected(), Some(list.items()[1].id));
    assert!(!list.items()[2].enabled);
}

#[test]
fn rejects_duplicate_list_item_keys() {
    let document = UiDocument::parse(
        r#"
            <ListView>
              <ListItem key="same" label="One"/>
              <ListItem key="same" label="Two"/>
            </ListView>
            "#,
    )
    .unwrap();
    let error = document
        .build(&StyleSheet::default(), &WidgetFactoryRegistry::new())
        .err()
        .expect("duplicate ListItem keys must fail");
    assert!(error.to_string().contains("duplicate ListItem key 'same'"));
}

#[test]
fn unstyled_declarative_widgets_remain_theme_managed() {
    let mut switch_output = build(r#"<Switch/>"#);
    let mut switch = switch_output.take_root();
    switch.apply_theme(&Theme::light());
    assert_eq!(
        switch
            .as_any()
            .downcast_ref::<Switch>()
            .unwrap()
            .style()
            .background_on,
        Theme::light().palette.accent
    );

    let mut list_output = build(r#"<ListView><ListItem key="one" label="One"/></ListView>"#);
    let mut list = list_output.take_root();
    list.apply_theme(&Theme::light());
    assert_eq!(
        list.as_any()
            .downcast_ref::<ListView>()
            .unwrap()
            .style()
            .background,
        Some(Theme::light().palette.field)
    );

    let mut segmented_output =
        build(r#"<SegmentedControl><Item text="One"/><Item text="Two"/></SegmentedControl>"#);
    let mut segmented = segmented_output.take_root();
    segmented.apply_theme(&Theme::light());
    assert_eq!(
        segmented
            .as_any()
            .downcast_ref::<SegmentedControl>()
            .unwrap()
            .style()
            .background,
        crate::style::color_from_srgb(245, 245, 245)
    );

    let mut tabs_output =
        build(r#"<TabView><Tab key="one" title="One"><Label>Body</Label></Tab></TabView>"#);
    let mut tabs = tabs_output.take_root();
    tabs.apply_theme(&Theme::light());
    assert_eq!(
        tabs.as_any()
            .downcast_ref::<TabView>()
            .unwrap()
            .style()
            .active_tab_color,
        Theme::light().palette.elevated
    );
}

#[test]
fn builds_antd_normalized_typography_from_xml_and_css() {
    let styles =
        StyleSheet::parse(".lead { line-height: 1.8; color: #52c41a; margin-bottom: 12; }")
            .unwrap();
    let mut output = UiDocument::parse(
        r#"<Typography id="lead" class="lead" variant="title" level="2"
                            type="success" underline="true" strong="true" copyable="true"
                            ellipsis="true" ellipsis-rows="2" expandable="true">
                 EUI Typography
               </Typography>"#,
    )
    .unwrap()
    .build(&styles, &WidgetFactoryRegistry::new())
    .unwrap();
    let root = output.take_root();
    let typography = root
        .as_any()
        .downcast_ref::<Typography>()
        .expect("Typography XML should build Typography");
    assert_eq!(typography.variant(), TypographyVariant::Title(2));
    assert_eq!(typography.tone(), TypographyTone::Success);
    assert!(typography.decorations().underline);
    assert!(typography.decorations().strong);
    assert!(typography.copyable().is_some());
    assert_eq!(typography.ellipsis().unwrap().rows, 2);
    assert!(typography.ellipsis().unwrap().expandable);
    assert_eq!(typography.style().font_size, 30.0);
    assert_eq!(typography.style().line_height, 1.8);
    assert_eq!(typography.style().margin_bottom, 12.0);
    assert_eq!(
        typography.style().color,
        crate::color_from_srgb(0x52, 0xc4, 0x1a)
    );
}

#[test]
fn builds_dropdown_from_xml() {
    let styles = StyleSheet::parse(
            ".command-dropdown { popup-background: #001529; popup-color: #ffffff; popup-min-width: 188; }",
        )
        .unwrap();
    let mut output = UiDocument::parse(
        r#"
            <Dropdown id="export-menu" class="command-dropdown" label="导出"
                      trigger="click" placement="bottom-right" arrow="true">
              <MenuItem key="export.image" label="导出图片" extra="⌘E"/>
              <MenuItem key="export.pdf" label="导出 PDF"/>
              <MenuDivider/>
              <MenuItem key="export.clear" label="清除记录" danger="true"/>
            </Dropdown>
            "#,
    )
    .unwrap()
    .build(&styles, &WidgetFactoryRegistry::new())
    .unwrap();

    assert!(output.id("export-menu").is_some());
    let root = output.take_root();
    let dropdown = root
        .as_any()
        .downcast_ref::<Dropdown>()
        .expect("Dropdown XML should build a Dropdown widget");
    assert_eq!(dropdown.label(), "导出");
    assert_eq!(dropdown.trigger(), DropdownTrigger::Click);
    assert_eq!(dropdown.placement(), DropdownPlacement::BottomRight);
    assert_eq!(dropdown.menu().entries().len(), 4);
    assert_eq!(
        dropdown.menu().style().background,
        Color32::from_rgb(0, 21, 41)
    );
    assert_eq!(dropdown.style().popup_min_width, 188.0);
}

#[test]
fn builds_context_menu_with_disabled_items_and_theme_ownership() {
    let mut output = build(
        r#"<ContextMenu id="menu" open="true"><MenuItem label="Open"/><MenuItem label="Disabled" disabled="true"/></ContextMenu>"#,
    );
    let id = output.id("menu").unwrap();
    let mut scene = scene_from(&mut output);
    let menu = scene
        .widget(id)
        .and_then(|widget| widget.as_any().downcast_ref::<ContextMenu>())
        .unwrap();
    assert!(menu.is_visible());
    assert_eq!(menu.items().len(), 2);
    assert!(!menu.items()[1].enabled);

    scene.set_theme(Theme::light()).unwrap();
    let menu = scene
        .widget(id)
        .and_then(|widget| widget.as_any().downcast_ref::<ContextMenu>())
        .unwrap();
    assert_eq!(menu.style().background, Theme::light().palette.elevated);
}

#[test]
fn builds_drawer_with_content_placement_and_style() {
    let styles = StyleSheet::parse(
        ".details { background: #1a2028; mask-color: #00000073; content-padding: 18 20; }",
    )
    .unwrap();
    let mut output = UiDocument::parse(
        r#"
            <Drawer id="details" class="details" title="Details" placement="left"
                    size="large" open="true" mask="true" keyboard="true">
              <VBox><TextInput id="drawer-input"/></VBox>
            </Drawer>
            "#,
    )
    .unwrap()
    .build(&styles, &WidgetFactoryRegistry::new())
    .unwrap();

    assert!(output.id("details").is_some());
    assert!(output.id("drawer-input").is_some());
    let root = output.take_root();
    let drawer = root
        .as_any()
        .downcast_ref::<Drawer>()
        .expect("Drawer XML should build a Drawer widget");
    assert_eq!(drawer.title(), "Details");
    assert_eq!(drawer.placement(), DrawerPlacement::Left);
    assert_eq!(drawer.size(), Drawer::LARGE_SIZE);
    assert!(drawer.is_open());
    assert!(drawer.is_masked());
    assert_eq!(drawer.style().background, Color32::from_rgb(26, 32, 40));
    assert_eq!(drawer.style().content_padding, Vec2::new(20.0, 18.0));
}

#[test]
fn builds_text_input_state_attributes() {
    let mut output =
        build(r#"<TextInput id="name" text="Cell" read-only="true" error="名称已存在"/>"#);
    let root = output.take_root();
    let input = root
        .as_any()
        .downcast_ref::<TextInput>()
        .expect("TextInput XML should build a TextInput widget");
    assert!(input.is_read_only());
    assert!(input.is_enabled());
    assert_eq!(input.error(), Some("名称已存在"));
}

#[test]
fn builds_auto_complete_with_free_text_and_options() {
    let mut output = build(
        r#"
            <AutoComplete id="command" text="render." placeholder="输入命令"
                          select-on-enter="false" bind="console.command">
              <Option value="render.fov" label="render.fov" secondary="Number"/>
              <Option value="render.vsync" label="render.vsync" secondary="Boolean"/>
            </AutoComplete>
            "#,
    );
    let id = output.id("command").unwrap();
    let mut scene = scene_from(&mut output);
    let input = scene
        .widget(id)
        .and_then(|widget| widget.as_any().downcast_ref::<AutoComplete>())
        .unwrap();
    assert_eq!(input.text(), "render.");
    assert_eq!(input.options().len(), 2);
    assert!(!input.select_on_enter());

    let values = BTreeMap::from([("console.command".into(), UiValue::Text("ui.frame".into()))]);
    assert!(output.apply_bindings(&mut scene, &values));
    let input = scene
        .widget(id)
        .and_then(|widget| widget.as_any().downcast_ref::<AutoComplete>())
        .unwrap();
    assert_eq!(input.text(), "ui.frame");
}

#[cfg(feature = "inspector")]
#[test]
fn builds_tree_view_and_inspector_from_xml() {
    let mut output = build(
        r##"
            <DockPanel>
              <Left size="220">
                <TreeView id="hierarchy" compact="true" indent="18" indent-guide-color="#334455"
                          indent-guide-width="1.5" toggle-size="15"
                          toggle-color="#778899" toggle-stroke-width="1.25">
                  <TreeNode key="canvas" label="Canvas" icon="◇" secondary="Root"
                            badge="1" tooltip="Canvas root" expanded="true">
                    <TreeNode label="Button"/>
                  </TreeNode>
                </TreeView>
              </Left>
              <Center>
                <Inspector id="details" title="Inspector" subtitle="Selected widget"
                           search="layout" filter="favorites"
                           show-advanced="true" locked="true">
                  <InspectorCategory key="layout" label="布局">
                    <InspectorProperty key="layout.position" label="位置"
                      type="vector2" value="12 24" default="0 0" favorite="true"/>
                  </InspectorCategory>
                </Inspector>
              </Center>
            </DockPanel>
            "##,
    );
    let hierarchy = output.id("hierarchy").unwrap();
    let details = output.id("details").unwrap();
    let scene = scene_from(&mut output);
    let tree = scene
        .widget(hierarchy)
        .unwrap()
        .as_any()
        .downcast_ref::<TreeView>()
        .unwrap();
    assert_eq!(tree.roots().len(), 1);
    assert_eq!(tree.roots()[0].children.len(), 1);
    assert_eq!(tree.roots()[0].key, "canvas");
    assert_eq!(tree.roots()[0].secondary.as_deref(), Some("Root"));
    assert_eq!(tree.roots()[0].badge.as_deref(), Some("1"));
    assert_eq!(tree.roots()[0].tooltip.as_deref(), Some("Canvas root"));
    assert!(tree.style().compact_indicators);
    assert_eq!(tree.style().row_height, 22.0);
    assert_eq!(tree.style().icon_gap, 4.0);
    assert_eq!(tree.style().indent, 18.0);
    assert_eq!(
        tree.style().indent_guide_color,
        Color32::from_rgb(51, 68, 85)
    );
    assert_eq!(tree.style().indent_guide_stroke_width, 1.5);
    assert_eq!(tree.style().toggle_size, 15.0);
    assert_eq!(
        tree.style().toggle_icon_color,
        Color32::from_rgb(119, 136, 153)
    );
    assert_eq!(tree.style().toggle_stroke_width, 1.25);
    assert!(matches!(
        tree.roots()[0].icon,
        Some(crate::widgets::TreeNodeIcon::Glyph(ref icon)) if icon == "◇"
    ));
    let inspector = scene
        .widget(details)
        .unwrap()
        .as_any()
        .downcast_ref::<Inspector>()
        .unwrap();
    assert_eq!(inspector.search_query(), "layout");
    assert_eq!(
        inspector.filter(),
        crate::widgets::InspectorFilter::Favorites
    );
    assert!(inspector.show_advanced());
    assert!(inspector.is_locked());
    assert_eq!(inspector.categories_len(), 1);
    assert_eq!(inspector.visible_property_count(), 1);
}

#[test]
fn applies_and_captures_number_binding() {
    let mut output =
        build(r#"<Panel><InputNumber id="height" bind="floor.height" value="120"/></Panel>"#);
    let input_id = output.id("height").unwrap();
    let mut scene = scene_from(&mut output);
    let mut values = BTreeMap::from([("floor.height".into(), UiValue::Number(2800.0))]);
    assert!(output.apply_bindings(&mut scene, &values));
    let input = scene
        .widget(input_id)
        .unwrap()
        .as_any()
        .downcast_ref::<InputNumber>()
        .unwrap();
    assert_eq!(input.value(), 2800.0);

    let mut frame = UiFrame::default();
    frame.actions.push(
        crate::widgets::UiAction::new(input_id, UiActionKind::ValueChanged)
            .with_value(crate::widgets::UiActionValue::Number(3000.0)),
    );
    assert!(output.capture_bindings(&scene, &frame, &mut values));
    assert_eq!(values["floor.height"], UiValue::Number(3000.0));
}

#[test]
fn declarative_slider_applies_its_declared_step_disabled_and_theme_contract() {
    let mut output =
        build(r#"<Slider id="gain" min="0" max="10" value="3" step="2" disabled="true"/>"#);
    let id = output.id("gain").unwrap();
    let mut scene = scene_from(&mut output);
    let slider = scene
        .widget(id)
        .and_then(|widget| widget.as_any().downcast_ref::<Slider>())
        .unwrap();
    assert_eq!(slider.value(), 4.0);
    assert!(!WidgetExt::is_enabled(slider));

    scene.set_theme(Theme::light()).unwrap();
    let slider = scene
        .widget(id)
        .and_then(|widget| widget.as_any().downcast_ref::<Slider>())
        .unwrap();
    assert_eq!(
        slider.style().fill_color,
        crate::SliderStyle::from_theme(&Theme::light()).fill_color
    );
}

#[test]
fn declarative_checkbox_switch_and_radio_share_checked_binding_contract() {
    let mut output = build(
        r#"<VBox><Checkbox id="check" text="Check" bind="demo.check"/><Switch id="switch" size="small" checked-text="开" unchecked-text="关" bind="demo.switch"/><RadioButton id="radio" text="Radio" bind="demo.radio"/></VBox>"#,
    );
    let check = output.id("check").unwrap();
    let radio = output.id("radio").unwrap();
    let switch = output.id("switch").unwrap();
    let mut scene = scene_from(&mut output);
    let values = BTreeMap::from([
        ("demo.check".into(), UiValue::Bool(true)),
        ("demo.radio".into(), UiValue::Bool(true)),
        ("demo.switch".into(), UiValue::Bool(true)),
    ]);
    assert!(output.apply_bindings(&mut scene, &values));
    assert!(
        scene
            .widget(switch)
            .unwrap()
            .as_any()
            .downcast_ref::<Switch>()
            .unwrap()
            .checked()
    );
    assert!(
        scene
            .update(Vec2::new(400., 200.), Default::default())
            .actions
            .is_empty(),
        "model projection must stay silent"
    );
    let mut values = values;
    let frame = scene.update_with_semantics_action(
        Vec2::new(400., 200.),
        crate::UiInput {
            window_focused: Some(true),
            ..Default::default()
        },
        crate::SemanticsActionRequest {
            target: switch,
            action: crate::SemanticsAction::Activate,
        },
    );
    assert_eq!(frame.actions.len(), 1);
    assert_eq!(frame.actions[0].value, crate::UiActionValue::Bool(false));
    assert!(output.capture_bindings(&scene, &frame, &mut values));
    assert_eq!(values["demo.switch"], UiValue::Bool(false));
    assert!(
        scene
            .widget(check)
            .and_then(|widget| widget.as_any().downcast_ref::<Checkbox>())
            .unwrap()
            .is_checked()
    );
    assert!(
        scene
            .widget(radio)
            .and_then(|widget| widget.as_any().downcast_ref::<RadioButton>())
            .unwrap()
            .is_selected()
    );
}

#[cfg(feature = "time-picker")]
#[test]
fn builds_and_binds_time_picker() {
    let mut output = build(
        r#"<TimePicker id="start" bind="schedule.start" value="13:30:00"
                format="HH:mm:ss" minute-step="5" show-now="true"/>"#,
    );
    let picker_id = output.id("start").unwrap();
    let mut scene = scene_from(&mut output);
    let picker = scene
        .widget(picker_id)
        .and_then(|widget| widget.as_any().downcast_ref::<crate::widgets::TimePicker>())
        .unwrap();
    assert_eq!(picker.value(), crate::widgets::TimeValue::parse("13:30:00"));
    assert_eq!(picker.minute_step(), 5);
    assert!(picker.show_now());

    let mut values = BTreeMap::from([("schedule.start".into(), UiValue::Text("08:05:00".into()))]);
    assert!(output.apply_bindings(&mut scene, &values));
    let picker = scene
        .widget(picker_id)
        .and_then(|widget| widget.as_any().downcast_ref::<crate::widgets::TimePicker>())
        .unwrap();
    assert_eq!(picker.value(), crate::widgets::TimeValue::parse("08:05:00"));

    let mut frame = UiFrame::default();
    frame.actions.push(
        crate::widgets::UiAction::new(picker_id, UiActionKind::ValueChanged).with_value(
            crate::widgets::UiActionValue::Time {
                hour: 9,
                minute: 10,
                second: 0,
            },
        ),
    );
    assert!(output.capture_bindings(&scene, &frame, &mut values));
    assert_eq!(values["schedule.start"], UiValue::Text("09:10:00".into()));
}

#[cfg(feature = "date-picker")]
#[test]
fn builds_and_binds_date_picker() {
    let mut output = build(
        r#"<DatePicker id="birthday" bind="profile.birthday" value="2026-08-15"
                format="YYYY/MM/DD" min-date="2000-01-01" max-date="2030-12-31"
                show-today="false"/>"#,
    );
    let picker_id = output.id("birthday").unwrap();
    let mut scene = scene_from(&mut output);
    let picker = scene
        .widget(picker_id)
        .and_then(|widget| widget.as_any().downcast_ref::<crate::widgets::DatePicker>())
        .unwrap();
    assert_eq!(
        picker.value(),
        crate::widgets::DateValue::parse("2026-08-15")
    );
    assert_eq!(
        picker.min_date(),
        crate::widgets::DateValue::parse("2000-01-01")
    );
    assert_eq!(
        picker.max_date(),
        crate::widgets::DateValue::parse("2030-12-31")
    );
    assert!(!picker.show_today());

    let mut values = BTreeMap::from([(
        "profile.birthday".into(),
        UiValue::Text("2025/07/04".into()),
    )]);
    assert!(output.apply_bindings(&mut scene, &values));
    let picker = scene
        .widget(picker_id)
        .and_then(|widget| widget.as_any().downcast_ref::<crate::widgets::DatePicker>())
        .unwrap();
    assert_eq!(
        picker.value(),
        crate::widgets::DateValue::parse("2025-07-04")
    );

    let mut frame = UiFrame::default();
    frame.actions.push(
        crate::widgets::UiAction::new(picker_id, UiActionKind::ValueChanged).with_value(
            crate::widgets::UiActionValue::Date {
                year: 2024,
                month: 2,
                day: 29,
            },
        ),
    );
    assert!(output.capture_bindings(&scene, &frame, &mut values));
    assert_eq!(
        values["profile.birthday"],
        UiValue::Text("2024/02/29".into())
    );
}

#[cfg(feature = "date-picker")]
#[test]
fn rejects_reversed_date_picker_range() {
    let document =
        UiDocument::parse(r#"<DatePicker min-date="2026-12-31" max-date="2026-01-01"/>"#).unwrap();
    let error = document
        .build(&StyleSheet::default(), &WidgetFactoryRegistry::new())
        .err()
        .expect("reversed DatePicker range must fail");
    assert!(
        error
            .to_string()
            .contains("min-date must not be after max-date")
    );
}

#[cfg(feature = "date-picker")]
#[test]
fn date_picker_custom_format_binding_roundtrips_and_invalid_values_preserve_selection() {
    let mut output =
        build(r#"<DatePicker id="date" bind="date" format="DD/MM/YYYY" value="29/02/2024"/>"#);
    let id = output.id("date").unwrap();
    let mut scene = scene_from(&mut output);
    let selected = |scene: &UiScene| {
        scene
            .widget(id)
            .unwrap()
            .as_any()
            .downcast_ref::<DatePicker>()
            .unwrap()
            .value()
    };
    assert_eq!(selected(&scene), DateValue::from_ymd(2024, 2, 29));

    let mut values = BTreeMap::from([("date".into(), UiValue::Text("04/07/2025".into()))]);
    assert!(output.apply_bindings(&mut scene, &values));
    assert_eq!(selected(&scene), DateValue::from_ymd(2025, 7, 4));
    for invalid in ["31/02/2025", "not-a-date", "04/07/2025 trailing"] {
        values.insert("date".into(), UiValue::Text(invalid.into()));
        assert!(!output.apply_bindings(&mut scene, &values));
        assert_eq!(selected(&scene), DateValue::from_ymd(2025, 7, 4));
    }

    let mut frame = UiFrame::default();
    frame.actions.push(
        crate::UiAction::new(id, UiActionKind::ValueChanged).with_value(
            crate::UiActionValue::Date {
                year: 2025,
                month: 7,
                day: 4,
            },
        ),
    );
    assert!(output.capture_bindings(&scene, &frame, &mut values));
    assert_eq!(values["date"], UiValue::Text("04/07/2025".into()));
    assert!(!output.apply_bindings(&mut scene, &values));
    assert_eq!(selected(&scene), DateValue::from_ymd(2025, 7, 4));

    frame.actions = vec![crate::UiAction::new(id, UiActionKind::Cleared)];
    assert!(output.capture_bindings(&scene, &frame, &mut values));
    assert_eq!(values["date"], UiValue::Text(String::new()));
    assert!(output.apply_bindings(&mut scene, &values));
    assert_eq!(selected(&scene), None);
}

#[cfg(feature = "date-picker")]
#[test]
fn date_picker_confirmation_and_input_options_are_built_and_described() {
    let mut output = build(
        r#"<DatePicker id="date" format="DD/MM/YYYY" value="18/08/2026"
            placeholder="预约日期" min-date="2026-01-01" max-date="2026-12-31"
            open="true" allow-clear="false" show-today="false"
            need-confirm="true" input-read-only="true"/>"#,
    );
    let id = output.id("date").unwrap();
    let scene = scene_from(&mut output);
    let picker = scene
        .widget(id)
        .unwrap()
        .as_any()
        .downcast_ref::<DatePicker>()
        .unwrap();
    assert_eq!(picker.value(), DateValue::from_ymd(2026, 8, 18));
    assert_eq!(picker.placeholder(), "预约日期");
    assert!(picker.is_open());
    assert!(picker.need_confirm());
    assert!(picker.input_read_only());
    assert!(!picker.allow_clear());
    assert!(!picker.show_today());
    assert_eq!(picker.min_date(), DateValue::from_ymd(2026, 1, 1));
    assert_eq!(picker.max_date(), DateValue::from_ymd(2026, 12, 31));

    let registry = WidgetFactoryRegistry::new();
    let descriptor = registry.descriptor("DatePicker").unwrap();
    assert_eq!(
        descriptor.properties,
        [
            "value",
            "format",
            "min-date",
            "max-date",
            "placeholder",
            "open",
            "allow-clear",
            "show-today",
            "need-confirm",
            "input-read-only",
            "disabled",
            "bind",
        ]
        .map(str::to_owned)
    );
    assert_eq!(
        descriptor.actions,
        [
            UiActionKind::Opened,
            UiActionKind::Closed,
            UiActionKind::ValueChanged,
            UiActionKind::Cleared,
            UiActionKind::ViewChanged,
        ]
    );
    assert_eq!(descriptor.default_binding, Some(BindingProperty::Text));
    assert_eq!(descriptor.child_policy, WidgetChildPolicy::None);
}

#[cfg(feature = "date-picker")]
#[test]
fn date_picker_rejects_invalid_confirmation_options_and_custom_format_values() {
    for source in [
        r#"<DatePicker need-confirm="sometimes"/>"#,
        r#"<DatePicker input-read-only="sometimes"/>"#,
        r#"<DatePicker format="DD/MM/YYYY" value="31/02/2026"/>"#,
    ] {
        assert!(
            UiDocument::parse(source)
                .unwrap()
                .build(&StyleSheet::default(), &WidgetFactoryRegistry::new())
                .is_err(),
            "invalid DatePicker configuration accepted: {source}"
        );
    }
}

#[test]
fn builds_message_host_with_initial_keyed_item() {
    let mut output = build(
        r#"<Message id="messages" content="Compiling" kind="loading" duration="0"
                key="compile" max-count="3" top="32"/>"#,
    );
    let id = output.id("messages").unwrap();
    let scene = scene_from(&mut output);
    let message = scene
        .widget(id)
        .and_then(|widget| widget.as_any().downcast_ref::<crate::widgets::Message>())
        .unwrap();
    assert_eq!(message.max_count(), 3);
    assert_eq!(message.top(), 32.0);
    assert_eq!(message.items().len(), 1);
    assert_eq!(
        message.items()[0].kind(),
        crate::widgets::MessageKind::Loading
    );
    assert_eq!(message.items()[0].key(), Some("compile"));
    assert_eq!(message.items()[0].remaining(), None);
}

#[test]
fn rejects_zero_message_max_count() {
    let document = UiDocument::parse(r#"<Message max-count="0"/>"#).unwrap();
    let error = document
        .build(&StyleSheet::default(), &WidgetFactoryRegistry::new())
        .err()
        .expect("zero Message max-count must fail");
    assert!(error.to_string().contains("max-count must be at least 1"));
}

#[test]
fn builds_collapse_with_arbitrary_widget_content() {
    let mut output = build(
        r#"
            <Collapse id="sections" accordion="true" size="large" active-keys="general">
              <CollapseItem key="general" label="General" extra="Ready"
                  icon-path="M12 2 L22 12 L12 22 L2 12 Z">
                <VBox><Label id="inside-collapse" text="Body"/></VBox>
              </CollapseItem>
              <CollapseItem key="advanced" label="Advanced" collapsible="icon">
                <Button text="Action"/>
              </CollapseItem>
            </Collapse>
            "#,
    );
    assert!(output.id("inside-collapse").is_some());
    let id = output.id("sections").unwrap();
    let scene = scene_from(&mut output);
    let collapse = scene
        .widget(id)
        .and_then(|widget| widget.as_any().downcast_ref::<Collapse>())
        .unwrap();
    assert!(collapse.accordion());
    assert_eq!(collapse.size(), CollapseSize::Large);
    assert_eq!(collapse.active_keys(), vec!["general"]);
    assert!(collapse.item("general").unwrap().svg_icon().is_some());
    assert_eq!(
        collapse.item("advanced").unwrap().trigger(),
        CollapseTrigger::Icon
    );
}

#[test]
fn rejects_duplicate_collapse_item_keys() {
    let document = UiDocument::parse(
        r#"
            <Collapse>
              <CollapseItem key="same" label="One"><Label text="1"/></CollapseItem>
              <CollapseItem key="same" label="Two"><Label text="2"/></CollapseItem>
            </Collapse>
            "#,
    )
    .unwrap();
    let error = document
        .build(&StyleSheet::default(), &WidgetFactoryRegistry::new())
        .err()
        .expect("duplicate CollapseItem keys must fail");
    assert!(
        error
            .to_string()
            .contains("duplicate CollapseItem key 'same'")
    );
}

#[test]
fn builds_simple_svg_icon_from_path_data() {
    let mut output = build(
        r##"<Icon id="save-icon" svg-path="M4 3 H18 L21 6 V21 H3 V3 Z"
                view-box="0 0 24 24" svg-mode="stroke" stroke-width="1.5"
                size="24" color="#58d88b" background="none"/>"##,
    );
    let id = output.id("save-icon").unwrap();
    let mut scene = scene_from(&mut output);
    let icon = scene
        .widget(id)
        .and_then(|widget| widget.as_any().downcast_ref::<Icon>())
        .unwrap();
    assert!(icon.svg_icon().is_some());
    assert_eq!(icon.style().size, 24.0);
    let mesh = scene.render(Vec2::new(80.0, 80.0));
    assert!(!mesh.vertices.is_empty());
}

#[test]
fn icon_reference_descriptor_and_named_sizes_match_the_factory() {
    let registry = WidgetFactoryRegistry::new();
    let descriptor = registry.descriptor("Icon").unwrap();
    assert_eq!(descriptor.default_binding, Some(BindingProperty::IconRef));
    assert_eq!(
        descriptor.binding_properties,
        vec![BindingProperty::IconRef]
    );
    assert!(
        descriptor
            .properties
            .iter()
            .any(|property| property == "icon-ref")
    );
    assert!(
        descriptor
            .style_properties
            .iter()
            .any(|property| property == "icon-size")
    );

    for (name, pixels) in [("sm", 16.0), ("md", 20.0), ("lg", 24.0), ("xl", 32.0)] {
        let mut output = build(&format!(
            r#"<Icon icon-ref="test/actions/save" icon-size="{name}"/>"#
        ));
        let root = output.take_root();
        let icon = root.as_any().downcast_ref::<Icon>().unwrap();
        assert_eq!(
            icon.icon_ref().map(IconRef::as_str),
            Some("test/actions/save")
        );
        assert_eq!(icon.style().size, pixels);
    }
    let mut output = build(r#"<Icon icon-ref="test/actions/save" size="18"/>"#);
    let root = output.take_root();
    assert_eq!(
        root.as_any().downcast_ref::<Icon>().unwrap().style().size,
        18.0
    );
}

#[test]
fn icon_reference_binding_preserves_identity_clears_and_never_captures_actions() {
    let mut output = build(
        r#"<Icon id="icon" icon-ref="test/first" icon-size="lg"
             bind="selected.icon" bind-property="icon-ref"/>"#,
    );
    let id = output.id("icon").unwrap();
    let mut scene = scene_from(&mut output);
    assert_eq!(output.bindings()[0].property, BindingProperty::IconRef);
    assert!(!output.apply_bindings(&mut scene, &BTreeMap::new()));
    let mut values =
        BTreeMap::from([("selected.icon".into(), UiValue::Text("test/second".into()))]);
    assert!(output.apply_bindings(&mut scene, &values));
    assert!(!output.apply_bindings(&mut scene, &values));
    let icon = scene
        .widget(id)
        .unwrap()
        .as_any()
        .downcast_ref::<Icon>()
        .unwrap();
    assert_eq!(icon.id(), id);
    assert_eq!(icon.icon_ref().map(IconRef::as_str), Some("test/second"));
    assert_eq!(icon.style().size, 24.0);

    let mut frame = UiFrame::default();
    frame.actions.push(
        crate::UiAction::new(id, UiActionKind::ValueChanged)
            .with_value(crate::UiActionValue::Text("test/unsolicited".into())),
    );
    assert!(!output.capture_bindings(&scene, &frame, &mut values));
    assert_eq!(values["selected.icon"], UiValue::Text("test/second".into()));

    for invalid in [UiValue::Text("../invalid".into()), UiValue::Bool(false)] {
        values.insert("selected.icon".into(), invalid);
        assert!(!output.apply_bindings(&mut scene, &values));
        assert_eq!(output.binding_diagnostics().len(), 1);
        assert!(output.binding_diagnostics()[&id].contains("selected.icon"));
        assert_eq!(
            scene
                .widget(id)
                .unwrap()
                .as_any()
                .downcast_ref::<Icon>()
                .unwrap()
                .icon_ref()
                .map(IconRef::as_str),
            Some("test/second")
        );
    }
    values.insert("selected.icon".into(), UiValue::Text(String::new()));
    assert!(output.apply_bindings(&mut scene, &values));
    assert!(output.binding_diagnostics().is_empty());
    assert!(!output.apply_bindings(&mut scene, &values));
    let icon = scene
        .widget(id)
        .unwrap()
        .as_any()
        .downcast_ref::<Icon>()
        .unwrap();
    assert_eq!(icon.id(), id);
    assert!(icon.icon_ref().is_none());
    assert!(icon.symbol().is_empty());
    assert!(icon.svg_icon().is_none());
    assert!(icon.image().is_none());
    assert_eq!(icon.style().size, 24.0);
}

#[test]
fn empty_icon_binding_also_removes_a_legacy_glyph_or_svg_source() {
    for source in [
        r#"<Icon id="icon" symbol="save" bind="icon" size="24"/>"#,
        r#"<Icon id="icon" svg-path="M2 2H14V14H2Z" bind="icon" size="24"/>"#,
    ] {
        let mut output = build(source);
        let id = output.id("icon").unwrap();
        let mut scene = scene_from(&mut output);
        assert!(output.apply_bindings(
            &mut scene,
            &BTreeMap::from([("icon".into(), UiValue::Text(String::new()))]),
        ));
        let icon = scene
            .widget(id)
            .unwrap()
            .as_any()
            .downcast_ref::<Icon>()
            .unwrap();
        assert!(icon.symbol().is_empty());
        assert!(icon.svg_icon().is_none());
        assert!(icon.icon_ref().is_none());
        assert_eq!(icon.style().size, 24.0);
    }
}

#[test]
fn icon_source_and_size_conflicts_fail_in_xml_and_css() {
    for source in [
        r#"<Icon icon-ref="INVALID/key"/>"#,
        r#"<Icon icon-ref="test/save" symbol="S"/>"#,
        r#"<Icon icon-ref="test/save" text="S"/>"#,
        r#"<Icon icon-ref="test/save">S</Icon>"#,
        r#"<Icon icon-ref="test/save" svg-path="M0 0H10"/>"#,
        r#"<Icon icon-ref="test/save" svg-mode="stroke"/>"#,
        r#"<Icon svg-path="M0 0H10" symbol="S"/>"#,
        r#"<Icon icon-ref="test/save" icon-size="md" size="20"/>"#,
        r#"<Icon icon-ref="test/save" icon-size="16"/>"#,
        r#"<Icon icon-ref="test/save" size="NaN"/>"#,
        r#"<Icon icon-ref="test/save" size="0"/>"#,
        r#"<Icon icon-ref="test/save" size="513"/>"#,
        r#"<Icon icon-ref="test/save" bind="value" bind-property="text"/>"#,
    ] {
        assert!(
            UiDocument::parse(source)
                .unwrap()
                .build(&StyleSheet::default(), &WidgetFactoryRegistry::new())
                .is_err(),
            "unexpectedly accepted {source}"
        );
    }
    let document = UiDocument::parse(r#"<Icon icon-ref="test/save" icon-size="md"/>"#).unwrap();
    let css = StyleSheet::parse("Icon { size: 20; }").unwrap();
    let error = document
        .build(&css, &WidgetFactoryRegistry::new())
        .err()
        .unwrap();
    assert!(error.to_string().contains("only one of icon-size"));
}

#[test]
fn icon_named_size_and_theme_color_survive_theme_changes() {
    let mut ui = crate::declarative::DeclarativeUi::new_with_theme(
        r#"<Icon id="icon" icon-ref="test/save"/>"#,
        "Icon { icon-size: lg; color: token(color.text); }",
        &WidgetFactoryRegistry::new(),
        BTreeMap::new(),
        Theme::dark(),
        FontAtlas::default(),
    )
    .unwrap();
    let id = ui.output().id("icon").unwrap();
    for theme in [Theme::light(), Theme::dark()] {
        ui.set_theme(theme).unwrap();
        ui.runtime()
            .scene()
            .with_widget(id, |widget| {
                let icon = widget.as_any().downcast_ref::<Icon>().unwrap();
                assert_eq!(icon.id(), id);
                assert_eq!(icon.icon_ref().map(IconRef::as_str), Some("test/save"));
                assert_eq!(icon.style().size, 24.0);
                assert_eq!(icon.style().color, theme.palette.text);
                assert!(icon.style().background_color.is_none());
                assert!(icon.style().border_color.is_none());
            })
            .unwrap();
    }
}

#[test]
fn initially_empty_resource_binding_keeps_resource_defaults_and_clean_frames() {
    let mut output = build(r#"<Icon id="icon" bind="selected.icon"/>"#);
    let id = output.id("icon").unwrap();
    let mut scene = scene_from(&mut output);
    let icon = scene
        .widget(id)
        .unwrap()
        .as_any()
        .downcast_ref::<Icon>()
        .unwrap();
    assert_eq!(icon.style().size, 16.0);
    assert!(icon.style().background_color.is_none());
    assert!(icon.style().border_color.is_none());
    let initial = scene.render(Vec2::new(80.0, 80.0));
    let values = BTreeMap::from([("selected.icon".into(), UiValue::Text(String::new()))]);
    assert!(!output.apply_bindings(&mut scene, &values));
    let unchanged = scene.render(Vec2::new(80.0, 80.0));
    assert!(
        Arc::ptr_eq(&initial, &unchanged),
        "unchanged binding must preserve the cached scene mesh"
    );
}

#[test]
fn icon_binding_validation_is_cached_bounded_and_recovers_without_missing_path_writes() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    static CALLS: AtomicUsize = AtomicUsize::new(0);
    fn validate(property: BindingProperty, value: &UiValue) -> Result<(), String> {
        CALLS.fetch_add(1, Ordering::SeqCst);
        assert_eq!(property, BindingProperty::IconRef);
        let UiValue::Text(value) = value else {
            return Err("icon-ref expects text".into());
        };
        if value.is_empty() {
            return Ok(());
        }
        IconRef::parse(value)
            .map(|_| ())
            .map_err(|_| "invalid icon-ref".into())
    }

    CALLS.store(0, Ordering::SeqCst);
    let mut registry = WidgetFactoryRegistry::new();
    let registration = registry.registrations.get_mut("Icon").unwrap();
    registration.binding = registration
        .binding
        .map(|adapter| adapter.with_validator(validate));
    let mut output = UiDocument::parse(r#"<Icon id="icon" symbol="S" bind="selection"/>"#)
        .unwrap()
        .build(&StyleSheet::default(), &registry)
        .unwrap();
    let id = output.id("icon").unwrap();
    let mut scene = scene_from(&mut output);
    let mut values = BTreeMap::from([("selection".into(), UiValue::Text("INVALID/key".into()))]);
    let initial = scene.render(Vec2::new(80.0, 80.0));
    assert!(!output.apply_bindings(&mut scene, &values));
    let diagnostics = output.binding_diagnostics();
    assert_eq!(diagnostics.len(), 1);
    assert!(diagnostics[&id].contains("selection"));
    assert!(!output.apply_bindings(&mut scene, &values));
    assert_eq!(CALLS.load(Ordering::SeqCst), 1);
    assert_eq!(output.binding_diagnostics(), diagnostics);
    assert!(!output.apply_bindings(&mut scene, &BTreeMap::new()));
    assert_eq!(CALLS.load(Ordering::SeqCst), 1);
    assert_eq!(output.binding_diagnostics(), diagnostics);
    assert_eq!(
        scene
            .widget(id)
            .unwrap()
            .as_any()
            .downcast_ref::<Icon>()
            .unwrap()
            .symbol(),
        "S"
    );
    assert!(Arc::ptr_eq(&initial, &scene.render(Vec2::new(80.0, 80.0))));

    values.insert("selection".into(), UiValue::Text("test/valid".into()));
    assert!(output.apply_bindings(&mut scene, &values));
    assert_eq!(CALLS.load(Ordering::SeqCst), 2);
    assert!(output.binding_diagnostics().is_empty());
    assert!(!output.apply_bindings(&mut scene, &values));
    assert_eq!(CALLS.load(Ordering::SeqCst), 2);
    values.insert("selection".into(), UiValue::Text("ANOTHER/invalid".into()));
    assert!(!output.apply_bindings(&mut scene, &values));
    assert_eq!(CALLS.load(Ordering::SeqCst), 3);
    assert_eq!(output.binding_diagnostics().len(), 1);
    values.insert("selection".into(), UiValue::Text(String::new()));
    assert!(output.apply_bindings(&mut scene, &values));
    assert_eq!(CALLS.load(Ordering::SeqCst), 4);
    assert!(output.binding_diagnostics().is_empty());
}

#[test]
fn tree_resource_refs_preserve_legacy_glyphs_and_expanded_variants() {
    let mut output = build(
        r#"<TreeView>
             <TreeNode key="folder" label="Folder" icon-ref="test/folder" expanded-icon-ref="test/open">
               <TreeNode key="file" label="File" icon-ref="test/file"/>
               <TreeNode key="legacy" label="Legacy" icon="L"/>
             </TreeNode>
           </TreeView>"#,
    );
    let root = output.take_root();
    let tree = root.as_any().downcast_ref::<TreeView>().unwrap();
    let folder = &tree.roots()[0];
    assert_eq!(folder.key, "folder");
    assert!(
        matches!(&folder.icon, Some(crate::TreeNodeIcon::Ref(value)) if value.as_str() == "test/folder")
    );
    assert!(
        matches!(&folder.expanded_icon, Some(crate::TreeNodeIcon::Ref(value)) if value.as_str() == "test/open")
    );
    assert!(
        matches!(&folder.children[0].icon, Some(crate::TreeNodeIcon::Ref(value)) if value.as_str() == "test/file")
    );
    assert!(
        matches!(&folder.children[1].icon, Some(crate::TreeNodeIcon::Glyph(value)) if value == "L")
    );
}

#[test]
fn tab_resource_refs_preserve_keys_content_and_closable_metadata() {
    let mut output = build(
        r#"<TabView selected-key="second">
             <Tab key="first" title="First" icon-ref="test/first" closable="true"><Label id="first-content" text="A"/></Tab>
             <Tab key="second" title="Second" icon-ref="test/second"><Label id="second-content" text="B"/></Tab>
           </TabView>"#,
    );
    let content_id = output.id("first-content").unwrap();
    let root = output.take_root();
    let tabs = root.as_any().downcast_ref::<TabView>().unwrap();
    assert_eq!(tabs.active_key(), Some("second"));
    assert_eq!(tabs.pages()[0].key(), Some("first"));
    assert_eq!(
        tabs.pages()[0].icon().map(IconRef::as_str),
        Some("test/first")
    );
    assert!(tabs.pages()[0].is_closable());
    assert_eq!(tabs.pages()[0].content().id(), content_id);
}

#[test]
fn tree_and_tab_item_reference_errors_are_not_silently_ignored() {
    for source in [
        r#"<TreeView><TreeNode label="Bad" icon="B" icon-ref="test/bad"/></TreeView>"#,
        r#"<TreeView><TreeNode label="Bad" expanded-icon-ref="INVALID/key"/></TreeView>"#,
        r#"<TreeView><TreeNode label="Bad" bind="icon" bind-property="icon-ref"/></TreeView>"#,
        r#"<TabView><Tab title="Bad" icon-ref="INVALID/key"><Label/></Tab></TabView>"#,
        r#"<TabView><Tab title="Bad" bind="icon" bind-property="icon-ref"><Label/></Tab></TabView>"#,
    ] {
        assert!(
            UiDocument::parse(source)
                .unwrap()
                .build(&StyleSheet::default(), &WidgetFactoryRegistry::new())
                .is_err(),
            "unexpectedly accepted {source}"
        );
    }
}

#[test]
fn builds_select_with_stable_values_search_and_disabled_option() {
    let mut output = build(
        r#"
            <Select id="target" value="web" allow-clear="true" show-search="true"
                    bind="build.target">
              <Option value="desktop" label="桌面端"/>
              <Option value="web" label="浏览器"/>
              <Option value="soon" label="即将支持" disabled="true"/>
            </Select>
            "#,
    );
    let id = output.id("target").unwrap();
    let mut scene = scene_from(&mut output);
    let select = scene
        .widget(id)
        .and_then(|widget| widget.as_any().downcast_ref::<Select>())
        .unwrap();
    assert_eq!(select.value(), Some("web"));
    assert!(select.show_search());
    assert!(select.allow_clear());
    assert!(select.options()[2].is_disabled());

    let values = BTreeMap::from([("build.target".into(), UiValue::Text("desktop".into()))]);
    assert!(output.apply_bindings(&mut scene, &values));
    let select = scene
        .widget(id)
        .and_then(|widget| widget.as_any().downcast_ref::<Select>())
        .unwrap();
    assert_eq!(select.value(), Some("desktop"));
}

#[cfg(feature = "color-picker")]
#[test]
fn builds_color_picker_with_compact_public_options() {
    let mut output = build(
        r##"<ColorPicker id="accent" value="#1677FF80" format="rgb"
                 allow-clear="true" disabled-alpha="false" show-text="true"
                 presets="#1677FF,#58D88B,#F2B84B" bind="theme.accent"/>"##,
    );
    let id = output.id("accent").unwrap();
    let mut scene = scene_from(&mut output);
    let picker = scene
        .widget(id)
        .and_then(|widget| widget.as_any().downcast_ref::<ColorPicker>())
        .unwrap();
    assert_eq!(picker.format(), ColorFormat::Rgb);
    assert_eq!(picker.presets().len(), 3);
    assert!(picker.allow_clear());
    assert_eq!(picker.color().to_rgba()[3], 0x80);

    let values = BTreeMap::from([("theme.accent".into(), UiValue::Text("#EB5D64".into()))]);
    assert!(output.apply_bindings(&mut scene, &values));
    let picker = scene
        .widget(id)
        .and_then(|widget| widget.as_any().downcast_ref::<ColorPicker>())
        .unwrap();
    assert_eq!(picker.color(), crate::color_from_srgb(0xeb, 0x5d, 0x64));
}

#[test]
fn breadcrumb_declaration_preserves_stable_keys_and_command() {
    let mut output = build(
        r#"<Breadcrumb id="path" enabled="false" on-activate="navigate" padding="9"><BreadcrumbItem key="root" label="Root"/><BreadcrumbItem key="here" label="Here" enabled="false"/></Breadcrumb>"#,
    );
    let id = output.id("path").unwrap();
    assert_eq!(output.commands().command_for(id), Some("navigate"));
    let root = output.take_root();
    let breadcrumb = root.as_any().downcast_ref::<Breadcrumb>().unwrap();
    assert!(!breadcrumb.is_enabled());
    assert_eq!(
        breadcrumb.items()[0].key,
        crate::UiSelectionKey::Text("root".into())
    );
    assert!(!breadcrumb.items()[1].enabled);
    assert_eq!(breadcrumb.style().padding, 9.0);
    let registry = WidgetFactoryRegistry::new();
    let descriptor = registry.descriptor("Breadcrumb").unwrap();
    assert_eq!(descriptor.actions, [UiActionKind::Activated]);
    assert_eq!(descriptor.child_policy, WidgetChildPolicy::KeyedMultiple);
    assert!(descriptor.binding_properties.is_empty());
    assert!(
        !descriptor
            .style_properties
            .iter()
            .any(|name| name == "background")
    );
}

#[test]
fn breadcrumb_declaration_rejects_ambiguous_or_invalid_entries() {
    for source in [
        r#"<Breadcrumb><BreadcrumbItem label="Missing key"/></Breadcrumb>"#,
        r#"<Breadcrumb><BreadcrumbItem key="" label="Empty key"/></Breadcrumb>"#,
        r#"<Breadcrumb><BreadcrumbItem key="same" label="A"/><BreadcrumbItem key="same" label="B"/></Breadcrumb>"#,
        r#"<Breadcrumb><Button text="Wrong child"/></Breadcrumb>"#,
        r#"<Breadcrumb><BreadcrumbItem key="root" label="Root"><Label>Nested</Label></BreadcrumbItem></Breadcrumb>"#,
        r#"<Breadcrumb on-click="a" on-activate="b"/>"#,
        r#"<Breadcrumb enabled="invalid"/>"#,
        r#"<Breadcrumb bind="path" bind-property="selected"/>"#,
    ] {
        let result = UiDocument::parse(source)
            .unwrap()
            .build(&StyleSheet::default(), &WidgetFactoryRegistry::new());
        assert!(result.is_err(), "unexpectedly accepted {source}");
    }
    assert!(
        build("<Breadcrumb/>")
            .take_root()
            .as_any()
            .is::<Breadcrumb>()
    );
}

#[test]
fn breadcrumb_local_style_tracks_theme_without_freezing_inherited_fields() {
    let mut ui = crate::declarative::DeclarativeUi::new_with_theme(
        r#"<Breadcrumb id="path" padding="9"><BreadcrumbItem key="root" label="Root"/></Breadcrumb>"#,
        "Breadcrumb { text-color: token(color.text); }",
        &WidgetFactoryRegistry::new(), BTreeMap::new(), Theme::dark(), FontAtlas::default(),
    ).unwrap();
    let id = ui.output().id("path").unwrap();
    for theme in [Theme::light(), Theme::dark()] {
        ui.set_theme(theme).unwrap();
        ui.runtime()
            .scene()
            .with_widget(id, |widget| {
                let style = widget
                    .as_any()
                    .downcast_ref::<Breadcrumb>()
                    .unwrap()
                    .style();
                assert_eq!(style.padding, 9.0);
                assert_eq!(style.text, theme.palette.text);
                assert_eq!(style.muted, BreadcrumbStyle::from_theme(&theme).muted);
            })
            .unwrap();
    }
}

#[test]
fn registered_menu_and_collapse_headers_build_without_implicit_builtin_pack() {
    let mut output = build(
        r#"<Menu><MenuItem key="open" label="Open" icon-ref="test/open"/><SubMenu key="file" label="File" icon-ref="test/folder"/></Menu>"#,
    );
    let root = output.take_root();
    let menu = root.as_any().downcast_ref::<Menu>().unwrap();
    let MenuEntry::Item(item) = &menu.entries()[0] else {
        panic!("item")
    };
    assert_eq!(item.icon_ref.as_ref().unwrap().as_str(), "test/open");
    let MenuEntry::SubMenu(item) = &menu.entries()[1] else {
        panic!("submenu")
    };
    assert_eq!(item.icon_ref.as_ref().unwrap().as_str(), "test/folder");
    let mut output = build(
        r#"<Collapse><CollapseItem key="files" label="Files" icon-ref="test/folder"><Label/></CollapseItem></Collapse>"#,
    );
    let root = output.take_root();
    let collapse = root.as_any().downcast_ref::<Collapse>().unwrap();
    assert_eq!(
        collapse.items()[0].icon_ref().unwrap().as_str(),
        "test/folder"
    );
}

#[test]
fn registered_header_icons_reject_ambiguous_and_invalid_sources() {
    for source in [
        r#"<Menu><MenuItem key="open" label="Open" bind="icon" bind-property="icon-ref"/></Menu>"#,
        r#"<Collapse><CollapseItem key="files" label="Files" bind="icon" bind-property="icon-ref"><Label/></CollapseItem></Collapse>"#,
        r#"<Menu><MenuItem key="open" label="Open" icon-ref="test/open" icon="X"/></Menu>"#,
        r#"<Menu><SubMenu key="file" label="File" icon-ref="test/folder" icon-path="M0 0"/></Menu>"#,
        r#"<Menu><MenuItem key="open" label="Open" icon-ref="INVALID/open"/></Menu>"#,
        r#"<Menu><SubMenu key="file" label="File" icon-ref="INVALID/folder"/></Menu>"#,
        r#"<Collapse><CollapseItem key="files" label="Files" icon-ref="test/folder" icon-path="M0 0"><Label/></CollapseItem></Collapse>"#,
        r#"<Collapse><CollapseItem key="files" label="Files" icon-ref="INVALID/folder"><Label/></CollapseItem></Collapse>"#,
    ] {
        assert!(
            UiDocument::parse(source)
                .unwrap()
                .build(&StyleSheet::default(), &WidgetFactoryRegistry::new())
                .is_err(),
            "unexpectedly accepted {source}"
        );
    }
}

#[test]
fn slot_panels_build_css_percentage_and_anchor_geometry() {
    let document = UiDocument::parse(
        r#"<OverlayPanel padding="8">
        <AnchorPanel id="tools" slot-width="100%" slot-height="100%">
            <Button id="tool" class="anchored" text="Tool" slot-height="40px"
                slot-x="point(1, -12px)" slot-pivot-x="1"/>
        </AnchorPanel>
    </OverlayPanel>"#,
    )
    .unwrap();
    let styles = StyleSheet::parse(".anchored { slot-width: 50%; }").unwrap();
    let mut output = document
        .build(&styles, &WidgetFactoryRegistry::new())
        .unwrap();
    let id = output.id("tool").unwrap();
    let mut root = output.take_root();
    root.arrange_in_slot(math::Rect::from_min_max(
        Vec2::ZERO,
        Vec2::new(416.0, 216.0),
    ));
    let panel = root.as_any().downcast_ref::<crate::OverlayPanel>().unwrap();
    let tools = panel
        .children()
        .next()
        .unwrap()
        .as_any()
        .downcast_ref::<crate::AnchorPanel>()
        .unwrap();
    let tool = tools.children().find(|widget| widget.id() == id).unwrap();
    assert_eq!(
        tool.bounds(),
        math::Rect::from_min_max(Vec2::new(196.0, 8.0), Vec2::new(396.0, 48.0))
    );
}

#[test]
fn slot_configuration_rejects_unsupported_parents_and_legacy_geometry_conflicts() {
    struct LegacyStub {
        id: WidgetId,
        bounds: math::Rect,
    }
    impl Widget for LegacyStub {
        fn id(&self) -> WidgetId { self.id }
        fn preferred_size(&self) -> Vec2 { Vec2::new(80.0, 24.0) }
        fn layout(&mut self, origin: Vec2, max_size: Vec2) {
            self.bounds = math::Rect::from_min_max(origin, origin + max_size);
        }
        fn bounds(&self) -> math::Rect { self.bounds }
        fn render(&self, _: &mut crate::Renderer) {}
        fn invalidation(&self) -> crate::WidgetInvalidation { crate::WidgetInvalidation::Clean }
        fn mark_clean(&mut self) {}
        fn apply_theme(&mut self, _: &crate::Theme) {}
        fn as_any(&self) -> &dyn std::any::Any { self }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any { self }
    }
    let mut registry = WidgetFactoryRegistry::new();
    registry
        .register("LegacyStub", |_el, _style| {
            Ok(Box::new(LegacyStub {
                id: uuid::Uuid::new_v4(),
                bounds: math::Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            }) as WidgetRef)
        })
        .unwrap();
    for source in [
        r#"<Button slot-width="100px"/>"#,
        r#"<Panel><Button slot-width="100px"/></Panel>"#,
        r#"<AnchorPanel><Button slot-align-x="center"/></AnchorPanel>"#,
        r#"<OverlayPanel><Button slot-width="100px" width="80"/></OverlayPanel>"#,
        r#"<OverlayPanel><LegacyStub slot-width="100px"/></OverlayPanel>"#,
    ] {
        assert!(
            UiDocument::parse(source)
                .unwrap()
                .build(&StyleSheet::default(), &registry)
                .is_err(),
            "{source}"
        );
    }
}

#[test]
fn linear_four_sided_padding_and_growth_share_the_content_basis() {
    let mut output = build(
        r#"<HBox padding="10 20 30 40" spacing="0">
        <Button text="First" slot-grow="1" slot-height="24px"/>
        <Button text="Second" slot-grow="1" slot-height="24px"/>
    </HBox>"#,
    );
    let mut root = output.take_root();
    root.arrange_in_slot(math::Rect::from_min_max(
        Vec2::ZERO,
        Vec2::new(260.0, 100.0),
    ));
    let row = root.as_any().downcast_ref::<HBox>().unwrap();
    assert_eq!(
        row.children()[0].bounds(),
        math::Rect::from_min_max(Vec2::new(40.0, 10.0), Vec2::new(140.0, 34.0))
    );
    assert_eq!(
        row.children()[1].bounds(),
        math::Rect::from_min_max(Vec2::new(140.0, 10.0), Vec2::new(240.0, 34.0))
    );
}

#[test]
fn post_style_transform_preserves_source_styles_theme_and_actual_parent_slot() {
    use crate::WidgetVisibility;
    use crate::layout::Visibility;
    let document=UiDocument::parse("<OverlayPanel id='root'><Button id='child' class='action' text='Go' slot-height='20' slot-width='token(metric.control-height)'/></OverlayPanel>").unwrap();
    let original = document.clone();
    let styles = StyleSheet::parse("Button.action { background: token(color.accent); }").unwrap();
    let registry = WidgetFactoryRegistry::new();
    let theme = Theme::dark();
    let mut visited = Vec::new();
    let mut transform = |element: &UiElement, widget: WidgetRef| {
        visited.push((
            element.source_key.unwrap(),
            element.tag.clone(),
            widget.id(),
        ));
        let mut wrapper = Visibility::new(WidgetVisibility::Visible);
        wrapper.set_child(widget);
        Ok(Box::new(wrapper) as WidgetRef)
    };
    let mut output = document
        .build_with_theme_and_widget_transform(&styles, &registry, &theme, &mut transform)
        .unwrap();
    assert_eq!(document, original);
    assert_eq!(visited.len(), 2);
    for (key, _, id) in &visited {
        assert_eq!(output.source_widget(*key), Some(*id));
    }
    let child = output.id("child").unwrap();
    let parent = output.id("root").unwrap();
    let attachment = output.attachment_widget(child);
    assert_ne!(attachment, child);
    assert_eq!(output.slot_parent(child), Some(parent));
    assert_eq!(output.slot_parent(attachment), Some(parent));
    assert_eq!(
        output.style_source(child, "slot-width"),
        StyleSource::ThemeToken("metric.control-height".into())
    );
    assert_eq!(
        output.slot_style_source(child, "slot-width"),
        StyleSource::ThemeToken("metric.control-height".into())
    );
    assert_eq!(
        output.style_source(child, "background"),
        StyleSource::ThemeToken("color.accent".into())
    );
    let mut scene = UiScene::from_boxed(output.take_root());
    scene.set_root_slot_layout(true);
    let size = Vec2::new(400., 300.);
    scene.update(size, Default::default());
    assert_eq!(
        scene.with_widget(child, |w| w.bounds().size()),
        Some(Vec2::new(theme.metrics.control_height, 20.))
    );
    assert_eq!(
        scene.with_widget(attachment, |w| w.bounds()),
        scene.with_widget(child, |w| w.bounds())
    );
    let mut next = Theme::light();
    next.metrics.control_height = 72.;
    let prepared = output.prepare_theme_update(&scene, &next).unwrap();
    output.apply_theme_update(&mut scene, prepared);
    scene.update(size, Default::default());
    assert_eq!(
        scene.with_widget(child, |w| w.bounds().size()),
        Some(Vec2::new(72., 20.))
    );
    assert_eq!(
        scene.with_widget(child, |w| w
            .as_any()
            .downcast_ref::<Button>()
            .unwrap()
            .style()
            .normal
            .background),
        Some(next.palette.accent)
    );
    scene.with_widget_mut(attachment, |w| {
        w.as_any_mut()
            .downcast_mut::<Visibility>()
            .unwrap()
            .set_visibility(WidgetVisibility::Hidden)
    });
    scene.update(size, Default::default());
    assert!(scene.with_widget(child, |_| ()).is_some());
    assert!(scene.semantics_tree().unwrap().find(child).is_none());
    assert!(!scene.request_focus_silent(child));
    scene.with_widget_mut(attachment, |w| {
        w.as_any_mut()
            .downcast_mut::<Visibility>()
            .unwrap()
            .set_visibility(WidgetVisibility::Visible)
    });
    assert!(scene.request_focus_silent(child));
    scene.update(size, Default::default());
    assert_eq!(scene.focused_widget(), Some(child));
    assert!(scene.semantics_tree().unwrap().find(child).is_some());
    assert_eq!(
        scene.with_widget(child, |w| w.bounds().size()),
        Some(Vec2::new(72., 20.))
    );
}

#[test]
fn post_style_transform_retains_fixed_root_and_rejects_replacing_the_source_identity() {
    use crate::WidgetVisibility;
    use crate::layout::Visibility;
    let document =
        UiDocument::parse("<SizeBox width='180' height='70'><Button text='Go'/></SizeBox>")
            .unwrap();
    let styles = StyleSheet::default();
    let registry = WidgetFactoryRegistry::new();
    let theme = Theme::default();
    let mut unchanged = document
        .build_with_theme(&styles, &registry, &theme)
        .unwrap();
    let mut transform = |_: &UiElement, widget: WidgetRef| {
        let mut wrapper = Visibility::new(WidgetVisibility::Visible);
        wrapper.set_child(widget);
        Ok(Box::new(wrapper) as WidgetRef)
    };
    let mut wrapped = document
        .build_with_theme_and_widget_transform(&styles, &registry, &theme, &mut transform)
        .unwrap();
    let mut normal = UiScene::from_boxed(unchanged.take_root());
    let mut transformed = UiScene::from_boxed(wrapped.take_root());
    let size = Vec2::new(400., 300.);
    normal.update(size, Default::default());
    transformed.update(size, Default::default());
    let source = document.root.source_key.unwrap();
    assert_eq!(
        normal.with_widget(unchanged.source_widget(source).unwrap(), |w| w.bounds()),
        transformed.with_widget(wrapped.source_widget(source).unwrap(), |w| w.bounds())
    );
    let mut invalid =
        |_: &UiElement, _: WidgetRef| Ok(Box::new(Label::new("replacement")) as WidgetRef);
    assert!(
        document
            .build_with_theme_and_widget_transform(&styles, &registry, &theme, &mut invalid)
            .is_err()
    );
}

#[cfg(feature = "date-picker")]
#[test]
fn date_picker_partial_size_keeps_the_other_theme_dimension() {
    let ui = build(r#"<DatePicker width="210" value="2026-10-24"/>"#);
    let picker = ui
        .root
        .as_ref()
        .unwrap()
        .as_any()
        .downcast_ref::<DatePicker>()
        .unwrap();
    assert_eq!(picker.preferred_size().x, 210.);
    assert!(picker.preferred_size().y >= 24.);
    let ui = build(r#"<DatePicker height="40"/>"#);
    let picker = ui
        .root
        .as_ref()
        .unwrap()
        .as_any()
        .downcast_ref::<DatePicker>()
        .unwrap();
    assert!(picker.preferred_size().x >= 180.);
    assert_eq!(picker.preferred_size().y, 40.);
}

#[cfg(feature = "time-picker")]
#[test]
fn time_picker_binding_is_canonical_and_rejects_invalid_host_values() {
    let mut output =
        build(r#"<TimePicker id="time" bind="time" value="13:30:56" format="HH:mm"/>"#);
    let id = output.id("time").unwrap();
    let mut scene = scene_from(&mut output);
    let mut values = BTreeMap::from([("time".into(), UiValue::Text("bad host value".into()))]);
    assert!(!output.apply_bindings(&mut scene, &values));
    let value = scene
        .widget(id)
        .unwrap()
        .as_any()
        .downcast_ref::<crate::TimePicker>()
        .unwrap()
        .value();
    assert_eq!(value, crate::TimeValue::parse("13:30:56"));
    let mut frame = UiFrame::default();
    frame.actions.push(
        crate::UiAction::new(id, UiActionKind::ValueChanged).with_value(
            crate::UiActionValue::Time {
                hour: 9,
                minute: 10,
                second: 57,
            },
        ),
    );
    assert!(output.capture_bindings(&scene, &frame, &mut values));
    assert_eq!(values["time"], UiValue::Text("09:10:57".into()));
    assert!(output.apply_bindings(&mut scene, &values));
    assert_eq!(
        scene
            .widget(id)
            .unwrap()
            .as_any()
            .downcast_ref::<crate::TimePicker>()
            .unwrap()
            .value(),
        crate::TimeValue::parse("09:10:57")
    );
    frame.actions = vec![crate::UiAction::new(id, UiActionKind::Cleared)];
    assert!(output.capture_bindings(&scene, &frame, &mut values));
    assert_eq!(values["time"], UiValue::Text(String::new()));
    assert!(output.apply_bindings(&mut scene, &values));
    assert!(
        scene
            .widget(id)
            .unwrap()
            .as_any()
            .downcast_ref::<crate::TimePicker>()
            .unwrap()
            .value()
            .is_none()
    );
}

#[cfg(feature = "time-picker")]
#[test]
fn time_picker_binding_accepts_legacy_current_format_but_always_outputs_canonical() {
    for format in ["HH.mm.ss", "HH时mm分ss秒"] {
        let mut output = build(&format!(
            r#"<TimePicker id="time" bind="time" value="13:30:56" format="{format}"/>"#
        ));
        let id = output.id("time").unwrap();
        let mut scene = scene_from(&mut output);
        let legacy = if format == "HH.mm.ss" {
            "18.45.37"
        } else {
            "18时45分37秒"
        };
        let mut values = BTreeMap::from([("time".into(), UiValue::Text(legacy.into()))]);
        assert!(output.apply_bindings(&mut scene, &values), "{format}");
        assert_eq!(
            scene
                .widget(id)
                .unwrap()
                .as_any()
                .downcast_ref::<crate::TimePicker>()
                .unwrap()
                .canonical_value(),
            "18:45:37"
        );
        values.insert("time".into(), UiValue::Text("07:08:09".into()));
        assert!(output.apply_bindings(&mut scene, &values));
        assert_eq!(
            scene
                .widget(id)
                .unwrap()
                .as_any()
                .downcast_ref::<crate::TimePicker>()
                .unwrap()
                .canonical_value(),
            "07:08:09",
            "canonical takes priority regardless of current format"
        );
        for invalid in ["18.99.37", "18时99分37秒", "garbage", "13:30:56:99"] {
            values.insert("time".into(), UiValue::Text(invalid.into()));
            assert!(
                !output.apply_bindings(&mut scene, &values),
                "{format}: {invalid}"
            );
            assert_eq!(
                scene
                    .widget(id)
                    .unwrap()
                    .as_any()
                    .downcast_ref::<crate::TimePicker>()
                    .unwrap()
                    .canonical_value(),
                "07:08:09"
            );
        }
        let mut frame = UiFrame::default();
        frame.actions.push(
            crate::UiAction::new(id, UiActionKind::ValueChanged).with_value(
                crate::UiActionValue::Time {
                    hour: 12,
                    minute: 34,
                    second: 57,
                },
            ),
        );
        assert!(output.capture_bindings(&scene, &frame, &mut values));
        assert_eq!(values["time"], UiValue::Text("12:34:57".into()), "{format}");
    }
}

#[cfg(feature = "time-picker")]
#[test]
fn time_picker_initial_value_uses_the_same_format_parser_as_authoring() {
    for (format, value) in [("HH.mm.ss", "13.30.56"), ("HH时mm分ss秒", "13时30分56秒")] {
        let mut output = build(&format!(
            r#"<TimePicker id="time" value="{value}" format="{format}"/>"#
        ));
        let id = output.id("time").unwrap();
        let scene = scene_from(&mut output);
        assert_eq!(
            scene
                .widget(id)
                .unwrap()
                .as_any()
                .downcast_ref::<crate::TimePicker>()
                .unwrap()
                .canonical_value(),
            "13:30:56"
        );
    }
}

#[cfg(feature = "time-picker")]
#[test]
fn time_picker_author_registry_matches_the_runtime_exact_slot_contract() {
    let registry = WidgetFactoryRegistry::new();
    assert_eq!(
        registry.layout_descriptor("TimePicker").unwrap().capability,
        WidgetLayoutCapability::Slot
    );
    let descriptor = registry.descriptor("TimePicker").unwrap();
    assert_eq!(descriptor.child_policy, WidgetChildPolicy::None);
    assert!(
        descriptor
            .style_properties
            .iter()
            .any(|field| field == "size")
    );
    assert!(
        !descriptor
            .style_properties
            .iter()
            .any(|field| field == "spacing")
    );
    use crate::widgets::widget::WidgetSurface;
    let mut picker = crate::TimePicker::new();
    assert_eq!(picker.layout_support(), crate::layout::LayoutSupport::Slot);
    assert_eq!(
        picker.measure_with(crate::layout::MeasureInput::tight(Vec2::new(180., 40.))),
        Vec2::new(180., 40.),
        "runtime measurement must honor the parent's definite size"
    );
    assert_eq!(
        picker.measure_with(crate::layout::MeasureInput::loose(Vec2::new(80., 20.))),
        Vec2::new(80., 20.),
        "runtime measurement must honor bounded constraints"
    );
    let slot = math::Rect::from_min_max(Vec2::new(11., 17.), Vec2::new(191., 57.));
    picker.arrange_in_slot(slot);
    assert_eq!(
        picker.bounds(),
        slot,
        "descriptor must describe the actual runtime arrangement"
    );
}
