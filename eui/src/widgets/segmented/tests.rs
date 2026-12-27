use crate::widgets::widget::{BoundedSemanticsWidget, WidgetExt, WidgetSurface};
use super::*;
use crate::{font::FontAtlas, widgets::widget::PointerState};

#[test]
fn selected_foreground_remains_paired_with_its_surface_during_hover() {
    let theme = Theme::light();
    let mut style = SegmentedStyle::from_theme(&theme);
    style.visuals.selected.fill = theme.palette.accent;
    style.visuals.selected.text = theme.palette.on_accent;
    let mut control = SegmentedControl::new(["A", "B"]).with_style(style);
    control.layout(Vec2::ZERO, Vec2::new(300.0, 40.0));
    let bounds = control.segment_bounds[0];
    control.update_interaction(EventState {
        pointer: Some(PointerState {
            position: (bounds.min + bounds.max) * 0.5,
            pressed: false,
            released: false,
        }),
        ..Default::default()
    });
    control.advance_motion(1.0, MotionTheme::default());
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    control.render(&mut renderer);
    assert_eq!(
        renderer.into_mesh().glyphs[0].color,
        theme.palette.on_accent
    );
}

#[test]
fn segmented_control_basic_flow() {
    let mut control = SegmentedControl::new(["A", "B", "C"]);
    let pref = control.preferred_size();
    assert!(pref.x >= control.style.min_size.x);

    control.layout(Vec2::new(0.0, 0.0), Vec2::new(400.0, 100.0));
    assert_eq!(control.segment_bounds.len(), 3);

    // 模拟指针选择第二个分段。
    let bounds = control.segment_bounds[1];
    let pointer = EventState {
        pointer: Some(PointerState {
            position: Vec2::new(
                (bounds.min.x + bounds.max.x) * 0.5,
                (bounds.min.y + bounds.max.y) * 0.5,
            ),
            pressed: true,
            released: false,
        }),
        focus: false,
        focus_visible: false,
        activate: false,
        text_edit: None,
    };
    let _ = control.update_interaction(pointer);
    let released = EventState {
        pointer: Some(PointerState {
            position: Vec2::new(
                (bounds.min.x + bounds.max.x) * 0.5,
                (bounds.min.y + bounds.max.y) * 0.5,
            ),
            pressed: false,
            released: true,
        }),
        focus: false,
        focus_visible: false,
        activate: false,
        text_edit: None,
    };
    let event = control.update_interaction(released);
    match event {
        SegmentedEvent::SelectionChanged { index, .. } => assert_eq!(index, 1),
        other => panic!("unexpected event: {:?}", other),
    }
}

#[test]
fn segmented_theme_uses_shared_track_and_animated_indicator() {
    let mut control = SegmentedControl::new(["Short", "Much longer", "Last"]);
    assert_eq!(control.style().segment_spacing, 0.0);
    assert_eq!(control.style().background, Theme::dark().palette.field);
    assert_eq!(
        control.style().visuals.selected.fill,
        Theme::dark().palette.selection_surface()
    );
    assert_eq!(
        control.style().visuals.selected.text,
        Theme::dark().palette.accent
    );
    let light = Theme::light();
    let selected = SegmentedStyle::from_theme(&light).visuals.selected;
    assert_eq!(selected.fill, light.palette.surface);
    assert_eq!(selected.text, light.palette.text);

    control.layout(Vec2::ZERO, Vec2::new(500.0, 100.0));
    control.mark_clean();
    let target = control.segments[1].id;
    control.set_selected(target);
    control.advance_motion(0.0, MotionTheme::default());
    control.advance_motion(0.08, MotionTheme::default());
    assert!(control.indicator_motion_active());
    assert!(control.needs_frame());
    assert_eq!(control.invalidation(), WidgetInvalidation::Paint);

    let indicator = control.selection_indicator_bounds().unwrap();
    assert!(indicator.min.x > control.segment_bounds[0].min.x);
    assert!(indicator.min.x < control.segment_bounds[1].min.x);

    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    control.render(&mut renderer);
    let mesh = renderer.into_mesh();
    assert!(
        mesh.vertices
            .iter()
            .any(|vertex| vertex.color.a() == 0 || vertex.mode < 0.0)
    );
}

