use eui::WidgetSurface;

#[test]
fn fixed_image_fit_preserves_viewport_layout_and_only_invalidates_paint() {
    let mut viewport = ImageViewport::new(ExternalImageId::new());
    let bounds = Rect::from_min_max(Vec2::new(10., 20.), Vec2::new(210., 120.));
    viewport.arrange_in_slot(bounds);
    viewport.mark_clean();
    assert_eq!(viewport.image_draw_bounds(), bounds);
    viewport.set_image_aspect_ratio(Some(1.)).unwrap();
    assert_eq!(viewport.bounds(), bounds);
    assert_eq!(
        viewport.image_draw_bounds(),
        Rect::from_min_max(Vec2::new(60., 20.), Vec2::new(160., 120.))
    );
    assert_eq!(viewport.invalidation(), WidgetInvalidation::Paint);
    viewport.mark_clean();
    viewport.set_image_aspect_ratio(Some(1.)).unwrap();
    assert_eq!(viewport.invalidation(), WidgetInvalidation::Clean);
    for invalid in [0., -1., f32::NAN, f32::INFINITY] {
        assert!(viewport.set_image_aspect_ratio(Some(invalid)).is_err());
        assert_eq!(viewport.invalidation(), WidgetInvalidation::Clean);
    }
    viewport.set_image_aspect_ratio(Some(4.)).unwrap();
    assert_eq!(
        viewport.image_draw_bounds(),
        Rect::from_min_max(Vec2::new(10., 45.), Vec2::new(210., 95.))
    );
    viewport.set_image_aspect_ratio(None).unwrap();
    assert_eq!(viewport.image_draw_bounds(), bounds);
}
use super::*;
use cell_graphics::paint_image::{EXTERNAL_IMAGE_MODE, PaintImage};
use eui::layout::LayoutSupport;
use eui::{FontAtlas, PointerState, UiInput, UiScene};
use math::Color32;

const SIZE: Vec2 = Vec2::new(100., 80.);

#[test]
fn theme_backing_only_invalidates_paint_and_can_be_removed() {
    let mut view = ImageViewport::new(ExternalImageId::new());
    view.apply_theme(&eui::Theme::dark());
    view.mark_clean();
    assert_eq!(view.background(), None);
    view.set_theme_background(Some(|theme| theme.palette.field));
    assert_eq!(view.invalidation(), WidgetInvalidation::Paint);
    view.mark_clean();
    view.apply_theme(&eui::Theme::light());
    assert_eq!(view.background(), Some(eui::Theme::light().palette.field));
    assert_eq!(view.invalidation(), WidgetInvalidation::Paint);
    view.mark_clean();
    view.apply_theme(&eui::Theme::light());
    assert_eq!(view.invalidation(), WidgetInvalidation::Clean);
    view.set_theme_background(None);
    assert_eq!(view.background(), None);
    assert_eq!(view.invalidation(), WidgetInvalidation::Paint);
}

#[test]
fn slot_viewport_preserves_image_identity_and_exact_interaction_bounds() {
    let source = ExternalImageId::new();
    let mut viewport = ImageViewport::new(source);
    let id = viewport.id();
    let size = Vec2::new(480.0, 320.0);
    assert_eq!(viewport.measure_with(MeasureInput::tight(size)), size);
    let slot = Rect::from_min_max(Vec2::new(24.0, 36.0), Vec2::new(24.0, 36.0) + size);
    viewport.arrange_in_slot(slot);
    assert_eq!(viewport.bounds(), slot);
    assert_eq!(viewport.id(), id);
    assert_eq!(viewport.image_id(), source);
    assert_eq!(viewport.layout_support(), LayoutSupport::Slot);
}
fn pointer(position: Vec2, pressed: bool, released: bool) -> UiInput {
    UiInput {
        pointer: Some(PointerState {
            position,
            pressed,
            released,
        }),
        ..Default::default()
    }
}
fn actions(scene: &mut UiScene, id: WidgetId, input: UiInput) -> Vec<ImageViewportAction> {
    scene
        .update(SIZE, input)
        .actions
        .iter()
        .filter_map(|action| ImageViewportAction::from_ui(action, id))
        .collect()
}
fn scene() -> (UiScene, WidgetId) {
    let mut viewport = ImageViewport::new(ExternalImageId::new());
    viewport.set_alt("Preview");
    let id = viewport.id();
    let mut scene = UiScene::new(viewport);
    scene.update(SIZE, UiInput::default());
    assert_eq!(scene.duplicate_widget_ids().count(), 0);
    let semantics = scene.semantics_tree().unwrap();
    assert_eq!(semantics.id, id);
    assert!(semantics.children.is_empty());
    assert_eq!(semantics.semantics.label.as_deref(), Some("Preview"));
    (scene, id)
}

