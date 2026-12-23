use super::*;
use crate::widgets::widget::{BoundedSemanticsWidget, WidgetExt, WidgetSurface};
use crate::{Button, SemanticsAction, SemanticsActionRequest, UiFrame, UiRuntime, UiScene, VBox};
use input::{UiInputCollector, UiInputKey};

const SIZE: Vec2 = Vec2::new(360., 120.);
fn setup() -> (UiRuntime, WidgetId, WidgetId) {
    let mut root = VBox::new();
    let id = root.push(Switch::new());
    let other = root.push(Button::new("Other"));
    let mut runtime = UiRuntime::new(UiScene::new(root));
    runtime.update(SIZE);
    (runtime, id, other)
}
fn edit(runtime: &mut UiRuntime, id: WidgetId, f: impl FnOnce(&mut Switch)) {
    runtime
        .scene_mut()
        .with_widget_mut(id, |w| f(w.as_any_mut().downcast_mut::<Switch>().unwrap()));
}
fn read<T>(runtime: &UiRuntime, id: WidgetId, f: impl FnOnce(&Switch) -> T) -> T {
    runtime
        .scene()
        .with_widget(id, |w| f(w.as_any().downcast_ref::<Switch>().unwrap()))
        .unwrap()
}
fn point(runtime: &UiRuntime, id: WidgetId) -> Vec2 {
    read(runtime, id, |w| {
        (w.control_bounds.min + w.control_bounds.max) * 0.5
    })
}
fn changes(frame: &UiFrame, id: WidgetId) -> Vec<bool> {
    frame
        .actions
        .iter()
        .filter_map(|a| {
            if a.source == id && a.kind == UiActionKind::ValueChanged {
                match a.value {
                    UiActionValue::Bool(value) => Some(value),
                    _ => panic!("non-Boolean Switch change"),
                }
            } else {
                None
            }
        })
        .collect()
}
fn click(runtime: &mut UiRuntime, point: Vec2) -> UiFrame {
    runtime.pointer_moved(point);
    runtime.pointer_pressed();
    runtime.pointer_released();
    runtime.update(SIZE)
}
fn key(
    runtime: &mut UiRuntime,
    collector: &mut UiInputCollector,
    key: UiInputKey,
    down: bool,
    repeat: bool,
) -> UiFrame {
    collector.key_input(key, down, repeat);
    runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.))
}
fn down(runtime: &mut UiRuntime, collector: &mut UiInputCollector, k: UiInputKey) -> UiFrame {
    key(runtime, collector, k, true, false)
}
fn up(runtime: &mut UiRuntime, collector: &mut UiInputCollector, k: UiInputKey) -> UiFrame {
    key(runtime, collector, k, false, false)
}

#[test]
fn switch_uses_design_metrics_and_animates_toggle_position() {
    let mut switch = Switch::new();
    assert_eq!(switch.preferred_size(), Vec2::new(44., 22.));
    switch.layout(Vec2::ZERO, switch.preferred_size());
    let off_x = switch.knob_bounds().min.x;
    let p = Vec2::new(22., 11.);
    let pointer = |pressed, released| EventState {
        pointer: Some(super::super::PointerState {
            position: p,
            pressed,
            released,
        }),
        ..Default::default()
    };
    assert_eq!(
        switch.update_interaction(pointer(true, false)),
        SwitchEvent::None
    );
    assert_eq!(
        switch.update_interaction(pointer(false, true)),
        SwitchEvent::Toggled(true)
    );
    switch.advance_motion(0.08, MotionTheme::default());
    assert!(switch.knob_bounds.min.x > off_x && switch.knob_bounds.min.x < 24.);
    assert!(switch.needs_frame());
    switch.advance_motion(0.08, MotionTheme::default());
    assert!((switch.knob_bounds.min.x - 24.).abs() < 1e-4);
    assert!(!switch.needs_frame());
    assert_eq!(switch.invalidation(), WidgetInvalidation::Paint);
}

#[test]
fn managed_switch_follows_runtime_theme() {
    let mut switch = Switch::new();
    switch.apply_theme(&Theme::light());
    assert_eq!(switch.style.background_on, Theme::light().palette.accent);
    assert_eq!(switch.style.size, Vec2::new(44., 22.));
    assert_eq!(switch.style.knob_size, 18.);
    assert_eq!(switch.style.knob_color, Color32::white());
    switch.set_size(SwitchSize::Small);
    switch.apply_theme(&Theme::dark());
    assert_eq!(switch.size(), SwitchSize::Small);
    assert_eq!(switch.preferred_size(), Vec2::new(28., 16.));
    assert_eq!(switch.style.knob_size, 12.);
}

