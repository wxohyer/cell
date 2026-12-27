use crate::widgets::widget::{BoundedSemanticsWidget, WidgetExt, WidgetSurface};
use super::*;

struct OverflowPaint {
    id: WidgetId,
    bounds: Rect,
    color: Color32,
}
impl OverflowPaint {
    fn new(color: Color32) -> Self {
        Self {
            id: WidgetId::new_v4(),
            bounds: zero_rect(),
            color,
        }
    }
}
impl Widget for OverflowPaint {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(220., 160.)
    }
    fn layout(&mut self, origin: Vec2, _: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + self.preferred_size());
    }
    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rect(
            Rect::from_min_max(
                self.bounds.min - Vec2::splat(1000.),
                self.bounds.max + Vec2::splat(1000.),
            ),
            Some(self.color),
            None,
        );
    }
    fn mark_clean(&mut self) {}
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
        if false {
            crate::widgets::widget::WidgetInvalidation::Layout
        } else {
            crate::widgets::widget::WidgetInvalidation::Clean
        }
    }
}

#[test]
fn bounded_fixed_slots_follow_motion_and_independent_painted_body_clips() {
    let colors = [
        Color32::from_rgb(231, 11, 17),
        Color32::from_rgb(17, 229, 13),
    ];
    let mut collapse = Collapse::new();
    let mut first =
        CollapseItem::new("one", "One", OverflowPaint::new(colors[0])).with_expanded(true);
    let extra = crate::Button::new("header extra");
    let extra_id = extra.id();
    first.set_header_extra(Box::new(extra), 160., 8.);
    collapse.add_item(first).unwrap();
    collapse
        .add_item(CollapseItem::new(
            "two",
            "Two",
            OverflowPaint::new(colors[1]),
        ))
        .unwrap();
    let body_ids = collapse
        .items
        .iter()
        .map(|i| i.content.id())
        .collect::<Vec<_>>();
    assert_eq!(collapse.bounded_semantics_child_count(), Some(4));
    assert_eq!(
        collapse.bounded_semantics_child(0).map(Widget::id),
        Some(extra_id)
    );
    assert!(collapse.bounded_semantics_child(2).is_none());
    assert!(collapse.bounded_semantics_child(3).is_none());
    assert!(collapse.bounded_semantics_child(4).is_none());
    assert!(collapse.bounded_semantics_child_mut(usize::MAX).is_none());
    assert!(collapse.bounded_semantics_child_clip(4).is_none());
    collapse.set_expanded("two", true);
    assert!(
        collapse.bounded_semantics_child(3).is_none(),
        "target expanded is not active motion yet"
    );
    for (open, delta) in [(true, 0.06), (false, 0.025), (true, 1.)] {
        collapse.set_expanded("two", open);
        collapse.advance_motion(delta, MotionTheme::default());
        collapse.layout(Vec2::new(23., 37.), Vec2::new(400., 600.));
        assert!(collapse.items[1].motion.value() > 0.);
        for index in 0..4 {
            let immutable = collapse.bounded_semantics_child(index).map(Widget::id);
            assert_eq!(
                immutable,
                collapse.bounded_semantics_child_mut(index).map(|w| w.id())
            );
        }
        assert_eq!(
            collapse.bounded_semantics_child(3).map(Widget::id),
            Some(body_ids[1])
        );
        assert!(collapse.bounded_semantics_child_clip(0).is_none());
        let mut atlas = FontAtlas::default();
        let mut renderer = Renderer::new(&mut atlas, None);
        collapse.render(&mut renderer);
        let mesh = renderer.into_mesh();
        for (i, color) in colors.into_iter().enumerate() {
            let clip = collapse.bounded_semantics_child_clip(2 * i + 1).unwrap();
            assert_eq!(clip, collapse.items[i].body_bounds);
            let vertices = mesh
                .vertices
                .iter()
                .filter(|v| v.color == color)
                .collect::<Vec<_>>();
            assert_eq!(vertices.len(), 4, "one unmodified solid rectangle quad");
            // graphics::add_rect_with_clip 保留原始四边形；
            // 生产 ui.wgsl 片元着色器丢弃屏幕位置处于
            // 顶点 clip_min/clip_max 外部的片元，因此 CPU 坐标
            // 刻意允许越界。
            assert!(
                vertices
                    .iter()
                    .all(|v| v.clip_min == clip.min && v.clip_max == clip.max)
            );
            let raw_min = vertices.iter().fold(Vec2::splat(f32::INFINITY), |p, v| {
                Vec2::new(p.x.min(v.pos.x), p.y.min(v.pos.y))
            });
            let raw_max = vertices
                .iter()
                .fold(Vec2::splat(f32::NEG_INFINITY), |p, v| {
                    Vec2::new(p.x.max(v.pos.x), p.y.max(v.pos.y))
                });
            assert!(
                raw_min.x < clip.min.x
                    && raw_min.y < clip.min.y
                    && raw_max.x > clip.max.x
                    && raw_max.y > clip.max.y,
                "fixture must draw beyond every body edge so shader clipping is necessary"
            );
            let effective_min = Vec2::new(
                raw_min.x.max(vertices[0].clip_min.x),
                raw_min.y.max(vertices[0].clip_min.y),
            );
            let effective_max = Vec2::new(
                raw_max.x.min(vertices[0].clip_max.x),
                raw_max.y.min(vertices[0].clip_max.y),
            );
            assert_eq!(Rect::from_min_max(effective_min, effective_max), clip);
            // 对照此条目独立绘制的正文采样实际着色器裁剪边界，
            // 额外覆盖四个越界像素。
            let center = (clip.min + clip.max) * 0.5;
            let shader_keeps = |p: Vec2| {
                !(p.x < vertices[0].clip_min.x
                    || p.x > vertices[0].clip_max.x
                    || p.y < vertices[0].clip_min.y
                    || p.y > vertices[0].clip_max.y)
            };
            assert!(shader_keeps(center));
            for outside in [
                Vec2::new(clip.min.x - 1., center.y),
                Vec2::new(clip.max.x + 1., center.y),
                Vec2::new(center.x, clip.min.y - 1.),
                Vec2::new(center.x, clip.max.y + 1.),
            ] {
                assert!(
                    outside.x > raw_min.x
                        && outside.x < raw_max.x
                        && outside.y > raw_min.y
                        && outside.y < raw_max.y
                );
                assert!(
                    !shader_keeps(outside),
                    "overflow fragment must be discarded for this item"
                );
            }
        }
    }
    collapse.set_expanded("two", false);
    collapse.advance_motion(1., MotionTheme::default());
    collapse.layout(Vec2::ZERO, Vec2::new(400., 600.));
    assert!(collapse.bounded_semantics_child(3).is_none());
    let clip = collapse.bounded_semantics_child_clip(3).unwrap();
    assert_eq!(clip.min, clip.max);
    collapse.set_expanded("two", true);
    collapse.advance_motion(1., MotionTheme::default());
    assert_eq!(
        collapse.bounded_semantics_child(3).unwrap().id(),
        body_ids[1]
    );
}