#[test]
fn blender_navigation_captures_middle_and_keeps_primary_and_secondary_for_editing() {
    let mut viewport = ImageViewport::new(ExternalImageId::new());
    viewport.set_blender_navigation(true);
    viewport.set_emit_gestures(true);
    let id = viewport.id();
    let mut runtime = eui::UiRuntime::new(UiScene::new(viewport));
    let mut input = input::UiInputCollector::default();
    let start = Vec2::new(20., 20.);
    let delta = Vec2::new(2., 3.);
    let navigation_delta = if cfg!(target_os = "macos") {
        -delta
    } else {
        delta
    };
    for (modifiers, expected) in [
        (
            UiModifiers::default(),
            ImageViewportAction::Orbit(navigation_delta),
        ),
        (
            UiModifiers {
                shift: true,
                ..Default::default()
            },
            ImageViewportAction::Pan(navigation_delta),
        ),
        (
            UiModifiers {
                control: true,
                ..Default::default()
            },
            ImageViewportAction::Wheel(Vec2::new(0., 3.)),
        ),
    ] {
        input.pointer_moved(start);
        input.modifiers_input(modifiers);
        input.middle_button(true);
        input.modifiers_input(UiModifiers::default());
        input.pointer_moved(start + delta);
        input.middle_button(false);
        let frame = runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.0));
        assert_eq!(
            frame
                .actions
                .iter()
                .filter_map(|action| ImageViewportAction::from_ui(action, id))
                .collect::<Vec<_>>(),
            [expected]
        );
        assert!(
            frame
                .actions
                .iter()
                .filter_map(|action| ImageViewportGestureAction::from_ui(action, id))
                .all(|gesture| matches!(gesture, ImageViewportGestureAction::Hover(_)))
        );
    }
    input.pointer_moved(start);
    input.primary_pressed();
    input.pointer_moved(start + Vec2::new(20., 0.));
    input.primary_released();
    input.secondary_pressed();
    input.pointer_moved(start);
    input.secondary_released();
    let frame = runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.0));
    assert!(
        frame
            .actions
            .iter()
            .all(|action| ImageViewportAction::from_ui(action, id).is_none())
    );
    assert!(frame.actions.iter().any(|action| matches!(
        ImageViewportGestureAction::from_ui(action, id),
        Some(ImageViewportGestureAction::End {
            button: PointerButton::Primary,
            ..
        })
    )));
    assert_eq!(runtime.scene().focused_widget(), Some(id));
}

#[test]
fn blender_trackpad_and_wheel_route_once_with_each_modifier() {
    let mut viewport = ImageViewport::new(ExternalImageId::new());
    viewport.set_blender_navigation(true);
    let id = viewport.id();
    let mut runtime = eui::UiRuntime::new(UiScene::new(viewport));
    let mut input = input::UiInputCollector::default();
    let delta = Vec2::new(20., 30.);
    input.pointer_moved(Vec2::new(40., 40.));
    input.touchpad_scroll(delta);
    input.modifiers_input(UiModifiers {
        shift: true,
        ..Default::default()
    });
    input.touchpad_scroll(delta);
    input.modifiers_input(UiModifiers {
        command: true,
        ..Default::default()
    });
    input.touchpad_scroll(delta);
    input.modifiers_input(UiModifiers::default());
    input.scroll(delta);
    let frame = runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.0));
    assert!(frame.wheel_consumed);
    assert_eq!(
        frame
            .actions
            .iter()
            .filter_map(|action| ImageViewportAction::from_ui(action, id)
                .map(ImageViewportAction::intent))
            .collect::<Vec<_>>(),
        [
            ViewportIntent::Orbit(-delta),
            ViewportIntent::Pan(-delta),
            ViewportIntent::Zoom(Vec2::new(0., 30.)),
            ViewportIntent::Zoom(delta)
        ],
    );
    assert_eq!(runtime.scene().focused_widget(), None);
}