#[test]
fn segmented_focus_is_visible_only_for_keyboard_modality() {
    let mut control = SegmentedControl::new(["A", "B"]);
    control.layout(Vec2::ZERO, Vec2::new(300.0, 100.0));
    control.update_interaction(EventState {
        focus: true,
        focus_visible: false,
        ..EventState::default()
    });
    control.advance_motion(1.0, MotionTheme::default());
    assert_eq!(control.interaction_motion.focus(), 0.0);

    control.update_interaction(EventState {
        focus: true,
        focus_visible: true,
        ..EventState::default()
    });
    control.advance_motion(0.06, MotionTheme::default());
    assert!(control.interaction_motion.focus() > 0.0);
}

#[test]
fn managed_segmented_control_follows_runtime_theme() {
    let mut managed = SegmentedControl::new(["A", "B"]);
    managed.apply_theme(&Theme::light());
    assert_eq!(
        managed.style().background,
        crate::style::color_from_srgb(245, 245, 245)
    );

    let custom = SegmentedStyle {
        background: Color32::from_rgb(1, 2, 3),
        ..SegmentedStyle::default()
    };
    let mut explicit = SegmentedControl::new(["A", "B"]).with_style(custom);
    explicit.apply_theme(&Theme::light());
    assert_eq!(explicit.style().background, custom.background);
}

use crate::{Button, SemanticsAction, SemanticsActionRequest, UiFrame, UiRuntime, UiScene, VBox};
use input::{UiInputCollector, UiInputKey};
const SIZE: Vec2 = Vec2::new(700., 140.);
fn setup() -> (UiRuntime, WidgetId, WidgetId) {
    let mut root = VBox::new();
    let mut c = SegmentedControl::new(["One", "Disabled", "Three"]);
    let disabled = c.segments()[1].id;
    c.set_segment_enabled(disabled, false);
    let id = root.push(c);
    let other = root.push(Button::new("Other"));
    let mut r = UiRuntime::new(UiScene::new(root));
    r.update(SIZE);
    (r, id, other)
}
fn read<T>(r: &UiRuntime, id: WidgetId, f: impl FnOnce(&SegmentedControl) -> T) -> T {
    r.scene()
        .with_widget(id, |w| {
            f(w.as_any().downcast_ref::<SegmentedControl>().unwrap())
        })
        .unwrap()
}
fn edit(r: &mut UiRuntime, id: WidgetId, f: impl FnOnce(&mut SegmentedControl)) {
    r.scene_mut().with_widget_mut(id, |w| {
        f(w.as_any_mut().downcast_mut::<SegmentedControl>().unwrap())
    });
}
fn point(r: &UiRuntime, id: WidgetId, index: usize) -> Vec2 {
    read(r, id, |w| {
        let b = w.segment_bounds(w.segments()[index].id).unwrap();
        (b.min + b.max) * 0.5
    })
}
fn events(f: &UiFrame, id: WidgetId) -> Vec<(usize, Uuid)> {
    f.actions
        .iter()
        .filter_map(|a| {
            if a.source == id && a.kind == UiActionKind::SelectionChanged {
                match &a.value {
                    UiActionValue::Selection {
                        index,
                        key: Some(UiSelectionKey::StableId(key)),
                    } => Some((*index, *key)),
                    _ => panic!("selection payload changed"),
                }
            } else {
                None
            }
        })
        .collect()
}
fn click(r: &mut UiRuntime, p: Vec2) -> UiFrame {
    r.pointer_moved(p);
    r.pointer_pressed();
    r.pointer_released();
    r.update(SIZE)
}
fn key(
    r: &mut UiRuntime,
    c: &mut UiInputCollector,
    k: &UiInputKey,
    pressed: bool,
    repeat: bool,
) -> UiFrame {
    c.key_input(k.clone(), pressed, repeat);
    r.update_with_input(SIZE, &c.next_frame_with_delta(None, 0.))
}
fn press(r: &mut UiRuntime, c: &mut UiInputCollector, k: UiInputKey) -> UiFrame {
    let f = key(r, c, &k, true, false);
    key(r, c, &k, false, false);
    f
}