#[test]
fn identical_active_keys_leave_clean_layout_but_changed_keys_still_animate() {
    let mut collapse = Collapse::new();
    collapse.add_item(item("one", true)).unwrap();
    collapse.add_item(item("two", false)).unwrap();
    let id = collapse.id();
    let mut scene = crate::UiScene::new(collapse);
    let size = Vec2::new(320., 400.);
    scene.update(size, crate::UiInput::default());
    for _ in 0..8 {
        scene.with_widget_mut_preserving_structure(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<Collapse>()
                .unwrap()
                .set_active_keys(["one"]);
        });
        let frame = scene.update(size, crate::UiInput::default());
        assert_eq!(frame.timings.layout_passes, 0);
        assert!(frame.timings.base_mesh_reused);
        assert!(!frame.animations_active);
    }
    scene.with_widget_mut_preserving_structure(id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<Collapse>()
            .unwrap()
            .set_active_keys(["two"]);
    });
    let changed = scene.update(
        size,
        crate::UiInput {
            delta_seconds: 1. / 60.,
            ..Default::default()
        },
    );
    assert!(changed.timings.layout_passes > 0);
    assert!(changed.animations_active);
    assert_eq!(
        scene.with_widget(id, |widget| {
            widget
                .as_any()
                .downcast_ref::<Collapse>()
                .unwrap()
                .active_keys()
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
        }),
        Some(vec!["two".to_owned()])
    );
}
use crate::widgets::{Label, Panel, PointerState, UiInput, UiScene};
use crate::{font::FontAtlas, renderer::Renderer};
use cell_graphics::UiPrimitiveKind;

