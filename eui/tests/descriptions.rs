//! Descriptions 独立消费方回归；Native/Web 视觉由实际 Showcase 另验。
use eui::*;

#[test]
fn feature_gate_has_one_real_descriptor_and_an_explicit_missing_capability() {
    let registry = WidgetFactoryRegistry::new();
    assert_eq!(
        WidgetFactoryRegistry::optional_feature("Descriptions"),
        Some("descriptions")
    );
    assert_eq!(
        registry.contains("Descriptions"),
        cfg!(feature = "descriptions")
    );
    assert_eq!(
        WidgetFactoryRegistry::unavailable_feature("Descriptions"),
        (!cfg!(feature = "descriptions")).then_some("descriptions")
    );
    // Item/Extra 是专用结构，不能变成可独立实例化的虚假控件。
    assert!(!registry.contains("DescriptionItem"));
    assert!(!registry.contains("Extra"));
    #[cfg(not(feature = "descriptions"))]
    {
        let document = UiDocument::parse("<Descriptions/>").unwrap();
        let error = document
            .build(&StyleSheet::default(), &registry)
            .err()
            .unwrap();
        assert!(error.to_string().contains("descriptions"));
        let error = document
            .validate_authoring(&StyleSheet::default(), &registry)
            .err()
            .unwrap();
        assert!(error.to_string().contains("descriptions"));
    }
}

#[cfg(feature = "descriptions")]
mod enabled {
    use super::*;
    use math::{Rect, Vec2};
    const SIZE: Vec2 = Vec2::new(600., 400.);

    fn table(items: Vec<DescriptionItem>) -> Descriptions {
        let mut table = Descriptions::new();
        table.set_items(items).unwrap();
        table
    }
    fn item(key: &str) -> DescriptionItem {
        DescriptionItem::text(key, "字段", "内容")
    }
    fn finite(rect: Rect) {
        for n in [rect.min.x, rect.min.y, rect.max.x, rect.max.y] {
            assert!(n.is_finite(), "{rect:?}");
        }
        assert!(rect.max.x >= rect.min.x && rect.max.y >= rect.min.y);
    }
    fn build_pair(xml: &str, valid: bool) {
        let doc = UiDocument::parse(xml).unwrap();
        let registry = WidgetFactoryRegistry::new();
        assert_eq!(
            doc.validate_authoring(&StyleSheet::default(), &registry)
                .is_ok(),
            valid,
            "author: {xml}"
        );
        assert_eq!(
            doc.build(&StyleSheet::default(), &registry).is_ok(),
            valid,
            "build: {xml}"
        );
    }

    #[test]
    fn color_only_theme_changes_paint_but_metric_setters_request_layout() {
        let mut d = table(vec![item("a")]);
        d.apply_theme(&Theme::dark());
        d.layout(Vec2::ZERO, SIZE);
        d.mark_clean();
        let mut theme = Theme::dark();
        theme.palette.muted = math::Color32::from_rgb(1, 2, 3);
        d.apply_theme(&theme);
        assert_eq!(d.invalidation(), WidgetInvalidation::Paint);
        d.mark_clean();
        d.set_size(DescriptionSize::Small);
        assert_eq!(d.invalidation(), WidgetInvalidation::Layout);
    }

    #[test]
    fn xml_without_css_rethemes_outer_surfaces_and_preserves_child_identity_and_value() {
        let xml = r#"<Descriptions id="details" title="信息" bordered="true"><DescriptionItem key="state" label="状态"><Checkbox id="value" text="保留" checked="true"/></DescriptionItem></Descriptions>"#;
        let mut ui = DeclarativeUi::new_with_theme(
            xml,
            "",
            &WidgetFactoryRegistry::new(),
            Default::default(),
            Theme::dark(),
            FontAtlas::default(),
        )
        .unwrap();
        let owner = ui.output().id("details").unwrap();
        let child = ui.output().id("value").unwrap();
        ui.runtime_mut().update(SIZE);
        let before = ui
            .runtime()
            .scene()
            .with_widget(owner, |w| {
                *w.as_any().downcast_ref::<Descriptions>().unwrap().style()
            })
            .unwrap();
        ui.set_theme(Theme::light()).unwrap();
        ui.runtime_mut().update(SIZE);
        ui.runtime()
            .scene()
            .with_widget(owner, |w| {
                let actual = w.as_any().downcast_ref::<Descriptions>().unwrap().style();
                let expected = DescriptionsStyle::from_theme(&Theme::light());
                assert_ne!(actual.background, before.background);
                assert_eq!(actual.background, expected.background);
                assert_eq!(actual.title_color, expected.title_color);
                assert_eq!(actual.label_background, expected.label_background);
            })
            .unwrap();
        assert_eq!(ui.output().id("value"), Some(child));
        assert_eq!(
            ui.runtime().scene().with_widget(child, |w| w
                .as_any()
                .downcast_ref::<Checkbox>()
                .unwrap()
                .is_checked()),
            Some(true)
        );
    }