#[test]
fn routed_pointer_is_anchored_primary_and_emits_one_original_stable_id() {
    let (mut r, id, _) = setup();
    let p = point(&r, id, 2);
    let expected = read(&r, id, |w| w.segments()[2].id.as_uuid());
    assert_eq!(events(&click(&mut r, p), id), vec![(2, expected)]);
    assert!(events(&click(&mut r, p), id).is_empty());
    let mut c = UiInputCollector::default();
    c.pointer_moved(point(&r, id, 0));
    c.secondary_pressed();
    c.secondary_released();
    assert!(
        events(
            &r.update_with_input(SIZE, &c.next_frame_with_delta(None, 0.)),
            id
        )
        .is_empty()
    );
    assert_eq!(read(&r, id, SegmentedControl::selected_index), Some(2));
}
#[test]
fn cross_item_and_drag_out_release_cancel_in_real_scene() {
    for cross in [true, false] {
        let (mut r, id, _) = setup();
        let start = point(&r, id, 2);
        let end = if cross {
            point(&r, id, 0)
        } else {
            Vec2::new(699., 139.)
        };
        r.pointer_moved(start);
        r.pointer_pressed();
        r.update(SIZE);
        r.pointer_moved(end);
        r.pointer_released();
        assert!(events(&r.update(SIZE), id).is_empty());
        assert_eq!(read(&r, id, SegmentedControl::selected_index), Some(0));
        assert_eq!(events(&click(&mut r, start), id).len(), 1);
    }
}
#[test]
fn all_four_arrows_wrap_skip_disabled_and_selection_only_changes_once() {
    for orientation in [
        SegmentedOrientation::Horizontal,
        SegmentedOrientation::Vertical,
    ] {
        let (mut r, id, _) = setup();
        edit(&mut r, id, |w| w.set_orientation(orientation));
        r.focus_widget(id);
        r.update(SIZE);
        let mut c = UiInputCollector::default();
        for (k, expected) in [
            (UiInputKey::ArrowRight, 2),
            (UiInputKey::ArrowDown, 0),
            (UiInputKey::ArrowLeft, 2),
            (UiInputKey::ArrowUp, 0),
        ] {
            let f = press(&mut r, &mut c, k);
            assert_eq!(events(&f, id).len(), 1);
            assert_eq!(events(&f, id)[0].0, expected);
        }
        for k in [
            UiInputKey::Space,
            UiInputKey::Enter,
            UiInputKey::Home,
            UiInputKey::End,
        ] {
            let a = key(&mut r, &mut c, &k, true, false);
            let b = key(&mut r, &mut c, &k, false, false);
            assert!(events(&a, id).is_empty() && events(&b, id).is_empty());
            assert_eq!(read(&r, id, SegmentedControl::selected_index), Some(0));
        }
    }
}
#[test]
fn all_disabled_and_empty_controls_do_not_accept_focus_or_user_actions() {
    let (mut r, id, _) = setup();
    edit(&mut r, id, |w| {
        for s in w.segments_mut() {
            s.enabled = false;
        }
    });
    r.update(SIZE);
    assert!(!read(&r, id, WidgetExt::is_focusable));
    let p = point(&r, id, 2);
    assert!(events(&click(&mut r, p), id).is_empty());
    assert_eq!(read(&r, id, SegmentedControl::selected_index), Some(0));
    edit(&mut r, id, |w| w.set_segments(vec![]));
    r.update(SIZE);
    assert!(!read(&r, id, WidgetExt::is_focusable));
    assert_eq!(read(&r, id, SegmentedControl::selected), None);
}
#[test]
fn host_set_disable_restore_and_item_mutations_retire_pointer_down() {
    for mode in 0..5 {
        let (mut r, id, _) = setup();
        let p = point(&r, id, 2);
        r.pointer_moved(p);
        r.pointer_pressed();
        r.update(SIZE);
        edit(&mut r, id, |w| match mode {
            0 => {
                w.set_enabled(false);
                w.set_enabled(true);
            }
            1 => {
                let item = w.segments()[2].id;
                w.set_segment_enabled(item, false);
                w.set_segment_enabled(item, true);
            }
            2 => {
                let item = w.segments()[2].id;
                w.set_selected(item);
            }
            3 => {
                w.segments_mut()[2].label = "Renamed".into();
            }
            _ => {
                let mut items = w.segments().to_vec();
                items.swap(0, 2);
                w.set_segments(items);
            }
        });
        r.update(SIZE);
        r.pointer_released();
        assert!(events(&r.update(SIZE), id).is_empty());
        assert_eq!(
            read(&r, id, SegmentedControl::selected_index),
            Some(if mode == 2 || mode == 4 { 2 } else { 0 })
        );
    }
}
#[test]
fn host_same_value_preserves_valid_press_and_host_changes_remain_silent() {
    let (mut r, id, _) = setup();
    let p = point(&r, id, 2);
    r.pointer_moved(p);
    r.pointer_pressed();
    r.update(SIZE);
    edit(&mut r, id, |w| w.set_selected(w.segments()[0].id));
    r.pointer_released();
    assert_eq!(events(&r.update(SIZE), id).len(), 1);
    edit(&mut r, id, |w| w.set_selected(w.segments()[0].id));
    assert!(events(&r.update(SIZE), id).is_empty());
}
#[test]
fn escape_blur_and_window_cancel_do_not_commit_pointer() {
    for mode in 0..3 {
        let (mut r, id, other) = setup();
        let p = point(&r, id, 2);
        r.pointer_moved(p);
        r.pointer_pressed();
        r.update(SIZE);
        match mode {
            0 => {
                let mut c = UiInputCollector::default();
                press(&mut r, &mut c, UiInputKey::Escape);
            }
            1 => {
                r.focus_widget(other);
                r.update(SIZE);
            }
            _ => {
                let mut c = UiInputCollector::default();
                c.focus_lost();
                r.update_with_input(SIZE, &c.next_frame_with_delta(None, 0.));
            }
        }
        r.pointer_released();
        assert!(events(&r.update(SIZE), id).is_empty());
        assert_eq!(read(&r, id, SegmentedControl::selected_index), Some(0));
    }
}
#[test]
fn virtual_radio_items_have_stable_identity_and_use_the_same_selection_action() {
    let (mut r, id, _) = setup();
    let target = read(&r, id, |w| w.item_semantics_id(w.segments()[2].id));
    let tree = r.scene().semantics_tree().unwrap();
    let group = tree.find(id).unwrap();
    assert_eq!(group.semantics.role, SemanticsRole::Group);
    assert_eq!(group.children.len(), 3);
    assert_eq!(group.children[1].semantics.role, SemanticsRole::RadioButton);
    assert!(!group.children[1].enabled);
    r.perform_semantics_action(SemanticsActionRequest {
        target,
        action: SemanticsAction::Activate,
    });
    assert_eq!(events(&r.update(SIZE), id)[0].0, 2);
    r.perform_semantics_action(SemanticsActionRequest {
        target,
        action: SemanticsAction::Activate,
    });
    assert!(events(&r.update(SIZE), id).is_empty());
    edit(&mut r, id, |w| {
        let mut items = w.segments().to_vec();
        items.swap(0, 2);
        w.set_segments(items);
    });
    r.update(SIZE);
    assert_eq!(
        read(&r, id, |w| w.item_semantics_id(w.segments()[0].id)),
        target
    );
    let bounded = r
        .scene()
        .semantics_subtree_bounded(id, crate::SemanticsLimits::default())
        .unwrap();
    assert_eq!(bounded.options.len(), 3);
    assert_eq!(bounded.options.iter().filter(|o| o.selected).count(), 1);
}
#[test]
fn focus_unselected_virtual_item_then_space_release_selects_once_and_escape_retires() {
    let (mut r, id, _) = setup();
    let target = read(&r, id, |w| w.item_semantics_id(w.segments()[2].id));
    r.perform_semantics_action(SemanticsActionRequest {
        target,
        action: SemanticsAction::Focus,
    });
    r.update(SIZE);
    let mut c = UiInputCollector::default();
    assert!(events(&key(&mut r, &mut c, &UiInputKey::Space, true, false), id).is_empty());
    for _ in 0..3 {
        assert!(events(&key(&mut r, &mut c, &UiInputKey::Space, true, true), id).is_empty());
    }
    assert_eq!(
        events(&key(&mut r, &mut c, &UiInputKey::Space, false, false), id)[0].0,
        2
    );
    r.perform_semantics_action(SemanticsActionRequest {
        target: r
            .scene()
            .semantics_tree()
            .unwrap()
            .find(id)
            .unwrap()
            .children[0]
            .id,
        action: SemanticsAction::Focus,
    });
    r.update(SIZE);
    key(&mut r, &mut c, &UiInputKey::Space, true, false);
    press(&mut r, &mut c, UiInputKey::Escape);
    assert!(events(&key(&mut r, &mut c, &UiInputKey::Space, true, true), id).is_empty());
    assert!(events(&key(&mut r, &mut c, &UiInputKey::Space, false, false), id).is_empty());
}
#[test]
fn sizes_block_orientation_round_and_exact_slots_keep_finite_nonoverlapping_cells() {
    for (size, height) in [
        (SegmentedSize::Small, 24.),
        (SegmentedSize::Medium, 32.),
        (SegmentedSize::Large, 40.),
    ] {
        let mut w = SegmentedControl::new(["Short", "明显较长的选项", "Third"]);
        w.set_size(size);
        assert_eq!(w.preferred_size().y, height);
        for vertical in [false, true] {
            w.set_orientation(if vertical {
                SegmentedOrientation::Vertical
            } else {
                SegmentedOrientation::Horizontal
            });
            for width in [0., 1., 3., 20., 300.] {
                for h in [0., 1., 20., 140.] {
                    let rect =
                        Rect::from_min_max(Vec2::new(17., 29.), Vec2::new(17. + width, 29. + h));
                    w.set_block(true);
                    w.arrange_in_slot(rect);
                    assert_eq!(w.bounds(), rect);
                    for b in &w.segment_bounds {
                        assert!(b.width() >= 0. && b.height() >= 0.);
                        assert!(b.min.x >= rect.min.x && b.max.x <= rect.max.x + 0.001);
                        assert!(b.min.y >= rect.min.y && b.max.y <= rect.max.y + 0.001);
                    }
                    if !vertical && width > 10. {
                        let first = w.segment_bounds[0].width();
                        assert!(
                            w.segment_bounds
                                .iter()
                                .all(|b| (b.width() - first).abs() < 0.001)
                        );
                    }
                }
            }
        }
    }
}
#[test]
fn constrained_labels_ellipsize_at_grapheme_boundaries_and_keep_full_semantic_text() {
    let mut w = SegmentedControl::new(["a👨‍👩‍👧‍👦e\u{301}中 long long", "B"]);
    w.set_block(true);
    w.layout(Vec2::ZERO, Vec2::new(120., 32.));
    let display = w.display_label(w.segments()[0].id).unwrap();
    assert!(display.is_empty() || display.ends_with('…'));
    assert!(!display.contains('\u{fffd}'));
    assert_eq!(
        w.semantics_children()[0].semantics.label.as_deref(),
        Some("a👨‍👩‍👧‍👦e\u{301}中 long long")
    );
    assert!(w.segment_bounds.iter().all(|b| b.max.x <= 120.));
}
#[test]
fn selected_identity_survives_reorder_and_old_neighbor_remove_policy_remains_silent() {
    let (mut r, id, _) = setup();
    let selected = read(&r, id, |w| w.segments()[2].id);
    edit(&mut r, id, |w| {
        w.set_selected(selected);
        let mut items = w.segments().to_vec();
        items.swap(0, 2);
        w.set_segments(items);
    });
    assert!(events(&r.update(SIZE), id).is_empty());
    assert_eq!(read(&r, id, SegmentedControl::selected), Some(selected));
    assert_eq!(read(&r, id, SegmentedControl::selected_index), Some(0));
    edit(&mut r, id, |w| w.remove_segment(selected));
    assert!(events(&r.update(SIZE), id).is_empty());
    assert_eq!(read(&r, id, SegmentedControl::selected_index), Some(0));
}
#[test]
fn raw_duplicate_ids_are_repaired_before_exposing_virtual_identity() {
    let item = SegmentItem::new("A");
    let mut w = SegmentedControl::from_items([item.clone(), item]);
    w.layout(Vec2::ZERO, Vec2::new(500., 50.));
    assert_ne!(w.segments()[0].id, w.segments()[1].id);
    let ids: std::collections::HashSet<_> = w.semantics_children().iter().map(|n| n.id).collect();
    assert_eq!(ids.len(), 2);
    w.segments_mut()[1].id = w.segments()[0].id;
    w.layout(Vec2::ZERO, Vec2::new(500., 50.));
    assert_ne!(w.segments()[0].id, w.segments()[1].id);
}
#[test]
fn value_changes_only_paint_and_reduced_motion_reaches_target_then_sleeps() {
    let mut w = SegmentedControl::new(["A", "B"]);
    w.layout(Vec2::ZERO, Vec2::new(200., 60.));
    w.mark_clean();
    let natural = w.preferred_size();
    w.set_selected(w.segments()[1].id);
    assert_eq!(w.invalidation(), WidgetInvalidation::Paint);
    assert_eq!(w.preferred_size(), natural);
    w.advance_motion(1., MotionTheme::disabled());
    assert_eq!(w.selection_indicator_bounds(), w.target_indicator_bounds());
    assert!(!w.needs_frame());
    w.mark_clean();
    w.set_shape(SegmentedShape::Round);
    assert_eq!(w.invalidation(), WidgetInvalidation::Paint);
}