#[test]
fn switch_slot_keeps_exact_bounds_and_natural_track_knob_geometry() {
    let mut switch = Switch::new();
    let size = switch.style.size;
    switch.layout(Vec2::ZERO, Vec2::new(600., 200.));
    assert_eq!(switch.bounds().size(), size);
    assert_eq!(switch.control_bounds, switch.bounds);
    let rect = Rect::from_min_max(Vec2::new(100., 200.), Vec2::new(320., 256.));
    switch.arrange_in_slot(rect);
    assert_eq!(switch.bounds(), rect);
    assert_eq!(switch.control_bounds.size(), size);
    assert_eq!(switch.control_bounds.min.x, rect.min.x);
    assert_eq!(switch.control_bounds.min.y, 217.);
    assert!(switch.knob_bounds.min.x >= switch.control_bounds.min.x);
    assert!(switch.knob_bounds.max.x <= switch.control_bounds.max.x);
    assert_eq!(switch.layout_support(), crate::layout::LayoutSupport::Slot);
}

#[test]
fn click_is_single_change_and_only_visible_track_activates_in_stretched_slot() {
    let mut switch = Switch::new();
    let id = switch.id();
    switch.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(200., 40.)));
    // 直接路由事件保留精确的作者 Slot；不让父级重排掩盖多余命中区域。
    let route = [id];
    for (point, expected) in [(Vec2::new(180., 20.), false), (Vec2::new(20., 20.), true)] {
        let mut emitted = Vec::new();
        for kind in [PointerEventKind::Down, PointerEventKind::Up] {
            let mut ctx = EventContext::new(UiEventPhase::Target, id, id, &route);
            switch.handle_event(
                &mut ctx,
                &UiEvent {
                    target: id,
                    kind: UiEventKind::Pointer(super::super::PointerEvent {
                        kind,
                        button: Default::default(),
                        position: point,
                        pressed: kind == PointerEventKind::Down,
                        modifiers: Default::default(),
                    }),
                },
            );
            emitted.extend_from_slice(ctx.current_actions());
        }
        assert_eq!(switch.checked(), expected);
        assert_eq!(emitted.len(), usize::from(expected));
    }
    let (mut runtime, id, _) = setup();
    let p = point(&runtime, id);
    assert_eq!(changes(&click(&mut runtime, p), id), vec![true]);
    assert!(changes(&runtime.update(SIZE), id).is_empty());
}

#[test]
fn pointer_drag_out_escape_and_window_blur_cancel_without_change() {
    for mode in 0..3 {
        let (mut runtime, id, _) = setup();
        let p = point(&runtime, id);
        runtime.pointer_moved(p);
        runtime.pointer_pressed();
        assert!(changes(&runtime.update(SIZE), id).is_empty());
        match mode {
            0 => runtime.pointer_moved(Vec2::new(350., 115.)),
            1 => {
                let mut c = UiInputCollector::default();
                assert!(changes(&down(&mut runtime, &mut c, UiInputKey::Escape), id).is_empty());
            }
            _ => {
                let mut collector = UiInputCollector::default();
                collector.focus_lost();
                runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.));
            }
        }
        runtime.pointer_released();
        assert!(changes(&runtime.update(SIZE), id).is_empty());
        assert!(!read(&runtime, id, Switch::checked));
    }
}