    #[test]
    fn painted_label_surface_does_not_overlap_the_real_child_content() {
        let label_color = math::Color32::from_rgb(251, 17, 197);
        for size in [
            DescriptionSize::Large,
            DescriptionSize::Medium,
            DescriptionSize::Small,
        ] {
            for direction in [DescriptionLayout::Horizontal, DescriptionLayout::Vertical] {
                for width in [600., 160., 40.] {
                    let mut d = table(vec![DescriptionItem::new(
                        "child",
                        "字段",
                        Box::new(Button::new("实际内容")),
                    )]);
                    d.set_column(1).unwrap();
                    d.set_bordered(true);
                    d.set_size(size);
                    d.set_layout(direction);
                    d.style_mut().label_background = label_color;
                    d.layout(Vec2::ZERO, Vec2::new(width, 1000.));
                    let child = d.items()[0].content().bounds();
                    let mut font = FontAtlas::default();
                    let mut renderer = Renderer::new(&mut font, None);
                    d.render(&mut renderer);
                    let mesh = renderer.into_mesh();
                    let vertices: Vec<_> = mesh
                        .vertices
                        .iter()
                        .filter(|v| v.color == label_color)
                        .collect();
                    assert!(!vertices.is_empty(), "missing real label fill");
                    let painted_edge = vertices
                        .iter()
                        .map(|v| {
                            if direction == DescriptionLayout::Horizontal {
                                v.pos.x.min(v.clip_max.x)
                            } else {
                                v.pos.y.min(v.clip_max.y)
                            }
                        })
                        .fold(f32::NEG_INFINITY, f32::max);
                    let child_start = if direction == DescriptionLayout::Horizontal {
                        child.min.x
                    } else {
                        child.min.y
                    };
                    assert!(
                        child_start + 1.1 >= painted_edge,
                        "size={size:?} direction={direction:?} width={width} child_start={child_start} painted_edge={painted_edge}"
                    );
                }
            }
        }
    }

    #[test]
    fn horizontal_bordered_spans_expand_value_and_keep_logical_column_label_edges_aligned() {
        let mut span = item("span");
        span.set_span(DescriptionSpan::Columns(2)).unwrap();
        let mut fill = item("fill");
        fill.set_span(DescriptionSpan::Filled).unwrap();
        let mut d = table(vec![
            item("first"),
            item("second"),
            item("third"),
            span,
            item("tail"),
            fill,
        ]);
        d.set_column(3).unwrap();
        d.set_bordered(true);
        d.layout(Vec2::ZERO, Vec2::new(900., 1000.));
        let cells = d.items();
        let edge = cells[0].label_region_bounds().max.x;
        assert!(
            (cells[3].label_region_bounds().max.x - edge).abs() < 0.01,
            "span label must align with the ordinary cell in the same logical column"
        );
        assert!(
            (cells[5].label_region_bounds().max.x - edge).abs() < 0.01,
            "filled label must align with the ordinary first column"
        );
        assert!(cells[3].content_bounds().width() > cells[0].content_bounds().width());
        assert!(cells[5].content_bounds().width() > cells[3].content_bounds().width());
    }