#[test]
fn stable_move_inside_one_item_reuses_mesh_after_motion_settles() {
    let (mut r, id, _) = setup();
    let p = point(&r, id, 0);
    r.pointer_moved(p);
    r.update(SIZE);
    r.advance_time(1.);
    let settled = r.update(SIZE);
    assert!(!read(&r, id, WidgetExt::needs_frame));
    r.pointer_moved(p + Vec2::new(1., 0.));
    let moved = r.update(SIZE);
    assert_eq!(moved.timings.layout_passes, 0);
    assert!(std::sync::Arc::ptr_eq(&settled.mesh, &moved.mesh));
}

fn rect_close(a: Rect, b: Rect) {
    assert!((a.min - b.min).length() < 0.001, "{a:?} != {b:?}");
    assert!((a.max - b.max).length() < 0.001, "{a:?} != {b:?}");
}

#[test]
fn indicator_moves_directly_between_endpoint_rectangles_with_antd_timing() {
    for orientation in [
        SegmentedOrientation::Horizontal,
        SegmentedOrientation::Vertical,
    ] {
        let mut w = SegmentedControl::new(["A", "A much much wider middle item", "B"]);
        w.set_orientation(orientation);
        w.layout(Vec2::ZERO, Vec2::new(700., 200.));
        let from = w.segment_bounds[0];
        let to = w.segment_bounds[2];
        w.set_selected_index(2);
        w.advance_motion(9., MotionTheme::default());
        rect_close(w.selection_indicator_bounds().unwrap(), from);
        assert!(
            w.needs_frame(),
            "pre-selection idle cannot finish a new flight"
        );
        w.advance_motion(0.15, MotionTheme::default());
        let t = animation::Easing::Custom(0.645, 0.045, 0.355, 1.).sample(0.5);
        rect_close(
            w.selection_indicator_bounds().unwrap(),
            Rect::from_min_max(
                lerp_vec2(from.min, to.min, t),
                lerp_vec2(from.max, to.max, t),
            ),
        );
        assert_eq!(
            w.selected_index(),
            Some(2),
            "value is immediate, geometry alone animates"
        );
        w.advance_motion(0.15, MotionTheme::default());
        rect_close(w.selection_indicator_bounds().unwrap(), to);
        assert!(!w.needs_frame());
    }
}