#[test]
fn space_waits_for_release_and_repeats_do_not_toggle_enter_fires_once_on_down() {
    let (mut runtime, id, _) = setup();
    runtime.focus_widget(id);
    runtime.update(SIZE);
    let mut c = UiInputCollector::default();
    assert!(changes(&down(&mut runtime, &mut c, UiInputKey::Space), id).is_empty());
    for _ in 0..3 {
        assert!(
            changes(
                &key(&mut runtime, &mut c, UiInputKey::Space, true, true),
                id
            )
            .is_empty()
        );
    }
    assert_eq!(
        changes(&up(&mut runtime, &mut c, UiInputKey::Space), id),
        vec![true]
    );
    assert!(changes(&up(&mut runtime, &mut c, UiInputKey::Space), id).is_empty());
    assert_eq!(
        changes(&down(&mut runtime, &mut c, UiInputKey::Enter), id),
        vec![false]
    );
    for _ in 0..3 {
        assert!(
            changes(
                &key(&mut runtime, &mut c, UiInputKey::Enter, true, true),
                id
            )
            .is_empty()
        );
    }
    assert!(changes(&up(&mut runtime, &mut c, UiInputKey::Enter), id).is_empty());
    assert_eq!(
        changes(&down(&mut runtime, &mut c, UiInputKey::Enter), id),
        vec![true]
    );
}

#[test]
fn left_and_right_set_values_idempotently_and_vertical_arrows_are_inert() {
    let (mut runtime, id, _) = setup();
    runtime.focus_widget(id);
    runtime.update(SIZE);
    let mut c = UiInputCollector::default();
    for (k, expected) in [
        (UiInputKey::ArrowLeft, vec![]),
        (UiInputKey::ArrowRight, vec![true]),
        (UiInputKey::ArrowRight, vec![]),
        (UiInputKey::ArrowUp, vec![]),
        (UiInputKey::ArrowDown, vec![]),
        (UiInputKey::ArrowLeft, vec![false]),
        (UiInputKey::ArrowLeft, vec![]),
    ] {
        assert_eq!(
            changes(&down(&mut runtime, &mut c, k.clone()), id),
            expected
        );
        assert!(changes(&up(&mut runtime, &mut c, k.clone()), id).is_empty());
    }
}

#[test]
fn space_cancel_on_escape_focus_loss_and_direction_prevents_late_release() {
    for mode in 0..3 {
        let (mut runtime, id, other) = setup();
        runtime.focus_widget(id);
        runtime.update(SIZE);
        let mut c = UiInputCollector::default();
        down(&mut runtime, &mut c, UiInputKey::Space);
        match mode {
            0 => {
                down(&mut runtime, &mut c, UiInputKey::Escape);
            }
            1 => {
                runtime.focus_widget(other);
                runtime.update(SIZE);
            }
            _ => {
                assert_eq!(
                    changes(&down(&mut runtime, &mut c, UiInputKey::ArrowRight), id),
                    vec![true]
                );
            }
        }
        assert!(changes(&up(&mut runtime, &mut c, UiInputKey::Space), id).is_empty());
        assert_eq!(read(&runtime, id, Switch::checked), mode == 2);
    }
}

#[test]
fn host_change_cancels_pointer_and_keyboard_press_but_equal_binding_does_not() {
    for keyboard in [false, true] {
        let (mut runtime, id, _) = setup();
        runtime.focus_widget(id);
        runtime.update(SIZE);
        let mut c = UiInputCollector::default();
        if keyboard {
            down(&mut runtime, &mut c, UiInputKey::Space);
        } else {
            let p = point(&runtime, id);
            runtime.pointer_moved(p);
            runtime.pointer_pressed();
            runtime.update(SIZE);
        }
        edit(&mut runtime, id, |w| w.set_checked(true));
        assert!(changes(&runtime.update(SIZE), id).is_empty());
        let frame = if keyboard {
            up(&mut runtime, &mut c, UiInputKey::Space)
        } else {
            runtime.pointer_released();
            runtime.update(SIZE)
        };
        assert!(changes(&frame, id).is_empty());
        assert!(read(&runtime, id, Switch::checked));
    }
    let (mut runtime, id, _) = setup();
    runtime.focus_widget(id);
    runtime.update(SIZE);
    let mut c = UiInputCollector::default();
    down(&mut runtime, &mut c, UiInputKey::Space);
    edit(&mut runtime, id, |w| w.set_checked(false));
    assert_eq!(
        changes(&up(&mut runtime, &mut c, UiInputKey::Space), id),
        vec![true]
    );
}

fn set_gate(w: &mut Switch, gate: usize, blocked: bool) {
    match gate {
        0 => w.set_enabled(!blocked),
        1 => w.set_loading(blocked),
        _ => w.set_read_only(blocked),
    }
}