#[test]
fn stretched_slot_fills_width_without_changing_intrinsic_measurement() {
    let mut collapse = Collapse::new();
    collapse.add_item(item("slot", true)).unwrap();
    let preferred = collapse.preferred_size();
    let rect = Rect::from_min_max(Vec2::new(20., 30.), Vec2::new(420., 30. + preferred.y));
    collapse.arrange_in_slot(rect);
    assert_eq!(collapse.bounds(), rect);
    assert_eq!(collapse.item("slot").unwrap().header_bounds.width(), 400.);
    assert_eq!(collapse.preferred_size(), preferred);
}

fn item(key: &str, expanded: bool) -> CollapseItem {
    let mut item = CollapseItem::new(key, format!("Panel {key}"), Label::new("content"));
    item.snap_expanded(expanded);
    item
}

#[test]
fn disabled_header_keeps_focus_while_body_and_enabled_header_route_normally() {
    let document = crate::UiDocument::parse(
        r#"
    <VBox>
      <TextInput id="outside" submit-on-blur="true"/>
      <Collapse id="group" body-padding="12">
        <CollapseItem key="locked" label="Locked" expanded="true" collapsible="disabled">
          <VBox>
            <TextInput id="inside"/>
            <Button id="button" text="Action"/>
          </VBox>
        </CollapseItem>
        <CollapseItem key="other" label="Other"><Label text="content"/></CollapseItem>
      </Collapse>
    </VBox>"#,
    )
    .unwrap();
    let mut output = document
        .build(
            &crate::StyleSheet::default(),
            &crate::WidgetFactoryRegistry::new(),
        )
        .unwrap();
    let outside = output.id("outside").unwrap();
    let inside = output.id("inside").unwrap();
    let button = output.id("button").unwrap();
    let group = output.id("group").unwrap();
    let mut scene = UiScene::from_boxed(output.take_root());
    let size = Vec2::new(400., 400.);
    scene.update(size, UiInput::default());
    let center = |bounds: Rect| (bounds.min + bounds.max) * 0.5;
    let (locked, other) = scene
        .with_widget(group, |widget| {
            let collapse = widget.as_any().downcast_ref::<Collapse>().unwrap();
            (
                collapse.item("locked").unwrap().header_bounds,
                collapse.item("other").unwrap().header_bounds,
            )
        })
        .unwrap();
    let inside_point = scene
        .with_widget(inside, |widget| center(widget.bounds()))
        .unwrap();
    let button_point = scene
        .with_widget(button, |widget| center(widget.bounds()))
        .unwrap();
    let padding = Vec2::new(center(locked).x, locked.max.y + 3.);

    for (point, focused) in [
        (center(locked), outside),
        (inside_point, inside),
        (button_point, button),
        (padding, group),
        (center(other), group),
    ] {
        scene.request_focus(outside);
        scene.update(size, UiInput::default());
        let mut submitted = false;
        for down in [true, false] {
            let frame = scene.update(
                size,
                UiInput {
                    pointer: Some(PointerState {
                        position: point,
                        pressed: down,
                        released: !down,
                    }),
                    pointer_pressed: down,
                    ..Default::default()
                },
            );
            submitted |= frame
                .actions
                .iter()
                .any(|action| action.source == outside && action.kind == UiActionKind::Submitted);
        }
        assert_eq!(scene.focused_widget(), Some(focused));
        assert_eq!(submitted, focused != outside);
    }
}

#[test]
fn registered_collapse_header_icons_respect_clip_and_disabled_color() {
    let mut collapse = Collapse::new();
    let mut first = item("one", false).with_icon_ref(IconRef::from_static("test/one"));
    first.set_trigger(CollapseTrigger::Disabled);
    first.set_label("");
    first.set_show_arrow(false);
    collapse.add_item(first).unwrap();
    collapse
        .add_item(item("two", false).with_icon_ref(IconRef::from_static("test/two")))
        .unwrap();
    collapse.layout(Vec2::ZERO, Vec2::new(300.0, 200.0));
    let rect = collapse.items[0].icon_bounds.unwrap();
    assert_eq!(rect.size(), Vec2::splat(collapse.style.icon_size));
    let mut collector = IconRequestCollector::new(collapse.items[0].header_bounds, 2.0);
    collapse.collect_icon_requests(&mut collector);
    assert_eq!(collector.len(), 1);
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    collapse.render(&mut renderer);
    let mesh = renderer.into_mesh();
    assert!(mesh.vertices.iter().any(|vertex| {
        vertex.color == collapse.style.disabled_text_color
            && vertex.pos.x >= rect.min.x - 1.0
            && vertex.pos.x <= rect.max.x + 1.0
    }));
    collapse.items_mut()[0].set_icon_ref(None);
    collapse.layout(Vec2::ZERO, Vec2::new(300.0, 200.0));
    assert!(collapse.items[0].icon_bounds.is_none());
    let mut collector = IconRequestCollector::new(collapse.items[0].header_bounds, 2.0);
    collapse.collect_icon_requests(&mut collector);
    assert!(collector.is_empty());
}