    #[test]
    fn horizontal_plain_spans_expand_value_and_keep_content_starts_aligned() {
        let mut span = item("span");
        span.set_span(DescriptionSpan::Columns(2)).unwrap();
        let mut fill = item("fill");
        fill.set_span(DescriptionSpan::Filled).unwrap();
        let mut d = table(vec![
            item("first"),
            item("second"),
            item("third"),
            span,
            item("tail"),
            fill,
        ]);
        d.set_column(3).unwrap();
        d.set_bordered(false);
        d.layout(Vec2::ZERO, Vec2::new(900., 1000.));
        let cells = d.items();
        let start = cells[0].content_bounds().min.x;
        assert!(
            (cells[3].content_bounds().min.x - start).abs() < 0.01,
            "plain span content must start at the ordinary first-column value edge"
        );
        assert!(
            (cells[5].content_bounds().min.x - start).abs() < 0.01,
            "plain filled content must start at the ordinary first-column value edge"
        );
        assert!(cells[3].content_bounds().width() > cells[0].content_bounds().width());
        assert!(cells[5].content_bounds().width() > cells[3].content_bounds().width());
    }

    #[test]
    fn invalid_setters_retain_the_previous_author_configuration() {
        let mut d = table(vec![item("original")]);
        assert!(d.set_column(0).is_err());
        assert_eq!(d.effective_columns(800.), 3);
        assert!(d.set_items(vec![item("same"), item("same")]).is_err());
        assert_eq!(d.items().len(), 1);
        assert_eq!(d.items()[0].key(), "original");
        for invalid in [
            vec![(f32::NAN, 2)],
            vec![(-1., 2)],
            vec![(100., 0)],
            vec![(100., 2), (100., 3)],
        ] {
            assert!(d.set_responsive_columns(invalid).is_err());
            assert_eq!(d.effective_columns(800.), 3);
        }
        let mut valid = item("span");
        assert!(valid.set_span(DescriptionSpan::Columns(0)).is_err());
    }

    #[test]
    fn stable_key_reorder_keeps_item_and_child_identities_and_rejects_partial_orders() {
        let mut d = table(vec![item("a"), item("b")]);
        let before: Vec<_> = d
            .items()
            .iter()
            .map(|i| (i.key().to_string(), i.id(), i.content().id()))
            .collect();
        d.reorder(&["b", "a"]).unwrap();
        for (key, item_id, child_id) in &before {
            let current = d.items().iter().find(|i| i.key() == key).unwrap();
            assert_eq!(current.id(), *item_id);
            assert_eq!(current.content().id(), *child_id);
        }
        for invalid in [vec!["a"], vec!["a", "a"], vec!["a", "missing"]] {
            assert!(d.reorder(&invalid).is_err());
            assert_eq!(d.items()[0].key(), "b");
        }
    }

    #[test]
    fn responsive_columns_use_the_container_and_measure_long_text() {
        let mut d = table(vec![DescriptionItem::text(
            "long",
            "说明",
            "Long content wraps across many words and lines. ".repeat(20),
        )]);
        d.set_column(1).unwrap();
        let wide = d.measure(LayoutConstraints::loose(Vec2::new(600., 5000.)));
        let narrow = d.measure(LayoutConstraints::loose(Vec2::new(180., 5000.)));
        assert!(narrow.y > wide.y, "narrow={narrow:?}, wide={wide:?}");
        d.set_responsive_columns(vec![(0., 1), (400., 2), (700., 3)])
            .unwrap();
        assert_eq!(d.effective_columns(399.), 1);
        assert_eq!(d.effective_columns(400.), 2);
        assert_eq!(d.effective_columns(700.), 3);
    }

    #[test]
    fn span_overflow_starts_a_new_row_and_filled_uses_remaining_columns() {
        let a = item("a");
        let mut b = item("b");
        b.set_span(DescriptionSpan::Columns(3)).unwrap();
        let c = item("c");
        let mut fill = item("fill");
        fill.set_span(DescriptionSpan::Filled).unwrap();
        let mut d = table(vec![a, b, c, fill, item("next")]);
        d.layout(Vec2::ZERO, SIZE);
        let cells = d.items();
        assert!(cells[1].bounds().min.y >= cells[0].bounds().max.y);
        assert!(cells[2].bounds().min.y >= cells[1].bounds().max.y);
        assert_eq!(cells[2].bounds().min.y, cells[3].bounds().min.y);
        assert!(cells[3].bounds().max.x > cells[2].bounds().max.x);
        assert!(cells[4].bounds().min.y >= cells[3].bounds().max.y);
    }