#[test]
fn disabled_loading_readonly_block_all_input_and_semantic_paths_then_recover() {
    for gate in 0..3 {
        let (mut runtime, id, _) = setup();
        edit(&mut runtime, id, |w| {
            w.set_checked(true);
            set_gate(w, gate, true);
        });
        runtime.update(SIZE);
        let p = point(&runtime, id);
        assert!(changes(&click(&mut runtime, p), id).is_empty());
        runtime.focus_widget(id);
        runtime.update(SIZE);
        let mut c = UiInputCollector::default();
        for k in [UiInputKey::Space, UiInputKey::Enter, UiInputKey::ArrowLeft] {
            assert!(changes(&down(&mut runtime, &mut c, k.clone()), id).is_empty());
            assert!(changes(&up(&mut runtime, &mut c, k.clone()), id).is_empty());
        }
        runtime.perform_semantics_action(SemanticsActionRequest {
            target: id,
            action: SemanticsAction::Activate,
        });
        assert!(changes(&runtime.update(SIZE), id).is_empty());
        assert!(read(&runtime, id, Switch::checked));
        assert!(read(&runtime, id, |w| w.semantics().actions.is_empty()));
        assert_eq!(read(&runtime, id, Switch::is_enabled), gate != 0);
        assert_eq!(read(&runtime, id, WidgetExt::is_focusable), gate == 2);
        // 即使直接调用旧入口或 AX 入口，也必须遵守同一门禁。
        edit(&mut runtime, id, |w| {
            assert_eq!(
                w.update_interaction(EventState {
                    focus: true,
                    activate: true,
                    ..Default::default()
                }),
                SwitchEvent::None
            );
            let update = w
                .perform_semantics_action(id, &SemanticsAction::Activate)
                .unwrap();
            assert!(update.actions.is_empty());
            set_gate(w, gate, false);
        });
        runtime.update(SIZE);
        assert_eq!(changes(&click(&mut runtime, p), id), vec![false]);
    }
}

#[test]
fn transient_gate_change_retires_armed_press_before_restore() {
    for gate in 0..3 {
        for keyboard in [false, true] {
            let (mut runtime, id, _) = setup();
            runtime.focus_widget(id);
            runtime.update(SIZE);
            let mut c = UiInputCollector::default();
            if keyboard {
                down(&mut runtime, &mut c, UiInputKey::Space);
            } else {
                let p = point(&runtime, id);
                runtime.pointer_moved(p);
                runtime.pointer_pressed();
                runtime.update(SIZE);
            }
            edit(&mut runtime, id, |w| {
                set_gate(w, gate, true);
                set_gate(w, gate, false);
            });
            let f = if keyboard {
                up(&mut runtime, &mut c, UiInputKey::Space)
            } else {
                runtime.pointer_released();
                runtime.update(SIZE)
            };
            assert!(changes(&f, id).is_empty());
            assert!(!read(&runtime, id, Switch::checked));
        }
    }
}

#[test]
fn semantic_activation_is_named_bounded_single_bool_and_does_not_replay_space() {
    let (mut runtime, id, _) = setup();
    edit(&mut runtime, id, |w| {
        w.set_semantics_label(Some("自动保存".into()));
        w.set_checked_text("开启");
        w.set_unchecked_text("关闭");
    });
    runtime.focus_widget(id);
    runtime.update(SIZE);
    let mut c = UiInputCollector::default();
    down(&mut runtime, &mut c, UiInputKey::Space);
    runtime.perform_semantics_action(SemanticsActionRequest {
        target: id,
        action: SemanticsAction::Activate,
    });
    assert_eq!(changes(&runtime.update(SIZE), id), vec![true]);
    assert!(changes(&up(&mut runtime, &mut c, UiInputKey::Space), id).is_empty());
    let s = read(&runtime, id, BoundedSemanticsWidget::semantics);
    assert_eq!(s.label.as_deref(), Some("自动保存"));
    assert_eq!(s.value.as_deref(), Some("开启"));
    assert_eq!(s.checked, Some(CheckedState::True));
    let bounded = runtime
        .scene()
        .semantics_subtree_bounded(id, crate::SemanticsLimits::default())
        .unwrap();
    assert_eq!(bounded.nodes.len(), 1);
}