#[test]
fn rejects_duplicate_keys() {
    let mut collapse = Collapse::new();
    collapse.add_item(item("one", false)).unwrap();
    assert_eq!(
        collapse.add_item(item("one", false)).unwrap_err(),
        CollapseError::DuplicateKey("one".into())
    );
}

#[test]
fn accordion_keeps_only_one_item_expanded() {
    let mut collapse = Collapse::new();
    collapse.set_accordion(true);
    collapse.add_item(item("one", true)).unwrap();
    collapse.add_item(item("two", true)).unwrap();
    assert_eq!(collapse.active_keys(), vec!["one"]);
    assert!(collapse.set_expanded("two", true));
    assert_eq!(collapse.active_keys(), vec!["two"]);
}

#[test]
fn header_click_emits_active_keys_and_starts_animation() {
    let mut collapse = Collapse::new();
    collapse.add_item(item("one", false)).unwrap();
    collapse.layout(Vec2::ZERO, Vec2::new(400.0, 400.0));
    let pointer = Vec2::new(60.0, 20.0);
    collapse.update_interaction(EventState {
        pointer: Some(PointerState {
            position: pointer,
            pressed: true,
            released: false,
        }),
        ..EventState::default()
    });
    let event = collapse
        .update_interaction(EventState {
            pointer: Some(PointerState {
                position: pointer,
                pressed: false,
                released: true,
            }),
            ..EventState::default()
        })
        .unwrap();
    assert_eq!(event.key, "one");
    assert!(event.expanded);
    assert_eq!(event.active_keys, vec!["one"]);
    assert!(collapse.needs_frame());
}

#[test]
fn icon_trigger_ignores_header_text_clicks() {
    let mut collapse = Collapse::new();
    let mut first = item("one", false);
    first.set_trigger(CollapseTrigger::Icon);
    collapse.add_item(first).unwrap();
    collapse.layout(Vec2::ZERO, Vec2::new(400.0, 400.0));
    let pointer = Vec2::new(120.0, 20.0);
    collapse.update_interaction(EventState {
        pointer: Some(PointerState {
            position: pointer,
            pressed: true,
            released: false,
        }),
        ..EventState::default()
    });
    assert!(
        collapse
            .update_interaction(EventState {
                pointer: Some(PointerState {
                    position: pointer,
                    pressed: false,
                    released: true,
                }),
                ..EventState::default()
            })
            .is_none()
    );
    assert!(collapse.active_keys().is_empty());
}