#[test]
fn retained_navigation_menu_does_not_invalidate_idle_viewport() {
    let mut viewport = ImageViewport::new(ExternalImageId::new());
    viewport.set_blender_navigation(true);
    let mut scene = UiScene::new(viewport);
    let size = Vec2::new(420., 360.);
    scene.update(size, UiInput::default());
    let frame = scene.update(size, UiInput::default());
    assert_eq!(frame.timings.layout_passes, 0);
    assert!(!frame.mesh_changed);
    assert!(frame.timings.base_mesh_reused);
}

#[test]
fn blender_focused_view_has_keypad_and_keyboard_menu_navigation() {
    let mut viewport = ImageViewport::new(ExternalImageId::new());
    viewport.set_blender_navigation(true);
    let id = viewport.id();
    let size = Vec2::new(420., 360.);
    let mut runtime = eui::UiRuntime::new(UiScene::new(viewport));
    let mut input = input::UiInputCollector::default();
    input.pointer_moved(Vec2::new(30., 30.));
    input.middle_button(true);
    input.middle_button(false);
    input.key_input(UiInputKey::Home, true, false);
    let frame = runtime.update_with_input(size, &input.next_frame_with_delta(None, 0.0));
    assert!(
        frame
            .actions
            .iter()
            .any(|action| ViewportNavigationAction::from_ui(action, id)
                == Some(ViewportNavigationAction::FrameAll))
    );
    let frame = runtime.scene_mut().update_with_event(
        size,
        UiInput::default(),
        UiEventKind::Keypad {
            key: eui::UiKeypadKey::Digit(1),
            modifiers: UiModifiers {
                control: true,
                ..Default::default()
            },
            repeat: false,
        },
    );
    assert!(
        frame
            .actions
            .iter()
            .any(|action| ViewportNavigationAction::from_ui(action, id)
                == Some(ViewportNavigationAction::LookFrom(ViewportDirection::Back)))
    );
    input.key_input(UiInputKey::Character("`".into()), true, false);
    input.key_input(UiInputKey::ArrowDown, true, false);
    input.key_input(UiInputKey::Enter, true, false);
    let frame = runtime.update_with_input(size, &input.next_frame_with_delta(None, 0.0));
    assert!(
        frame
            .actions
            .iter()
            .any(|action| ViewportNavigationAction::from_ui(action, id)
                == Some(ViewportNavigationAction::FrameSelection)),
        "{:?}",
        frame.actions
    );
    assert_eq!(runtime.scene().focused_widget(), Some(id));
}

fn gesture_scene() -> (UiScene, WidgetId) {
    let mut viewport = ImageViewport::new(ExternalImageId::new());
    viewport.set_emit_gestures(true);
    let id = viewport.id();
    let mut parent = eui::SizeBox::new().with_child(viewport);
    parent.set_padding(Vec2::splat(10.));
    let mut scene = UiScene::new(parent);
    scene.update(SIZE, UiInput::default());
    (scene, id)
}

fn gestures(
    scene: &mut UiScene,
    id: WidgetId,
    input: UiInput,
) -> Vec<ImageViewportGestureAction> {
    scene
        .update(SIZE, input)
        .actions
        .iter()
        .filter_map(|action| ImageViewportGestureAction::from_ui(action, id))
        .collect()
}