#[test]
fn content_uses_max_of_both_states_and_switching_only_invalidates_paint() {
    let mut w = Switch::new();
    w.set_checked_text("开启自动保存 Auto Save");
    w.set_unchecked_text("关");
    w.set_checked_icon(Some(IconRef::from_static("cell/status/check")));
    w.set_unchecked_icon(Some(IconRef::from_static("cell/actions/close")));
    let natural = w.preferred_size();
    assert!(natural.x > 44.);
    w.layout(Vec2::ZERO, natural);
    w.mark_clean();
    w.set_checked(true);
    assert_eq!(w.preferred_size(), natural);
    assert_eq!(w.invalidation(), WidgetInvalidation::Paint);
    assert!(!w.needs_frame());
    assert!(w.content_bounds(true).min.x >= w.control_bounds.min.x);
    assert!(w.content_bounds(true).max.x <= w.knob_bounds.min.x);
    w.set_checked(false);
    assert_eq!(w.preferred_size(), natural);
    let mut collector = crate::IconRequestCollector::new(w.bounds(), 1.);
    w.collect_icon_requests(&mut collector);
    assert_eq!(collector.len(), 1);
}

#[test]
fn tiny_and_zero_slots_never_invert_knob_or_escape_control_geometry() {
    for size in [SwitchSize::Medium, SwitchSize::Small] {
        for width in [0., 1., 3., 12., 28., 300.] {
            for height in [0., 1., 3., 8., 16., 40.] {
                let mut w = Switch::new();
                w.set_size(size);
                w.set_checked_text("开关");
                for checked in [false, true] {
                    w.set_checked(checked);
                    let rect = Rect::from_min_max(
                        Vec2::new(20., 30.),
                        Vec2::new(20. + width, 30. + height),
                    );
                    w.arrange_in_slot(rect);
                    assert_eq!(w.bounds(), rect);
                    let b = w.knob_bounds;
                    let c = w.control_bounds;
                    assert!(
                        b.min.x >= c.min.x
                            && b.min.y >= c.min.y
                            && b.max.x <= c.max.x
                            && b.max.y <= c.max.y,
                        "{size:?}/{width}/{height}: {b:?}/{c:?}"
                    );
                    assert!(b.width() >= 0. && b.height() >= 0.);
                    let content = w.content_bounds(checked);
                    assert!(content.width() >= 0. && content.height() >= 0.);
                }
            }
        }
    }
}

#[test]
fn custom_style_survives_theme_and_loading_never_changes_layout_or_value() {
    let mut style = SwitchStyle::from_theme(&Theme::dark());
    style.size = Vec2::new(38., 20.);
    style.knob_size = 14.;
    style.knob_margin = 3.;
    style.background_on = Color32::from_rgb(1, 2, 3);
    let mut w = Switch::with_style(style);
    w.set_checked(true);
    w.apply_theme(&Theme::light());
    assert_eq!(*w.style(), style);
    w.layout(Vec2::ZERO, w.preferred_size());
    w.mark_clean();
    let rect = w.control_bounds;
    let natural = w.preferred_size();
    w.set_loading(true);
    assert_eq!(w.invalidation(), WidgetInvalidation::Paint);
    assert!(w.checked());
    assert!(w.is_enabled());
    assert_eq!(w.control_bounds, rect);
    assert_eq!(w.preferred_size(), natural);
    assert_eq!(w.semantics().description.as_deref(), Some("加载中"));
}

#[test]
fn loading_motion_is_finite_respects_reduced_motion_and_sleeps_after_completion() {
    fn advance_frame(w: &mut Switch, delta_seconds: f32, motion_theme: MotionTheme) {
        let id = w.id();
        let path = [id];
        let mut ctx = EventContext::new_for_scene(
            UiEventPhase::Target,
            id,
            id,
            &path,
            None,
            false,
            motion_theme,
        );
        w.handle_event(
            &mut ctx,
            &UiEvent {
                target: id,
                kind: UiEventKind::Frame { delta_seconds },
            },
        );
    }

    let mut w = Switch::new();
    w.layout(Vec2::ZERO, w.preferred_size());
    w.set_loading(true);
    assert!(w.needs_frame());
    advance_frame(&mut w, 0.03, MotionTheme::default());
    assert!(w.spinner_phase > 0.);
    let phase = w.spinner_phase;
    for dt in [f32::NAN, f32::INFINITY, -1.] {
        advance_frame(&mut w, dt, MotionTheme::default());
        assert_eq!(w.spinner_phase, phase);
    }
    advance_frame(
        &mut w,
        0.1,
        MotionTheme::default().with_reduced_motion(true),
    );
    assert!(!w.needs_frame());
    advance_frame(&mut w, 0.1, MotionTheme::disabled());
    assert!(!w.needs_frame());
    w.set_loading(false);
    advance_frame(&mut w, 1., MotionTheme::default());
    assert!(!w.needs_frame());
    assert!(w.semantics().description.is_none());
}