fn lerp_vec2(a: Vec2, b: Vec2, t: f32) -> Vec2 {
    a + (b - a) * t
}

#[test]
fn indicator_retargets_from_the_current_visible_rectangle_without_a_jump() {
    let mut w = SegmentedControl::new(["A", "Much wider middle", "B"]);
    w.layout(Vec2::ZERO, Vec2::new(700., 80.));
    w.set_selected_index(2);
    w.advance_motion(0., MotionTheme::default());
    w.advance_motion(0.1, MotionTheme::default());
    let visible = w.selection_indicator_bounds().unwrap();
    w.set_selected_index(1);
    w.advance_motion(0.2, MotionTheme::default());
    rect_close(w.selection_indicator_bounds().unwrap(), visible);
    w.advance_motion(0.15, MotionTheme::default());
    let t = animation::Easing::Custom(0.645, 0.045, 0.355, 1.).sample(0.5);
    let to = w.segment_bounds[1];
    rect_close(
        w.selection_indicator_bounds().unwrap(),
        Rect::from_min_max(
            lerp_vec2(visible.min, to.min, t),
            lerp_vec2(visible.max, to.max, t),
        ),
    );
    w.advance_motion(0.15, MotionTheme::default());
    rect_close(w.selection_indicator_bounds().unwrap(), to);
}