#[test]
fn detailed_gesture_local_coordinates_slop_matching_release_and_legacy_coexist() {
    use ImageViewportGestureAction as G;
    let (mut scene, id) = gesture_scene();
    let start = Vec2::new(30., 30.);
    assert_eq!(
        gestures(&mut scene, id, pointer(start, false, false)),
        vec![G::Hover(Vec2::new(20., 20.))]
    );
    let mut down = pointer(start, true, false);
    down.pointer_pressed = true;
    let output = gestures(&mut scene, id, down);
    assert_eq!(
        output.last(),
        Some(&G::Begin {
            button: PointerButton::Primary,
            position: Vec2::new(20., 20.)
        })
    );
    assert_eq!(scene.focused_widget(), Some(id));
    let frame = scene.update(SIZE, pointer(start + Vec2::new(2., 0.), true, false));
    assert_eq!(
        frame
            .actions
            .iter()
            .filter_map(|a| G::from_ui(a, id))
            .collect::<Vec<_>>(),
        vec![G::Update {
            button: PointerButton::Primary,
            position: Vec2::new(22., 20.)
        }]
    );
    assert!(
        !frame
            .actions
            .iter()
            .any(|a| ImageViewportAction::from_ui(a, id).is_some())
    );
    let mut wrong_up = pointer(Vec2::new(140., 90.), true, false);
    wrong_up.secondary_pointer_released = true;
    let frame = scene.update(SIZE, wrong_up);
    assert!(frame.actions.is_empty());
    let frame = scene.update(SIZE, pointer(Vec2::new(141., 91.), true, false));
    assert_eq!(
        frame
            .actions
            .iter()
            .filter_map(|a| G::from_ui(a, id))
            .collect::<Vec<_>>(),
        vec![G::Update {
            button: PointerButton::Primary,
            position: Vec2::new(131., 81.)
        }]
    );
    assert_eq!(
        frame
            .actions
            .iter()
            .filter_map(|a| ImageViewportAction::from_ui(a, id))
            .collect::<Vec<_>>(),
        vec![ImageViewportAction::PrimaryDrag(Vec2::new(111., 61.))]
    );
    let output = gestures(&mut scene, id, pointer(Vec2::new(150., 100.), false, true));
    assert_eq!(
        output.last(),
        Some(&G::End {
            button: PointerButton::Primary,
            position: Vec2::new(140., 90.)
        })
    );
    assert!(!output.iter().any(|a| matches!(a, G::Hover(_))));
    assert!(gestures(&mut scene, id, pointer(Vec2::new(160., 110.), false, false)).is_empty());
}

#[test]
fn detailed_secondary_click_and_switch_changes_apply_to_next_press() {
    use ImageViewportGestureAction as G;
    let (mut scene, id) = gesture_scene();
    let start = Vec2::new(30., 30.);
    let mut down = pointer(start, false, false);
    down.secondary_pointer_pressed = true;
    assert!(gestures(&mut scene, id, down).contains(&G::Begin {
        button: PointerButton::Secondary,
        position: Vec2::new(20., 20.)
    }));
    scene.with_widget_mut(id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<ImageViewport>()
            .unwrap()
            .set_emit_gestures(false)
    });
    let mut up = pointer(start + Vec2::new(1., 2.), false, false);
    up.secondary_pointer_released = true;
    let frame = scene.update(SIZE, up);
    assert_eq!(
        frame
            .actions
            .iter()
            .filter_map(|a| G::from_ui(a, id))
            .next_back(),
        Some(G::End {
            button: PointerButton::Secondary,
            position: Vec2::new(21., 22.)
        })
    );
    assert!(
        !frame
            .actions
            .iter()
            .any(|a| ImageViewportAction::from_ui(a, id).is_some())
    );
    let mut down = pointer(start, true, false);
    down.pointer_pressed = true;
    assert!(gestures(&mut scene, id, down).is_empty());
    scene.with_widget_mut(id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<ImageViewport>()
            .unwrap()
            .set_emit_gestures(true)
    });
    assert!(gestures(&mut scene, id, pointer(start, false, true)).is_empty());
}