#[test]
fn physical_repeat_after_host_retirement_or_gate_restore_does_not_rearm() {
    for k in [UiInputKey::Space, UiInputKey::Enter] {
        for gate in 0..3 {
            let (mut runtime, id, _) = setup();
            runtime.focus_widget(id);
            runtime.update(SIZE);
            let mut c = UiInputCollector::default();
            let first = down(&mut runtime, &mut c, k.clone());
            assert_eq!(
                changes(&first, id),
                if k == UiInputKey::Enter {
                    vec![true]
                } else {
                    vec![]
                }
            );
            edit(&mut runtime, id, |w| {
                set_gate(w, gate, true);
                set_gate(w, gate, false);
                w.set_checked(true);
            });
            assert!(changes(&runtime.update(SIZE), id).is_empty());
            assert!(changes(&key(&mut runtime, &mut c, k.clone(), true, true), id).is_empty());
            assert!(changes(&up(&mut runtime, &mut c, k.clone()), id).is_empty());
            assert!(read(&runtime, id, Switch::checked));
            let fresh = down(&mut runtime, &mut c, k.clone());
            let released = up(&mut runtime, &mut c, k.clone());
            let events = [changes(&fresh, id), changes(&released, id)].concat();
            assert_eq!(events, vec![false]);
        }
    }
}

#[test]
fn secondary_pointer_does_not_toggle_or_complete_primary_press() {
    let (mut runtime, id, _) = setup();
    let p = point(&runtime, id);
    let mut collector = UiInputCollector::default();
    collector.pointer_moved(p);
    collector.secondary_pressed();
    collector.secondary_released();
    let frame = runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.));
    assert!(changes(&frame, id).is_empty());
    assert!(!read(&runtime, id, Switch::checked));
    assert_eq!(changes(&click(&mut runtime, p), id), vec![true]);
}

#[test]
fn zero_area_pointer_is_inert_and_zero_layout_retires_an_armed_pointer() {
    for size in [Vec2::ZERO, Vec2::new(0., 22.), Vec2::new(44., 0.)] {
        let mut w = Switch::new();
        let id = w.id();
        let path = [id];
        w.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, size));
        for kind in [PointerEventKind::Down, PointerEventKind::Up] {
            let mut ctx = EventContext::new(UiEventPhase::Target, id, id, &path);
            w.handle_event(
                &mut ctx,
                &UiEvent {
                    target: id,
                    kind: UiEventKind::Pointer(super::super::PointerEvent {
                        kind,
                        button: Default::default(),
                        position: Vec2::ZERO,
                        pressed: kind == PointerEventKind::Down,
                        modifiers: Default::default(),
                    }),
                },
            );
            assert!(ctx.current_actions().is_empty());
        }
        assert!(!w.checked());
        let interaction = EventState {
            pointer: Some(super::super::PointerState {
                position: Vec2::ZERO,
                pressed: true,
                released: true,
            }),
            ..Default::default()
        };
        assert_eq!(w.update_interaction(interaction), SwitchEvent::None);
    }
    let mut w = Switch::new();
    let id = w.id();
    let path = [id];
    w.layout(Vec2::ZERO, Vec2::new(44., 22.));
    let event = |kind| UiEvent {
        target: id,
        kind: UiEventKind::Pointer(super::super::PointerEvent {
            kind,
            button: Default::default(),
            position: Vec2::new(20., 11.),
            pressed: kind == PointerEventKind::Down,
            modifiers: Default::default(),
        }),
    };
    w.handle_event(
        &mut EventContext::new(UiEventPhase::Target, id, id, &path),
        &event(PointerEventKind::Down),
    );
    w.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::ZERO));
    w.layout(Vec2::ZERO, Vec2::new(44., 22.));
    let mut ctx = EventContext::new(UiEventPhase::Target, id, id, &path);
    w.handle_event(&mut ctx, &event(PointerEventKind::Up));
    assert!(ctx.current_actions().is_empty());
    assert!(!w.checked());
}