#[test]
fn scene_dispatches_collapse_event_on_release() {
    let mut collapse = Collapse::new();
    let collapse_id = collapse.id();
    collapse.add_item(item("one", false)).unwrap();
    let mut root = Panel::new();
    root.push(collapse);
    let mut scene = UiScene::new(root);
    let pointer = Vec2::new(24.0, 24.0);
    scene.update(
        Vec2::new(400.0, 300.0),
        UiInput {
            pointer: Some(PointerState {
                position: pointer,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..UiInput::default()
        },
    );
    let frame = scene.update(
        Vec2::new(400.0, 300.0),
        UiInput {
            pointer: Some(PointerState {
                position: pointer,
                pressed: false,
                released: true,
            }),
            delta_seconds: 1.0,
            ..UiInput::default()
        },
    );
    assert_eq!(frame.actions.len(), 1);
    assert_eq!(frame.actions[0].source, collapse_id);
    assert_eq!(frame.actions[0].kind, UiActionKind::Expanded);
    assert_eq!(
        frame.actions[0].value,
        UiActionValue::Expansion {
            key: "one".to_owned(),
            active_keys: vec!["one".to_owned()],
        }
    );
    let collapse = scene
        .widget(collapse_id)
        .and_then(|widget| widget.as_any().downcast_ref::<Collapse>())
        .unwrap();
    assert!(collapse.bounds().height() > collapse.header_height());

    scene.update(
        Vec2::new(400.0, 300.0),
        UiInput {
            pointer: Some(PointerState {
                position: pointer,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..UiInput::default()
        },
    );
    scene.update(
        Vec2::new(400.0, 300.0),
        UiInput {
            pointer: Some(PointerState {
                position: pointer,
                pressed: false,
                released: true,
            }),
            delta_seconds: 1.0,
            ..UiInput::default()
        },
    );
    let collapse = scene
        .widget(collapse_id)
        .and_then(|widget| widget.as_any().downcast_ref::<Collapse>())
        .unwrap();
    assert!((collapse.bounds().height() - collapse.header_height()).abs() < 0.01);
}

#[test]
fn outer_border_is_the_last_geometry_painted() {
    let border_color = Color32::from_rgb(255, 0, 0);
    let mut collapse = Collapse::with_style(CollapseStyle {
        background: Color32::from_rgb(0, 0, 80),
        header_background: Color32::from_rgb(0, 80, 0),
        border_color,
        ..CollapseStyle::default()
    });
    collapse.add_item(item("one", false)).unwrap();
    collapse.layout(Vec2::ZERO, Vec2::new(300.0, 200.0));

    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    collapse.render(&mut renderer);
    let mesh = renderer.into_mesh();
    let last = mesh.primitive_ranges().last().expect("border geometry");
    assert_eq!(last.kind, UiPrimitiveKind::Stroke);
    let colors = mesh.indices
        [last.index_start as usize..(last.index_start + last.index_count) as usize]
        .iter()
        .map(|index| mesh.vertices[*index as usize].color);
    assert!(colors.into_iter().all(|color| color == border_color));
}

#[test]
fn compact_disclosure_keeps_the_normal_icon_hit_target() {
    let mut collapse = Collapse::with_style(CollapseStyle {
        arrow_size: 10.0,
        arrow_stroke_width: 1.0,
        ..CollapseStyle::default()
    });
    let mut entry = item("compact", false);
    entry.set_trigger(CollapseTrigger::Icon);
    collapse.add_item(entry).unwrap();
    collapse.layout(Vec2::ZERO, Vec2::new(320.0, 120.0));
    let entry = collapse.item("compact").unwrap();
    let center = (entry.arrow_bounds.min + entry.arrow_bounds.max) * 0.5;
    assert_eq!(entry.arrow_bounds.size(), Vec2::splat(21.0));
    let visual = arrow_visual_bounds(entry.arrow_bounds, 10.0);
    assert_eq!(visual.size(), Vec2::splat(15.0));
    let outer_hit = center + Vec2::new(9.0, 0.0);
    assert!(!contains(visual, outer_hit));
    assert!(entry.can_toggle_at(outer_hit));
}

#[test]
fn declarative_disclosure_stroke_is_configurable_without_changing_defaults() {
    let document = crate::UiDocument::parse(
        r#"<Collapse arrow-size="10" arrow-stroke-width="1"><CollapseItem key="a" label="A"><Label text="Value"/></CollapseItem></Collapse>"#,
    ).unwrap();
    let mut output = document
        .build(
            &crate::StyleSheet::default(),
            &crate::WidgetFactoryRegistry::new(),
        )
        .unwrap();
    let root = output.take_root();
    let collapse = root.as_any().downcast_ref::<Collapse>().unwrap();
    assert_eq!(collapse.style().arrow_size, 10.0);
    assert_eq!(collapse.style().arrow_stroke_width, 1.0);
    assert_eq!(CollapseStyle::default().arrow_size, 8.0);
    assert_eq!(CollapseStyle::default().arrow_stroke_width, 1.25);
}

#[test]
fn disclosure_arrow_ink_is_centered_at_each_static_orientation() {
    let bounds = Rect::from_min_max(Vec2::new(12.0, 24.0), Vec2::new(32.0, 44.0));
    let center = (bounds.min + bounds.max) * 0.5;
    for progress in [0.0, 1.0] {
        let points = arrow_points(bounds, progress);
        let ink_center = points.iter().fold(Vec2::ZERO, |sum, point| sum + *point) / 3.0;
        assert!((ink_center.x - center.x).abs() < 0.001, "{progress}");
        assert!((ink_center.y - center.y).abs() < 0.001, "{progress}");
        let a = points[0] - points[1];
        let b = points[2] - points[1];
        let cosine = (a.x * b.x + a.y * b.y) / (a.length() * b.length());
        assert!(cosine.abs() < 0.001, "arrow tip must be 90 degrees");
    }
}

#[test]
fn header_and_body_follow_the_outer_corner_profile() {
    let outer = CornerRadii::new(8.0, 9.0, 10.0, 11.0);
    assert_eq!(
        collapse_header_radii(outer, 0, 1, false),
        outer,
        "a single collapsed header owns all four outer corners"
    );
    assert_eq!(
        collapse_header_radii(outer, 0, 2, false),
        CornerRadii::new(8.0, 9.0, 0.0, 0.0)
    );
    assert_eq!(
        collapse_header_radii(outer, 1, 2, true),
        CornerRadii::ZERO,
        "an expanded last header leaves bottom corners to its body"
    );
    assert_eq!(
        collapse_body_radii(outer, 1, 2),
        CornerRadii::new(0.0, 0.0, 10.0, 11.0)
    );
}

#[test]
fn child_popup_over_header_does_not_toggle_group() {
    use crate::widgets::{Dropdown, DropdownPlacement, MenuEntry};
    let mut menu = Dropdown::new("更多");
    menu.push(MenuEntry::item("bind", "绑定")).unwrap();
    menu.set_placement(DropdownPlacement::TopLeft);
    menu.set_open(true);
    let id = menu.id();
    let mut group = Collapse::new();
    let group_id = group.id();
    group
        .add_item(CollapseItem::new("events", "事件", menu).with_expanded(true))
        .unwrap();
    let mut root = Panel::new();
    root.push(group);
    let mut scene = UiScene::new(root);
    let viewport = Vec2::new(400., 300.);
    scene.update(viewport, UiInput::default());
    let popup = scene
        .with_widget(id, |w| {
            w.as_any()
                .downcast_ref::<Dropdown>()
                .unwrap()
                .popup_bounds()
                .unwrap()
        })
        .unwrap();
    let position = popup.min + popup.size() * 0.5;
    assert!(
        scene
            .with_widget(group_id, |w| w
                .as_any()
                .downcast_ref::<Collapse>()
                .unwrap()
                .items[0]
                .can_toggle_at(position))
            .unwrap(),
        "{popup:?}"
    );
    let mut actions = vec![];
    for pressed in [true, false] {
        actions.extend(
            scene
                .update(
                    viewport,
                    UiInput {
                        pointer: Some(PointerState {
                            position,
                            pressed,
                            released: !pressed,
                        }),
                        pointer_pressed: pressed,
                        ..Default::default()
                    },
                )
                .actions,
        );
    }
    assert!(
        actions
            .iter()
            .any(|a| a.source == id && a.kind == UiActionKind::Activated),
        "{actions:?}"
    );
    assert!(!actions.iter().any(|a| a.source == group_id), "{actions:?}");
}

#[test]
fn collapse_expressive_preset_uses_spring_reports_needs_frame_and_settles() {
    let mut collapse = Collapse::new();
    collapse.items.push(CollapseItem::new("a", "Section A", Label::new("Body A")));
    assert!(!collapse.widget_policy().needs_frame);

    collapse.set_active_keys(["a"]);
    assert!(collapse.widget_policy().needs_frame);

    let expressive = MotionTheme::expressive();
    let mut saw_progress = false;
    for _ in 0..5 {
        if collapse.advance_motion(1.0 / 60.0, expressive) {
            saw_progress = true;
        }
    }
    assert!(saw_progress);
    assert!(collapse.items[0].motion.velocity() > 0.0);
    assert!(collapse.widget_policy().needs_frame);

    // 持续推进后收敛并休眠
    let mut steps = 0;
    while collapse.widget_policy().needs_frame {
        collapse.advance_motion(1.0 / 60.0, expressive);
        steps += 1;
        assert!(steps < 300, "collapse spring should settle");
    }
    assert_eq!(collapse.items[0].motion.value(), 1.0);
    assert!(!collapse.widget_policy().needs_frame);
}