#[test]
fn detailed_hover_leave_clears_host_hover_without_ending_a_captured_drag() {
    use ImageViewportGestureAction as G;
    let (mut scene, id) = gesture_scene();
    let start = Vec2::new(30., 30.);
    assert_eq!(
        gestures(&mut scene, id, pointer(start, false, false)),
        vec![G::Hover(Vec2::new(20., 20.))]
    );
    let frame = scene.update(SIZE, pointer(Vec2::new(5., 5.), false, false));
    assert_eq!(
        frame
            .actions
            .iter()
            .filter_map(|a| G::from_ui(a, id))
            .collect::<Vec<_>>(),
        vec![G::Cancel]
    );
    assert!(
        !frame
            .actions
            .iter()
            .any(|a| ImageViewportAction::from_ui(a, id).is_some())
    );
    let mut down = pointer(start, true, false);
    down.pointer_pressed = true;
    gestures(&mut scene, id, down);
    let output = gestures(&mut scene, id, pointer(Vec2::new(5., 5.), true, false));
    assert_eq!(
        output,
        vec![G::Update {
            button: PointerButton::Primary,
            position: Vec2::new(-5., -5.)
        }]
    );
    assert_eq!(
        gestures(&mut scene, id, pointer(Vec2::new(5., 5.), false, true)),
        vec![G::End {
            button: PointerButton::Primary,
            position: Vec2::new(-5., -5.)
        }]
    );
}

#[test]
fn detailed_cancel_releases_without_end_or_activation() {
    use ImageViewportGestureAction as G;
    let start = Vec2::new(30., 30.);
    for cancellation in 0..4 {
        let (mut scene, id) = gesture_scene();
        let mut down = pointer(start, true, false);
        down.pointer_pressed = true;
        gestures(&mut scene, id, down);
        let mut cancel = pointer(start, true, false);
        match cancellation {
            0 => cancel.cancel = true,
            1 => cancel.window_focused = Some(false),
            2 => cancel.pointer = None,
            _ => cancel.pointer.as_mut().unwrap().position.x = f32::NAN,
        }
        let frame = scene.update(SIZE, cancel);
        let output: Vec<_> = frame
            .actions
            .iter()
            .filter_map(|a| G::from_ui(a, id))
            .collect();
        assert!(
            output.contains(&G::Cancel),
            "case {cancellation}: {output:?}"
        );
        assert!(!output.iter().any(|a| matches!(a, G::End { .. })));
        assert!(!frame.actions.iter().any(|a| matches!(
            ImageViewportAction::from_ui(a, id),
            Some(ImageViewportAction::Activate(_))
        )));
        assert!(
            !gestures(&mut scene, id, pointer(start, false, true))
                .iter()
                .any(|a| matches!(a, G::End { .. }))
        );
    }
}

#[test]
fn detailed_decoder_is_strict_and_disjoint_from_legacy() {
    use ImageViewportGestureAction as G;
    let id = WidgetId::from_u128(7);
    let position = Vec2::new(-3., 150.);
    for value in [
        G::Hover(position),
        G::Begin {
            button: PointerButton::Primary,
            position,
        },
        G::Update {
            button: PointerButton::Secondary,
            position,
        },
        G::End {
            button: PointerButton::Primary,
            position,
        },
        G::Cancel,
    ] {
        let action = value.to_ui(id);
        assert_eq!(G::from_ui(&action, id), Some(value));
        assert_eq!(G::from_ui(&action, WidgetId::from_u128(8)), None);
        assert_eq!(ImageViewportAction::from_ui(&action, id), None);
        let mut wrong_kind = action.clone();
        wrong_kind.kind = UiActionKind::Custom;
        assert_eq!(G::from_ui(&wrong_kind, id), None);
    }
    assert_eq!(G::from_ui(&ImageViewportAction::Cancel.to_ui(id), id), None);
    assert_eq!(
        G::from_ui(&G::Hover(Vec2::new(f32::NAN, 0.)).to_ui(id), id),
        None
    );
    let overflow = UiAction::new(id, UiActionKind::Moved).with_value(UiActionValue::Property {
        key: GESTURE_PRIMARY.into(),
        value: UiPropertyValue::Vector2([f64::MAX, 0.]),
    });
    assert_eq!(G::from_ui(&overflow, id), None);
    let (mut scene, id) = scene();
    let mut down = pointer(Vec2::new(20., 20.), true, false);
    down.pointer_pressed = true;
    assert!(gestures(&mut scene, id, down).is_empty());
    assert!(gestures(&mut scene, id, pointer(Vec2::new(50., 30.), false, true)).is_empty());
}