#[test]
fn complete_public_activation_helpers_toggle_once_per_request_without_a_later_release() {
    let (mut runtime, id, _) = setup();
    runtime.focus_widget(id);
    runtime.update(SIZE);
    for value in [true, false] {
        runtime.activate();
        assert_eq!(changes(&runtime.update(SIZE), id), vec![value]);
        assert!(changes(&runtime.update(SIZE), id).is_empty());
    }
    for value in [true, false] {
        runtime.submit_text();
        assert_eq!(changes(&runtime.update(SIZE), id), vec![value]);
    }
    let switch = Switch::new();
    let id = switch.id();
    let mut scene = UiScene::new(switch);
    scene.request_focus(id);
    scene.update(SIZE, Default::default());
    for value in [true, false] {
        let f = scene.update(
            SIZE,
            crate::UiInput {
                activate: true,
                ..Default::default()
            },
        );
        assert_eq!(changes(&f, id), vec![value]);
        assert!(
            !scene
                .root()
                .as_any()
                .downcast_ref::<Switch>()
                .unwrap()
                .space_pressed
        );
    }
}

#[test]
fn real_font_raster_ink_is_centered_and_visible_for_two_sizes_and_both_states() {
    use crate::{FontAtlas, FontFamily, FontFamilyList, FontManager};
    use std::{cell::RefCell, rc::Rc};
    let mut manager = FontManager::empty();
    manager
        .register_font(
            "Switch QA Inter",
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
        .register_font("Switch QA Chinese", chinese_font)
        .unwrap();
    manager.set_default_family(
        FontRole::Ui,
        FontFamilyList::new([
            FontFamily::named("Switch QA Inter"),
            FontFamily::named("Switch QA Chinese"),
        ]),
    );
    let font = Rc::new(RefCell::new(FontAtlas::with_manager(manager)));
    for dpr in [1., 2.] {
        font.borrow_mut().set_scale_factor(dpr);
        for size in [SwitchSize::Medium, SwitchSize::Small] {
            for checked in [false, true] {
                let mut w = Switch::new();
                w.set_size(size);
                w.set_checked(checked);
                w.set_checked_text("开启 English Ag");
                w.set_unchecked_text("关闭 Off");
                let id = w.id();
                let mut runtime = UiRuntime::new(UiScene::with_shared_font(w, font.clone()));
                let frame = runtime.update(Vec2::new(400., 50.));
                assert!(!frame.mesh.glyphs.is_empty(), "{size:?}/{checked}/{dpr}");
                let track = read(&runtime, id, Switch::control_bounds);
                let font = font.borrow();
                assert!(font.last_error().is_none());
                let (tw, th) = font.texture_dimensions();
                let (mut lo, mut hi) = (Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY));
                for g in &frame.mesh.glyphs {
                    let (x0, y0) = (
                        (g.uv_min.x * tw as f32).round() as u32,
                        (g.uv_min.y * th as f32).round() as u32,
                    );
                    let (x1, y1) = (
                        (g.uv_max.x * tw as f32).round() as u32,
                        (g.uv_max.y * th as f32).round() as u32,
                    );
                    let step = Vec2::new(
                        (g.max.x - g.min.x) / (x1 - x0) as f32,
                        (g.max.y - g.min.y) / (y1 - y0) as f32,
                    );
                    for y in y0..y1 {
                        for x in x0..x1 {
                            if font.texture_data()[(y * tw + x) as usize] != 0 {
                                let p = g.min
                                    + Vec2::new((x - x0) as f32 * step.x, (y - y0) as f32 * step.y);
                                lo.x = lo.x.min(p.x);
                                lo.y = lo.y.min(p.y);
                                hi.x = hi.x.max(p.x + step.x);
                                hi.y = hi.y.max(p.y + step.y);
                            }
                        }
                    }
                }
                assert!(lo.x.is_finite());
                let delta = ((lo.y + hi.y) - (track.min.y + track.max.y)) * 0.5;
                assert!(
                    delta.abs() <= 1.1,
                    "{size:?}/{checked}/{dpr}: ink={lo:?}..{hi:?}, track={track:?}, delta={delta}"
                );
                assert!(lo.x >= track.min.x && hi.x <= track.max.x);
            }
        }
    }
}