    #[test]
    fn degenerate_constraints_and_layout_never_leak_nonfinite_geometry() {
        for size in [
            Vec2::ZERO,
            Vec2::new(1., 1.),
            Vec2::new(f32::NAN, f32::INFINITY),
            Vec2::new(-1., -1.),
        ] {
            let mut d = table(vec![item("a"), item("b")]);
            d.layout(Vec2::ZERO, size);
            finite(d.bounds());
            for cell in d.items() {
                finite(cell.bounds());
                finite(cell.label_bounds());
                finite(cell.content_bounds());
            }
        }
    }

    #[test]
    fn real_children_keep_business_state_and_route_click_focus_and_accessibility() {
        let mut checkbox = Checkbox::new("已确认");
        checkbox.set_checked(true);
        let check = checkbox.id();
        let button = Button::new("打开");
        let button_id = button.id();
        let extra = Button::new("更多");
        let extra_id = extra.id();
        let mut d = table(vec![
            DescriptionItem::new("value", "状态", Box::new(checkbox)),
            DescriptionItem::new("action", "操作", Box::new(button)),
        ]);
        let owner = d.id();
        d.set_extra(Some(Box::new(extra))).unwrap();
        let mut runtime = UiRuntime::new(UiScene::new(d));
        runtime.update(SIZE);
        runtime.set_theme(Theme::light()).unwrap();
        runtime.update(SIZE);
        assert_eq!(
            runtime.scene().with_widget(check, |w| w
                .as_any()
                .downcast_ref::<Checkbox>()
                .unwrap()
                .is_checked()),
            Some(true)
        );
        assert!(
            runtime
                .scene()
                .semantics_tree()
                .unwrap()
                .find(button_id)
                .is_some()
        );
        assert!(
            runtime
                .scene()
                .semantics_tree()
                .unwrap()
                .find(extra_id)
                .is_some()
        );
        runtime.focus_widget(button_id);
        runtime.update(SIZE);
        assert_eq!(runtime.scene().focused_widget(), Some(button_id));
        let point = runtime
            .scene()
            .with_widget(button_id, |w| (w.bounds().min + w.bounds().max) * 0.5)
            .unwrap();
        runtime.pointer_moved(point);
        runtime.pointer_pressed();
        runtime.pointer_released();
        let frame = runtime.update(SIZE);
        assert_eq!(
            frame
                .actions
                .iter()
                .filter(|a| a.source == button_id && a.kind == UiActionKind::Activated)
                .count(),
            1
        );
        assert!(frame.actions.iter().all(|a| a.source != owner));
        runtime.perform_semantics_action(SemanticsActionRequest {
            target: extra_id,
            action: SemanticsAction::Activate,
        });
        assert_eq!(
            runtime
                .update(SIZE)
                .actions
                .iter()
                .filter(|a| a.source == extra_id && a.kind == UiActionKind::Activated)
                .count(),
            1
        );
        runtime.scene_mut().with_widget_mut(button_id, |w| {
            w.as_any_mut()
                .downcast_mut::<Button>()
                .unwrap()
                .set_enabled(false)
        });
        runtime.perform_semantics_action(SemanticsActionRequest {
            target: button_id,
            action: SemanticsAction::Activate,
        });
        assert!(runtime.update(SIZE).actions.is_empty());
    }

    #[test]
    fn layout_variants_and_programmatic_setters_are_silent_and_owner_disable_blocks_children() {
        let button = Button::new("操作");
        let child = button.id();
        let d = table(vec![DescriptionItem::new(
            "action",
            "操作",
            Box::new(button),
        )]);
        let owner = d.id();
        let mut runtime = UiRuntime::new(UiScene::new(d));
        runtime.update(SIZE);
        for size in [
            DescriptionSize::Large,
            DescriptionSize::Medium,
            DescriptionSize::Small,
        ] {
            runtime.scene_mut().with_widget_mut(owner, |w| {
                let d = w.as_any_mut().downcast_mut::<Descriptions>().unwrap();
                d.set_size(size);
                d.set_layout(DescriptionLayout::Vertical);
                d.set_bordered(true);
                d.set_colon(false);
                d.set_title("标题").unwrap();
            });
            assert!(runtime.update(SIZE).actions.is_empty());
            runtime
                .scene()
                .with_widget(owner, |w| {
                    let d = w.as_any().downcast_ref::<Descriptions>().unwrap();
                    let item = &d.items()[0];
                    assert!(item.content_bounds().min.y >= item.label_bounds().max.y);
                    finite(item.bounds());
                })
                .unwrap();
        }
        runtime.scene_mut().with_widget_mut(owner, |w| {
            w.as_any_mut()
                .downcast_mut::<Descriptions>()
                .unwrap()
                .set_enabled(false)
        });
        runtime.perform_semantics_action(SemanticsActionRequest {
            target: child,
            action: SemanticsAction::Activate,
        });
        assert!(runtime.update(SIZE).actions.is_empty());
        runtime.focus_widget(child);
        runtime.update(SIZE);
        assert_ne!(runtime.scene().focused_widget(), Some(child));
    }