#[test]
fn routed_primary_slop_capture_outside_and_matching_release() {
    let (mut scene, id) = scene();
    let start = Vec2::new(20., 20.);
    let mut down = pointer(start, true, false);
    down.pointer_pressed = true;
    assert!(actions(&mut scene, id, down).is_empty());
    assert_eq!(scene.focused_widget(), Some(id));
    assert!(
        actions(
            &mut scene,
            id,
            pointer(start + Vec2::new(3., 0.), true, false)
        )
        .is_empty()
    );
    assert_eq!(
        actions(
            &mut scene,
            id,
            pointer(start + Vec2::new(4., 0.), true, false)
        ),
        vec![ImageViewportAction::PrimaryDrag(Vec2::new(4., 0.))]
    );
    assert_eq!(
        actions(&mut scene, id, pointer(Vec2::new(150., 90.), true, false)),
        vec![ImageViewportAction::PrimaryDrag(Vec2::new(126., 70.))]
    );
    assert_eq!(
        actions(&mut scene, id, pointer(Vec2::new(160., 100.), false, true)),
        vec![ImageViewportAction::PrimaryDrag(Vec2::new(10., 10.))]
    );
    assert!(actions(&mut scene, id, pointer(Vec2::new(170., 100.), false, false)).is_empty());
    assert!(
        scene
            .with_widget(id, |widget| widget
                .as_any()
                .downcast_ref::<ImageViewport>()
                .unwrap()
                .press
                .is_none())
            .unwrap()
    );
}

#[test]
fn routed_secondary_capture_releases_outside_without_click_activation() {
    let (mut scene, id) = scene();
    let mut down = pointer(Vec2::new(20., 20.), false, false);
    down.secondary_pointer_pressed = true;
    assert!(actions(&mut scene, id, down).is_empty());
    assert_eq!(
        actions(&mut scene, id, pointer(Vec2::new(130., 90.), false, false)),
        vec![ImageViewportAction::SecondaryDrag(Vec2::new(110., 70.))]
    );
    let mut up = pointer(Vec2::new(135., 95.), false, false);
    up.secondary_pointer_released = true;
    assert_eq!(
        actions(&mut scene, id, up),
        vec![ImageViewportAction::SecondaryDrag(Vec2::new(5., 5.))]
    );
    assert!(actions(&mut scene, id, pointer(Vec2::new(20., 20.), false, false)).is_empty());
    assert!(
        scene
            .with_widget(id, |widget| widget
                .as_any()
                .downcast_ref::<ImageViewport>()
                .unwrap()
                .press
                .is_none())
            .unwrap()
    );
}