#[test]
fn initial_nonzero_value_and_changed_layout_snap_but_same_layout_keeps_flight() {
    let mut w = SegmentedControl::new(["First", "Much wider middle", "Last"]);
    w.set_selected_index(2);
    w.layout(Vec2::ZERO, Vec2::new(700., 80.));
    rect_close(w.selection_indicator_bounds().unwrap(), w.segment_bounds[2]);
    assert!(!w.needs_frame());
    w.set_selected_index(0);
    w.advance_motion(0., MotionTheme::default());
    w.advance_motion(0.1, MotionTheme::default());
    let visible = w.selection_indicator_bounds().unwrap();
    w.arrange_in_slot(w.bounds());
    rect_close(w.selection_indicator_bounds().unwrap(), visible);
    assert!(w.needs_frame());
    w.arrange_in_slot(Rect::from_min_max(
        Vec2::new(25., 10.),
        Vec2::new(400., 90.),
    ));
    rect_close(w.selection_indicator_bounds().unwrap(), w.segment_bounds[0]);
    assert!(!w.needs_frame());
}

#[test]
fn reduced_or_disabled_motion_snaps_an_already_active_transition() {
    for mode in [
        MotionTheme::disabled(),
        MotionTheme::default().with_reduced_motion(true),
    ] {
        let mut w = SegmentedControl::new(["A", "B"]);
        w.layout(Vec2::ZERO, Vec2::new(300., 80.));
        w.set_selected_index(1);
        w.advance_motion(0., MotionTheme::default());
        w.advance_motion(0.1, MotionTheme::default());
        assert!(w.needs_frame());
        w.advance_motion(0., mode);
        rect_close(w.selection_indicator_bounds().unwrap(), w.segment_bounds[1]);
        assert!(!w.needs_frame());
    }
}