    #[test]
    fn declarative_css_ownership_survives_theme_and_keeps_real_text_shortcuts() {
        let xml = r#"<Descriptions id="details" responsive-columns="0:1,400:2"><DescriptionItem key="text" label="字段" text="很长的文字内容"/></Descriptions>"#;
        let css = "Descriptions { font-size: 20; padding: 8; label-color: #123456; }";
        let mut ui = DeclarativeUi::new_with_theme(
            xml,
            css,
            &WidgetFactoryRegistry::new(),
            Default::default(),
            Theme::dark(),
            FontAtlas::default(),
        )
        .unwrap();
        let owner = ui.output().id("details").unwrap();
        ui.set_theme(Theme::light()).unwrap();
        ui.runtime()
            .scene()
            .with_widget(owner, |w| {
                let d = w.as_any().downcast_ref::<Descriptions>().unwrap();
                assert_eq!(d.style().font_size, 20.);
                assert_eq!(d.style().padding, Vec2::splat(8.));
                assert_eq!(
                    d.style().label_color,
                    math::Color32::from_rgb(0x12, 0x34, 0x56)
                );
                assert!(d.items()[0].content().as_any().is::<Typography>());
                assert_eq!(d.effective_columns(399.), 1);
                assert_eq!(d.effective_columns(400.), 2);
            })
            .unwrap();
    }

    #[test]
    fn author_validation_and_real_build_agree_on_structure_and_invalid_values() {
        build_pair(
            r#"<Descriptions title="资料" column="2"><DescriptionItem key="a" label="名称"><Label text="Cell"/></DescriptionItem><DescriptionItem key="b" label="操作" span="filled"><Button text="打开"/></DescriptionItem><Extra><Button text="更多"/></Extra></Descriptions>"#,
            true,
        );
        for xml in [
            r#"<Descriptions column="0"/>"#,
            r#"<Descriptions responsive-columns="1:2"/>"#,
            r#"<Descriptions responsive-columns="0:1,NaN:2"/>"#,
            r#"<Descriptions responsive-columns="0:1,500:2,400:3"/>"#,
            r#"<Descriptions><DescriptionItem key="a" text="value"><Label/></DescriptionItem></Descriptions>"#,
            r#"<Descriptions><DescriptionItem key="" text="value"/></Descriptions>"#,
            r#"<Descriptions><DescriptionItem key="a" unknown="value" text="value"/></Descriptions>"#,
            r#"<Descriptions><Extra/></Descriptions>"#,
            r#"<Descriptions layout="diagonal"/>"#,
            r#"<Descriptions size="huge"/>"#,
            r#"<Descriptions colon="maybe"/>"#,
            r#"<Descriptions><Button/></Descriptions>"#,
            r#"<Descriptions><DescriptionItem key="a" label="A"/></Descriptions>"#,
            r#"<Descriptions><DescriptionItem key="a" label="A"><Label/><Label/></DescriptionItem></Descriptions>"#,
            r#"<Descriptions><DescriptionItem key="a"><Label/></DescriptionItem><DescriptionItem key="a"><Label/></DescriptionItem></Descriptions>"#,
            r#"<Descriptions><DescriptionItem key="a" span="0"><Label/></DescriptionItem></Descriptions>"#,
            r#"<Descriptions><Extra><Button/></Extra><Extra><Button/></Extra></Descriptions>"#,
            r#"<Descriptions><Extra><Button/><Button/></Extra></Descriptions>"#,
        ] {
            build_pair(xml, false);
        }
    }
}