#[test]
fn scene_secondary_click_requests_context_and_latched_shift_drag_only_pans() {
    let (mut scene, id) = scene();
    scene.with_widget_mut(id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<ImageViewport>()
            .unwrap()
            .set_secondary_policy(ImageViewportSecondaryPolicy::ContextMenuShiftPan);
    });

    let start = Vec2::new(20., 20.);
    let mut down = pointer(start, false, false);
    down.secondary_pointer_pressed = true;
    assert!(actions(&mut scene, id, down).is_empty());
    let mut up = pointer(start, false, false);
    up.secondary_pointer_released = true;
    let frame = scene.update(SIZE, up);
    assert_eq!(
        frame
            .actions
            .iter()
            .filter_map(|action| ImageViewport::context_position_from_ui(action, id))
            .collect::<Vec<_>>(),
        [start]
    );

    let mut down = pointer(start, false, false);
    down.secondary_pointer_pressed = true;
    scene.update(SIZE, down);
    assert!(actions(&mut scene, id, pointer(Vec2::new(40., 20.), false, false)).is_empty());
    let mut up = pointer(Vec2::new(40., 20.), false, false);
    up.secondary_pointer_released = true;
    let frame = scene.update(SIZE, up);
    assert!(frame.actions.iter().all(|action| {
        ImageViewport::context_position_from_ui(action, id).is_none()
            && ImageViewportAction::from_ui(action, id).is_none()
    }));

    let mut down = pointer(start, false, false);
    down.secondary_pointer_pressed = true;
    down.modifiers.shift = true;
    scene.update(SIZE, down);
    let moved = pointer(Vec2::new(40., 20.), false, false);
    assert_eq!(
        actions(&mut scene, id, moved),
        [ImageViewportAction::SecondaryDrag(Vec2::new(20., 0.))],
        "releasing Shift during the drag retains the pan selected at press"
    );
    let mut up = pointer(Vec2::new(40., 20.), false, false);
    up.secondary_pointer_released = true;
    let frame = scene.update(SIZE, up);
    assert!(
        frame
            .actions
            .iter()
            .all(|action| ImageViewport::context_position_from_ui(action, id).is_none())
    );

    let mut down = pointer(start, false, false);
    down.secondary_pointer_pressed = true;
    down.modifiers.shift = true;
    scene.update(SIZE, down);
    let mut up = pointer(start, false, false);
    up.secondary_pointer_released = true;
    let frame = scene.update(SIZE, up);
    assert!(frame.actions.iter().all(|action| {
        ImageViewport::context_position_from_ui(action, id).is_none()
            && ImageViewportAction::from_ui(action, id).is_none()
    }));

    let mut down = pointer(start, false, false);
    down.secondary_pointer_pressed = true;
    scene.update(SIZE, down);
    let mut moved = pointer(Vec2::new(40., 20.), false, false);
    moved.modifiers.shift = true;
    assert!(
        actions(&mut scene, id, moved).is_empty(),
        "pressing Shift after a context press cannot turn it into a pan"
    );
    let mut up = pointer(Vec2::new(40., 20.), false, false);
    up.secondary_pointer_released = true;
    let frame = scene.update(SIZE, up);
    assert!(
        frame
            .actions
            .iter()
            .all(|action| ImageViewport::context_position_from_ui(action, id).is_none())
    );
}

#[test]
fn routed_click_wheel_keyboard_cancel_and_focus_loss() {
    let (mut scene, id) = scene();
    let start = Vec2::new(20., 20.);
    let mut down = pointer(start, true, false);
    down.pointer_pressed = true;
    actions(&mut scene, id, down.clone());
    assert_eq!(
        actions(
            &mut scene,
            id,
            pointer(start + Vec2::new(2., 1.), false, true)
        ),
        vec![ImageViewportAction::Activate(start + Vec2::new(2., 1.))]
    );
    let mut wheel = pointer(start, false, false);
    wheel.scroll_delta = Vec2::new(3., -12.);
    assert_eq!(
        actions(&mut scene, id, wheel.clone()),
        vec![ImageViewportAction::Wheel(wheel.scroll_delta)]
    );
    wheel.pointer.as_mut().unwrap().position = Vec2::new(120., 100.);
    assert!(actions(&mut scene, id, wheel).is_empty());
    let mut activate = pointer(start, false, false);
    activate.activate = true;
    assert_eq!(
        actions(&mut scene, id, activate),
        vec![ImageViewportAction::Activate(SIZE * 0.5)]
    );
    actions(&mut scene, id, down.clone());
    let mut cancel = pointer(start, true, false);
    cancel.cancel = true;
    assert_eq!(
        actions(&mut scene, id, cancel),
        vec![ImageViewportAction::Cancel]
    );
    assert!(actions(&mut scene, id, pointer(Vec2::new(50., 30.), true, false)).is_empty());
    actions(&mut scene, id, down.clone());
    assert_eq!(
        actions(&mut scene, id, UiInput::default()),
        vec![ImageViewportAction::Cancel]
    );
    actions(&mut scene, id, down);
    let mut unfocused = pointer(start, true, false);
    unfocused.window_focused = Some(false);
    assert_eq!(
        actions(&mut scene, id, unfocused),
        vec![ImageViewportAction::Cancel]
    );
    assert!(
        scene
            .with_widget(id, |widget| widget
                .as_any()
                .downcast_ref::<ImageViewport>()
                .unwrap()
                .press
                .is_none())
            .unwrap()
    );
}