#[test]
fn host_set_then_immediate_render_still_wakes_and_advances_without_layout_or_actions() {
    let (mut r, id, _) = setup();
    let initial = read(&r, id, |w| w.segment_bounds[0]);
    edit(&mut r, id, |w| {
        w.set_selected_index(2);
    });
    r.render(SIZE);
    assert!(
        r.needs_frame(),
        "render must retain an unobserved target change"
    );
    r.advance_time(5.);
    let first = r.update(SIZE);
    assert!(events(&first, id).is_empty());
    rect_close(
        read(&r, id, |w| w.selection_indicator_bounds().unwrap()),
        initial,
    );
    r.advance_time(0.075);
    let middle = r.update(SIZE);
    assert_eq!(middle.timings.layout_passes, 0);
    assert!(events(&middle, id).is_empty());
    let rect = read(&r, id, |w| w.selection_indicator_bounds().unwrap());
    assert!(rect.min.x > initial.min.x);
    assert!(rect.min.x < read(&r, id, |w| w.segment_bounds[2].min.x));
    assert!(!std::sync::Arc::ptr_eq(&first.mesh, &middle.mesh));
    r.advance_time(0.225);
    let end = r.update(SIZE);
    assert!(events(&end, id).is_empty());
    rect_close(
        read(&r, id, |w| w.selection_indicator_bounds().unwrap()),
        read(&r, id, |w| w.segment_bounds[2]),
    );
    r.render(SIZE);
    assert!(!r.needs_frame());
}

#[test]
fn light_track_is_exact_srgb_f5_and_custom_styles_still_own_their_background() {
    for size in [
        SegmentedSize::Small,
        SegmentedSize::Medium,
        SegmentedSize::Large,
    ] {
        let style = SegmentedStyle::from_theme_size(&Theme::light(), size);
        assert_eq!(
            style.background,
            crate::style::color_from_srgb(245, 245, 245)
        );
        assert_eq!(style.visuals.selected.fill, Theme::light().palette.surface);
    }
    let custom = SegmentedStyle {
        background: Color32::from_rgb(10, 20, 30),
        ..SegmentedStyle::default()
    };
    let mut w = SegmentedControl::new(["A", "B"]).with_style(custom);
    w.apply_theme(&Theme::light());
    assert_eq!(w.style().background, custom.background);
}