#[test]
fn activation_uses_local_pixels_inside_an_offset_parent() {
    let viewport = ImageViewport::new(ExternalImageId::new());
    let id = viewport.id();
    let mut parent = eui::SizeBox::new().with_child(viewport);
    parent.set_padding(Vec2::splat(10.));
    let mut scene = UiScene::new(parent);
    scene.update(SIZE, UiInput::default());
    assert_eq!(scene.duplicate_widget_ids().count(), 0);
    let bounds = scene.with_widget(id, |widget| widget.bounds()).unwrap();
    assert_eq!(bounds.min, Vec2::splat(10.));
    let position = bounds.min + Vec2::new(12., 15.);
    let mut down = pointer(position, true, false);
    down.pointer_pressed = true;
    actions(&mut scene, id, down);
    assert_eq!(
        actions(&mut scene, id, pointer(position, false, true)),
        vec![ImageViewportAction::Activate(Vec2::new(12., 15.))]
    );
}

#[test]
fn resize_keeps_source_and_paints_between_parent_background_and_overlay() {
    let source = ExternalImageId::new();
    let mut viewport = ImageViewport::new(source);
    let id = viewport.id();
    assert_eq!(viewport.measure(LayoutConstraints::loose(SIZE)), SIZE);
    assert_eq!(
        viewport.measure(LayoutConstraints::new(
            Vec2::new(3., 4.),
            Vec2::splat(f32::INFINITY)
        )),
        Vec2::new(3., 4.)
    );
    for bounds in [
        Rect::from_min_max(Vec2::new(10., 20.), Vec2::new(110., 100.)),
        Rect::from_min_max(Vec2::new(30., 40.), Vec2::new(230., 200.)),
    ] {
        viewport.arrange(bounds);
        assert_eq!(viewport.bounds(), bounds);
        let mut font = FontAtlas::default();
        let mut paint = Renderer::new(&mut font, None);
        paint.draw_rect(bounds, Some(Color32::from_rgb(0, 0, 255)), None);
        viewport.render(&mut paint);
        paint.draw_rect(
            Rect::from_min_max(bounds.min, bounds.min + Vec2::splat(5.)),
            Some(Color32::from_rgb(0, 255, 0)),
            None,
        );
        let mesh = paint.into_mesh();
        assert!(
            matches!(mesh.paint_images.as_slice(), [PaintImage::External(image)] if *image == source)
        );
        let external: Vec<_> = mesh
            .vertices
            .iter()
            .filter(|vertex| vertex.mode == EXTERNAL_IMAGE_MODE)
            .collect();
        assert_eq!(external.len(), 4);
        assert_eq!(external[0].pos, bounds.min);
        assert_eq!(external[2].pos, bounds.max);
        assert_ne!(mesh.vertices.first().unwrap().mode, EXTERNAL_IMAGE_MODE);
        assert_ne!(mesh.vertices.last().unwrap().mode, EXTERNAL_IMAGE_MODE);
        assert_eq!((viewport.id(), viewport.image_id()), (id, source));
        viewport.mark_clean();
    }
}

#[test]
fn semantic_decoder_rejects_other_widgets_wrong_kinds_and_nonfinite_values() {
    let id = WidgetId::from_u128(7);
    for value in [
        ImageViewportAction::PrimaryDrag(Vec2::new(1., 2.)),
        ImageViewportAction::SecondaryDrag(Vec2::new(-1., 2.)),
        ImageViewportAction::Wheel(Vec2::new(0., 4.)),
        ImageViewportAction::Activate(Vec2::new(12., 8.)),
        ImageViewportAction::Cancel,
    ] {
        let action = value.to_ui(id);
        assert_eq!(ImageViewportAction::from_ui(&action, id), Some(value));
        assert_eq!(
            ImageViewportAction::from_ui(&action, WidgetId::from_u128(8)),
            None
        );
    }
    let mut action = ImageViewportAction::PrimaryDrag(Vec2::new(1., 0.)).to_ui(id);
    action.kind = UiActionKind::Activated;
    assert_eq!(ImageViewportAction::from_ui(&action, id), None);
    let action = UiAction::new(id, UiActionKind::Moved).with_value(UiActionValue::Property {
        key: PRIMARY.into(),
        value: UiPropertyValue::Vector2([f64::MAX, 0.]),
    });
    assert_eq!(ImageViewportAction::from_ui(&action, id), None);
}