#[test]
fn actual_font_ink_centers_in_every_horizontal_and_vertical_row_at_one_and_two_dpr() {
    use crate::{FontAtlas, FontFamily, FontFamilyList, FontManager};
    use std::{cell::RefCell, rc::Rc};
    let mut manager = FontManager::empty();
    manager
        .register_font(
            "Segmented QA Inter",
            include_bytes!("../../../../cell_content/runtime/fonts/inter/Inter-Regular.ttf"),
        )
        .unwrap();
    #[cfg(not(target_arch = "wasm32"))]
    let chinese_font = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../cell_content/runtime/fonts/simsun.ttf"
    ))
    .expect("read simsun.ttf test fixture");
    #[cfg(not(target_arch = "wasm32"))]
    let chinese_font = chinese_font.as_slice();
    #[cfg(target_arch = "wasm32")]
    let chinese_font: &[u8] = include_bytes!("../../../../cell_content/runtime/fonts/simsun.ttf");
    manager
        .register_font("Segmented QA Chinese", chinese_font)
        .unwrap();
    manager.set_default_family(
        FontRole::Ui,
        FontFamilyList::new([
            FontFamily::named("Segmented QA Inter"),
            FontFamily::named("Segmented QA Chinese"),
        ]),
    );
    let shared = Rc::new(RefCell::new(FontAtlas::with_manager(manager)));
    for dpr in [1., 2.] {
        shared.borrow_mut().set_scale_factor(dpr);
        for size in [
            SegmentedSize::Small,
            SegmentedSize::Medium,
            SegmentedSize::Large,
        ] {
            for orientation in [
                SegmentedOrientation::Horizontal,
                SegmentedOrientation::Vertical,
            ] {
                let mut w = SegmentedControl::new(["English Ag", "分段选择"]);
                w.set_size(size);
                w.set_orientation(orientation);
                let id = w.id();
                let mut runtime = UiRuntime::new(UiScene::with_shared_font(w, shared.clone()));
                let frame = runtime.update(Vec2::new(700., 180.));
                let cells = read(&runtime, id, |w| w.segment_bounds.clone());
                let font = shared.borrow();
                assert!(font.last_error().is_none());
                let (tw, th) = font.texture_dimensions();
                for cell in cells {
                    let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
                    for g in &frame.mesh.glyphs {
                        if !contains(cell, (g.min + g.max) * 0.5) {
                            continue;
                        }
                        let (x0, y0) = (
                            (g.uv_min.x * tw as f32).round() as u32,
                            (g.uv_min.y * th as f32).round() as u32,
                        );
                        let (x1, y1) = (
                            (g.uv_max.x * tw as f32).round() as u32,
                            (g.uv_max.y * th as f32).round() as u32,
                        );
                        assert!(x1 > x0 && y1 > y0);
                        let step = (g.max.y - g.min.y) / (y1 - y0) as f32;
                        for y in y0..y1 {
                            for x in x0..x1 {
                                if font.texture_data()[(y * tw + x) as usize] != 0 {
                                    let py = g.min.y + (y - y0) as f32 * step;
                                    lo = lo.min(py);
                                    hi = hi.max(py + step);
                                }
                            }
                        }
                    }
                    assert!(
                        lo.is_finite(),
                        "missing visible ink {size:?}/{orientation:?}/{dpr}"
                    );
                    let delta = ((lo + hi) - (cell.min.y + cell.max.y)) * 0.5;
                    assert!(
                        delta.abs() <= 1.1,
                        "ink center {size:?}/{orientation:?}/{dpr}: {delta}"
                    );
                }
            }
        }
    }
}

#[test]
fn expressive_segmented_spring_overshoots_and_preserves_velocity_on_retarget() {
    let mut w = SegmentedControl::new(["A", "B", "C", "D"]);
    w.layout(Vec2::ZERO, Vec2::new(400., 40.));
    let expressive = MotionTheme::expressive();

    // Jump from A -> C and verify visible overshoot past segment C's min.x
    let seg_c = w.segments()[2].id;
    let target_c_x = w.segment_bounds[2].min.x;
    w.set_selected(seg_c);
    w.advance_motion(0.0, expressive);
    let mut max_x = 0.0_f32;
    for _ in 0..45 {
        w.advance_motion(1.0 / 60.0, expressive);
        if let Some(rect) = w.selection_indicator_bounds() {
            max_x = max_x.max(rect.min.x);
        }
    }
    assert!(
        max_x > target_c_x + 4.0,
        "expected visible spring overshoot past {target_c_x}, got {max_x}"
    );

    // Mid-flight retarget A -> D -> A must preserve positive velocity (no reset to 0)
    w.set_selected(w.segments()[0].id);
    w.advance_motion(0.0, MotionTheme::reduced());
    w.set_selected(w.segments()[3].id);
    w.advance_motion(0.0, expressive);
    for _ in 0..4 {
        w.advance_motion(1.0 / 60.0, expressive);
    }
    let vel_before = w.indicator_min_x.velocity();
    assert!(vel_before > 0.0);
    w.set_selected(w.segments()[0].id);
    w.advance_motion(0.0, expressive);
    assert!(
        w.indicator_min_x.velocity() > 0.0,
        "retarget should inherit velocity instead of resetting to 0"
    );

    // Must settle cleanly and stop requesting frames
    for _ in 0..180 {
        if !w.needs_frame() {
            break;
        }
        w.advance_motion(1.0 / 60.0, expressive);
    }
    assert!(!w.needs_frame());
    assert_eq!(w.selection_indicator_bounds(), w.target_indicator_bounds());
}
