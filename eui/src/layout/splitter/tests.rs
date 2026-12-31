use super::*;
use crate::widgets::widget::{BoundedSemanticsWidget, WidgetExt, WidgetSurface};
use crate::{Label, UiRuntime, UiScene};
use input::{UiInputCollector, UiInputKey};

fn make(count: usize) -> Splitter {
    let mut s = Splitter::new();
    for _ in 0..count {
        s.push_panel(
            SplitterPanel::new(Label::new("content")).with_config(SplitterPanelConfig {
                collapsible: true,
                ..Default::default()
            }),
        )
        .unwrap();
    }
    s.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(600., 240.)));
    s
}
fn near(a: &[f32], b: &[f32]) {
    assert_eq!(a.len(), b.len());
    for (a, b) in a.iter().zip(b) {
        assert!((a - b).abs() < 0.01, "{a} != {b}");
    }
}
fn kinds(actions: &[UiAction]) -> Vec<UiActionKind> {
    actions.iter().map(|a| a.kind).collect()
}
fn event(s: &mut Splitter, kind: UiEventKind) -> Vec<UiAction> {
    let id = s.id;
    let path = [id];
    let mut c = EventContext::new_for_scene(
        UiEventPhase::Target,
        id,
        id,
        &path,
        Some(id),
        true,
        crate::motion::MotionTheme::default(),
    );
    s.handle_event(&mut c, &UiEvent { kind, target: id });
    c.current_actions().to_vec()
}
fn pointer(
    s: &mut Splitter,
    kind: PointerEventKind,
    position: Vec2,
    pressed: bool,
) -> Vec<UiAction> {
    event(
        s,
        UiEventKind::Pointer(crate::PointerEvent {
            kind,
            button: crate::PointerButton::Primary,
            position,
            pressed,
            modifiers: Default::default(),
        }),
    )
}
fn key(s: &mut Splitter, k: UiKey) -> Vec<UiAction> {
    event(
        s,
        UiEventKind::Key(crate::UiKeyEvent {
            key: k,
            repeat_count: 1,
            modifiers: Default::default(),
        }),
    )
}
fn settle(s: &mut Splitter) {
    s.arrange_in_slot(s.bounds);
}

#[test]
fn splitter_size_validation_is_strict_and_push_is_atomic() {
    assert_eq!(
        SplitterSize::parse("40%").unwrap(),
        SplitterSize::Percent(0.4)
    );
    assert_eq!(
        SplitterSize::parse("120px").unwrap(),
        SplitterSize::Pixels(120.)
    );
    for text in ["-1", "NaN", "inf", "101%", "-0.1%", "forty", "20fr"] {
        assert!(SplitterSize::parse(text).is_err(), "{text}");
    }
    let mut s = make(2);
    let before = s.sizes.clone();
    let bad = SplitterPanel::new(Label::new("bad")).with_config(SplitterPanelConfig {
        min: SplitterSize::Pixels(40.),
        max: Some(SplitterSize::Pixels(20.)),
        ..Default::default()
    });
    assert!(s.push_panel(bad).is_err());
    near(s.sizes(), &before);
    assert_eq!(s.panels.len(), 2);
    for bad in [
        vec![10.],
        vec![f32::NAN, 4.],
        vec![-1., 2.],
        vec![0., 0.],
        vec![f32::MAX, f32::MAX],
    ] {
        assert!(s.set_sizes(&bad).is_err());
        near(s.sizes(), &before);
    }
}

#[test]
fn splitter_exact_slot_zero_gap_geometry_and_resize_preserve_proportions() {
    let mut s = make(3);
    s.set_sizes(&[180., 240., 180.]).unwrap();
    settle(&mut s);
    for i in 0..2 {
        assert_eq!(s.panels[i].bounds.max.x, s.panels[i + 1].bounds.min.x);
        assert!((s.separator_bounds(i).unwrap().width() - 8.).abs() < 0.001);
    }
    assert_eq!(s.panels[2].bounds.max, s.bounds.max);
    near(&[s.sizes.iter().sum()], &[600.]);
    let ids: Vec<_> = s.panels.iter().map(|p| (p.id, p.content_id())).collect();
    s.arrange_in_slot(Rect::from_min_max(
        Vec2::new(17., 11.),
        Vec2::new(1217., 251.),
    ));
    near(s.sizes(), &[360., 480., 360.]);
    assert_eq!(
        ids,
        s.panels
            .iter()
            .map(|p| (p.id, p.content_id()))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        s.measure(LayoutConstraints::loose(Vec2::new(23., 17.))),
        Vec2::new(23., 17.)
    );
}

#[test]
fn splitter_legacy_size_box_arrange_preserves_the_resolved_outer_rectangle() {
    let mut holder = crate::SizeBox::new().with_child(make(2));
    holder.set_width(Some(520.));
    holder.set_height(Some(152.));
    holder.set_padding(Vec2::ZERO);
    holder.layout(Vec2::new(17., 11.), Vec2::new(900., 500.));
    let s = holder
        .child()
        .unwrap()
        .as_any()
        .downcast_ref::<Splitter>()
        .unwrap();
    assert_eq!(
        s.bounds(),
        Rect::from_min_max(Vec2::new(17., 11.), Vec2::new(537., 163.))
    );
    near(s.sizes(), &[260., 260.]);
    let mut direct = make(2);
    direct.arrange(Rect::from_min_max(Vec2::new(3., 4.), Vec2::new(193., 84.)));
    assert_eq!(direct.bounds().size(), Vec2::new(190., 80.));
}

#[test]
fn splitter_host_before_layout_zero_viewport_and_orientation_keep_ratios() {
    let mut s = make(2);
    s.arrange_in_slot(empty_rect());
    s.set_sizes(&[100., 300.]).unwrap();
    s.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(600., 200.)));
    near(s.sizes(), &[150., 450.]);
    s.arrange_in_slot(empty_rect());
    assert!(!s.is_focusable());
    near(s.sizes(), &[0., 0.]);
    s.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(600., 200.)));
    near(s.sizes(), &[150., 450.]);
    s.set_orientation(SplitterOrientation::Vertical);
    settle(&mut s);
    near(s.sizes(), &[50., 150.]);
    s.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(0., 200.)));
    assert!(!s.is_focusable());
    assert!(!s.can_resize(0));
}

#[test]
fn suspended_collapse_changes_restore_the_saved_allocation_at_the_new_size() {
    let mut fresh = Splitter::new();
    fresh
        .push_panel(
            SplitterPanel::new(Label::new("collapsed")).with_config(SplitterPanelConfig {
                default_size: Some(SplitterSize::Pixels(0.)),
                collapsible: true,
                ..Default::default()
            }),
        )
        .unwrap();
    fresh
        .push_panel(SplitterPanel::new(Label::new("open")))
        .unwrap();
    assert!(fresh.set_panel_collapsed(0, false).unwrap());
    fresh.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(300., 200.)));
    near(fresh.sizes(), &[150., 150.]);

    let mut s = make(3);
    s.set_sizes(&[120., 280., 200.]).unwrap();
    s.set_panel_collapsed(0, true).unwrap();
    s.arrange_in_slot(empty_rect());
    assert!(s.set_panel_collapsed(0, false).unwrap());
    assert!(s.set_panel_collapsed(2, true).unwrap());
    near(s.sizes(), &[0., 0., 0.]);
    s.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(300., 200.)));
    near(s.sizes(), &[60., 240., 0.]);
    assert_eq!(s.collapsed(), [false, false, true]);
    s.set_panel_collapsed(2, false).unwrap();
    near(s.sizes(), &[60., 140., 100.]);
}

#[test]
fn fixed_separator_routes_edge_clicks_to_content_and_preserves_auto_collapse_buttons() {
    let mut splitter = Splitter::new();
    let button = crate::Button::new("content");
    let button_id = button.id();
    splitter
        .push_panel(SplitterPanel::new(button).with_config(SplitterPanelConfig {
            resizable: false,
            collapsible: true,
            ..Default::default()
        }))
        .unwrap();
    splitter
        .push_panel(SplitterPanel::new(Label::new("other")))
        .unwrap();
    let (mut rt, mut input, id) = runtime(splitter);
    mutate(&mut rt, id, |s| {
        s.set_collapse_icon_mode(SplitterCollapseIconMode::Auto)
    });
    input.pointer_moved(Vec2::new(299., 120.));
    input.primary_pressed();
    step(&mut rt, &mut input);
    input.primary_released();
    assert!(
        step(&mut rt, &mut input)
            .actions
            .iter()
            .any(|a| a.source == button_id && a.kind == UiActionKind::Activated)
    );
    input.pointer_moved(Vec2::new(300., 96.));
    step(&mut rt, &mut input);
    input.primary_pressed();
    step(&mut rt, &mut input);
    input.primary_released();
    assert!(
        step(&mut rt, &mut input)
            .actions
            .iter()
            .any(|a| a.source == id && a.kind == UiActionKind::Collapsed)
    );
}

#[test]
fn splitter_infeasible_min_and_zero_max_are_explicit_and_never_overflow() {
    for (minimum, maximum) in [(400., None), (0., Some(SplitterSize::Pixels(0.)))] {
        let mut s = make(2);
        for i in 0..2 {
            s.set_panel_config(
                i,
                SplitterPanelConfig {
                    min: SplitterSize::Pixels(minimum),
                    max: maximum,
                    ..Default::default()
                },
            )
            .unwrap();
        }
        settle(&mut s);
        assert!(!s.constraints_satisfied());
        near(&[s.sizes.iter().sum()], &[600.]);
        assert!(s.sizes.iter().all(|v| v.is_finite() && *v >= 0.));
        for (p, size) in s.panels.iter().zip(&s.sizes) {
            near(&[p.bounds.width()], &[*size]);
            assert!(p.bounds.min.x >= s.bounds.min.x && p.bounds.max.x <= s.bounds.max.x);
        }
    }
}

#[test]
fn splitter_pointer_adjusts_adjacent_pair_and_confirms_once() {
    let mut s = make(3);
    let third = s.sizes[2];
    let bar = (s.separator_bounds(0).unwrap().min + s.separator_bounds(0).unwrap().max) * 0.5;
    assert_eq!(
        kinds(&pointer(&mut s, PointerEventKind::Down, bar, true)),
        vec![UiActionKind::EditStarted]
    );
    let u = pointer(
        &mut s,
        PointerEventKind::Move,
        bar + Vec2::new(75., 0.),
        true,
    );
    assert_eq!(kinds(&u), vec![UiActionKind::Resized]);
    settle(&mut s);
    near(s.sizes(), &[275., 125., third]);
    let u = pointer(
        &mut s,
        PointerEventKind::Up,
        bar + Vec2::new(75., 0.),
        false,
    );
    assert_eq!(
        kinds(&u),
        vec![UiActionKind::Completed, UiActionKind::EditConfirmed]
    );
    assert!(pointer(&mut s, PointerEventKind::Up, bar, false).is_empty());
    assert!(s.lease.is_none());
}

#[test]
fn splitter_limits_are_frozen_for_lease_and_collapsed_zero_can_drag_restore() {
    let mut s = make(2);
    s.set_sizes(&[200., 400.]).unwrap();
    s.start(0, 0., None);
    s.change(-200.);
    settle(&mut s);
    assert!(s.panels[0].collapsed);
    s.change(30.);
    near(s.sizes(), &[230., 370.]);
    s.finish();
    settle(&mut s);
    s.set_panel_collapsed(0, true).unwrap();
    settle(&mut s);
    assert!(s.can_resize(0));
    s.start(0, 0., None);
    s.change(40.);
    s.finish();
    near(s.sizes(), &[40., 560.]);
    s.set_panel_config(
        0,
        SplitterPanelConfig {
            collapsible: true,
            min: SplitterSize::Percent(0.2),
            ..Default::default()
        },
    )
    .unwrap();
    s.set_panel_collapsed(0, true).unwrap();
    settle(&mut s);
    assert!(!s.can_resize(0));
    s.set_panel_collapsed(0, false).unwrap();
    assert!(s.sizes[0] >= 120.);
}

#[test]
fn splitter_lazy_only_paints_candidate_until_release_and_cancel_discards_it() {
    let mut s = make(2);
    s.set_lazy(true);
    let original: Vec<_> = s.panels.iter().map(|p| p.bounds).collect();
    let baseline = s.sizes.clone();
    s.start(0, 0., None);
    let u = s.change(80.);
    assert!(!u.layout_requested);
    assert_eq!(kinds(&u.actions), vec![UiActionKind::Resized]);
    settle(&mut s);
    near(s.sizes(), &baseline);
    assert_eq!(
        original,
        s.panels.iter().map(|p| p.bounds).collect::<Vec<_>>()
    );
    near(s.preview_sizes().unwrap(), &[380., 220.]);
    let u = s.cancel();
    assert_eq!(kinds(&u.actions), vec![UiActionKind::EditCancelled]);
    assert!(s.preview_sizes().is_none());
    near(s.sizes(), &baseline);
    s.start(0, 0., None);
    s.change(80.);
    let u = s.finish();
    assert_eq!(
        kinds(&u.actions),
        vec![UiActionKind::Completed, UiActionKind::EditConfirmed]
    );
    settle(&mut s);
    near(s.sizes(), &[380., 220.]);
}

#[test]
fn splitter_cancel_paths_restore_baseline_and_late_up_never_confirms() {
    for cancellation in [
        UiEventKind::Key(crate::UiKeyEvent {
            key: UiKey::Escape,
            repeat_count: 1,
            modifiers: Default::default(),
        }),
        UiEventKind::Focus(crate::UiFocusEvent {
            kind: UiFocusEventKind::Out,
            origin: crate::FocusOrigin::Programmatic,
        }),
        UiEventKind::Pointer(crate::PointerEvent {
            kind: PointerEventKind::Cancel,
            button: crate::PointerButton::Primary,
            position: Vec2::ZERO,
            pressed: false,
            modifiers: Default::default(),
        }),
    ] {
        let mut s = make(2);
        s.start(0, 0., None);
        s.change(80.);
        let u = event(&mut s, cancellation);
        assert_eq!(kinds(&u), vec![UiActionKind::EditCancelled]);
        near(s.sizes(), &[300., 300.]);
        assert!(pointer(&mut s, PointerEventKind::Up, Vec2::ZERO, false).is_empty());
    }
}

#[test]
fn splitter_host_projection_equal_preserves_lease_but_different_value_retires() {
    let mut s = make(2);
    s.start(0, 0., None);
    s.change(40.);
    assert!(!s.set_sizes(&[340., 260.]).unwrap());
    assert!(s.lease.is_some());
    s.set_sizes(&[200., 400.]).unwrap();
    assert!(s.lease.is_none());
    assert!(s.needs_frame());
    let actions = event(&mut s, UiEventKind::Frame { delta_seconds: 0. });
    assert_eq!(kinds(&actions), vec![UiActionKind::EditCancelled]);
    near(s.sizes(), &[200., 400.]);
    assert!(event(&mut s, UiEventKind::Frame { delta_seconds: 0. }).is_empty());
    assert!(pointer(&mut s, PointerEventKind::Up, Vec2::ZERO, false).is_empty());
}

#[test]
fn splitter_collapse_retains_content_and_disabling_collapse_restores_atomically() {
    let mut s = make(2);
    let first = s.panels[0].content_id();
    s.set_sizes(&[5., 595.]).unwrap();
    s.set_panel_collapsed(0, true).unwrap();
    settle(&mut s);
    assert!(s.panels[0].visibility() == crate::WidgetVisibility::Collapsed);
    let mut active = 0;
    s.panels[0].visit_children(&mut |_| active += 1);
    assert_eq!(active, 0);
    let mut retained = vec![];
    s.panels[0].visit_all_children(&mut |c| retained.push(c.id()));
    assert_eq!(retained, vec![first]);
    s.set_panel_collapsed(0, false).unwrap();
    near(s.sizes(), &[5., 595.]);
    s.set_panel_collapsed(0, true).unwrap();
    s.set_panel_config(0, SplitterPanelConfig::default())
        .unwrap();
    assert!(!s.collapsed()[0]);
    assert!(s.sizes[0] > 0.);
    assert_eq!(s.panels[0].content_id(), first);
}

#[test]
fn splitter_semantics_cannot_interleave_pressed_button_and_hidden_stale_actions() {
    let mut s = make(2);
    s.set_collapse_icon_mode(SplitterCollapseIconMode::Always);
    let b = s.collapse_button_bounds(0, false).unwrap();
    pointer(&mut s, PointerEventKind::Down, (b.min + b.max) * 0.5, true);
    assert!(
        s.perform_semantics_action(
            s.separator_id(0),
            &crate::SemanticsAction::SetValue("400".into())
        )
        .is_none()
    );
    let cancel = s.cancel();
    assert!(cancel.actions.is_empty());
    s.set_collapse_icon_mode(SplitterCollapseIconMode::Hidden);
    let button = Uuid::new_v5(&s.separator_id(0), b"start");
    assert!(
        s.perform_semantics_action(button, &crate::SemanticsAction::Activate)
            .is_none()
    );
    assert!(
        s.perform_semantics_action(
            s.separator_id(0),
            &crate::SemanticsAction::SetValue("300".into())
        )
        .unwrap()
        .actions
        .is_empty()
    );
    assert!(
        s.perform_semantics_action(
            s.separator_id(0),
            &crate::SemanticsAction::SetValue("NaN".into())
        )
        .is_none()
    );
}

#[test]
fn splitter_focus_skips_disabled_first_separator_and_tab_visits_later_one() {
    let mut s = make(3);
    for p in &mut s.panels {
        p.config.collapsible = false;
    }
    s.panels[0].config.resizable = false;
    settle(&mut s);
    event(
        &mut s,
        UiEventKind::Focus(crate::UiFocusEvent {
            kind: UiFocusEventKind::In,
            origin: crate::FocusOrigin::Keyboard,
        }),
    );
    assert_eq!(s.active, 1);
    assert_eq!(
        kinds(&key(&mut s, UiKey::ArrowRight)),
        vec![UiActionKind::EditStarted, UiActionKind::Resized]
    );
    near(s.sizes(), &[200., 210., 190.]);
    s.finish();
    s.set_panel_config(0, SplitterPanelConfig::default())
        .unwrap();
    event(
        &mut s,
        UiEventKind::FocusNavigation(input::UiFocusNavigation::Previous),
    );
    assert_eq!(s.active, 0);
    event(
        &mut s,
        UiEventKind::FocusNavigation(input::UiFocusNavigation::Next),
    );
    assert_eq!(s.active, 1);
}

#[test]
fn splitter_retired_repeat_does_not_rearm_until_fresh_key_down() {
    let mut s = make(2);
    key(&mut s, UiKey::ArrowRight);
    key(&mut s, UiKey::Escape);
    near(s.sizes(), &[300., 300.]);
    event(
        &mut s,
        UiEventKind::KeyState {
            key: UiInputKey::ArrowRight,
            pressed: true,
            repeat: true,
            modifiers: Default::default(),
        },
    );
    assert!(key(&mut s, UiKey::ArrowRight).is_empty());
    assert!(s.lease.is_none());
    event(
        &mut s,
        UiEventKind::KeyState {
            key: UiInputKey::ArrowRight,
            pressed: false,
            repeat: false,
            modifiers: Default::default(),
        },
    );
    event(
        &mut s,
        UiEventKind::KeyState {
            key: UiInputKey::ArrowRight,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        },
    );
    assert!(!key(&mut s, UiKey::ArrowRight).is_empty());
    s.cancel();
    key(&mut s, UiKey::Enter);
    assert!(s.collapsed()[0]);
    key(&mut s, UiKey::Escape);
    event(
        &mut s,
        UiEventKind::KeyState {
            key: UiInputKey::Enter,
            pressed: true,
            repeat: true,
            modifiers: Default::default(),
        },
    );
    assert!(key(&mut s, UiKey::Enter).is_empty());
    assert!(s.collapsed()[0]);
}

#[test]
fn splitter_nonfinite_pointer_and_zero_cross_axis_cannot_change_sizes() {
    let mut s = make(2);
    s.start(0, 0., None);
    assert!(s.change(f32::NAN).actions.is_empty());
    assert!(s.change(f32::INFINITY).actions.is_empty());
    near(s.sizes(), &[300., 300.]);
    s.cancel();
    s.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(600., 0.)));
    assert!(!s.can_resize(0));
    assert!(!s.is_focusable());
    assert!(key(&mut s, UiKey::ArrowRight).is_empty());
}

#[test]
fn splitter_limits_budget_identity_and_tiny_geometry_are_bounded() {
    let mut s = make(0);
    s.set_collapse_icon_mode(SplitterCollapseIconMode::Always);
    assert!(s.separator_bounds(usize::MAX).is_none());
    assert!(s.collapse_button_bounds(usize::MAX, true).is_none());
    for _ in 0..64 {
        s.push_panel(SplitterPanel::new(Label::new("x"))).unwrap();
    }
    assert!(
        s.push_panel(SplitterPanel::new(Label::new("overflow")))
            .is_err()
    );
    assert!(s.separator_bounds(usize::MAX).is_none());
    assert!(s.collapse_button_bounds(usize::MAX, true).is_none());
    s.arrange_in_slot(Rect::from_min_max(
        Vec2::new(-2., -3.),
        Vec2::new(-1.999, -2.999),
    ));
    assert!(
        s.panels
            .iter()
            .all(|p| p.bounds.width() >= 0. && p.bounds.height() >= 0.)
    );
    near(&[s.sizes.iter().sum()], &[0.001]);
    let id = s.panels[20].id;
    let old = s.remove_panel(0).unwrap();
    assert_ne!(old.id, id);
    assert_eq!(s.panels[19].id, id);
    s.mark_clean();
    assert!(!s.needs_frame());
}

fn runtime(mut splitter: Splitter) -> (UiRuntime, UiInputCollector, WidgetId) {
    let id = splitter.id;
    splitter.set_collapse_icon_mode(SplitterCollapseIconMode::Always);
    let mut scene = UiScene::new(splitter);
    scene.set_root_slot_layout(true);
    let mut rt = UiRuntime::new(scene);
    let mut input = UiInputCollector::default();
    step(&mut rt, &mut input);
    (rt, input, id)
}
fn step(rt: &mut UiRuntime, input: &mut UiInputCollector) -> crate::UiFrame {
    rt.update_with_input(
        Vec2::new(600., 240.),
        &input.next_frame_with_delta(None, 0.),
    )
}
fn mutate(rt: &mut UiRuntime, id: WidgetId, f: impl FnOnce(&mut Splitter)) {
    rt.scene_mut()
        .with_widget_mut(id, |w| f(w.as_any_mut().downcast_mut().unwrap()))
        .unwrap();
}

#[test]
fn splitter_runtime_cancel_survives_render_without_new_input_and_sleeps_after_flush() {
    let (mut rt, mut input, id) = runtime(make(2));
    input.pointer_moved(Vec2::new(300., 120.));
    input.primary_pressed();
    let f = step(&mut rt, &mut input);
    assert!(
        f.actions
            .iter()
            .any(|a| a.kind == UiActionKind::EditStarted)
    );
    input.pointer_moved(Vec2::new(350., 120.));
    step(&mut rt, &mut input);
    mutate(&mut rt, id, |s| {
        s.set_sizes(&[240., 360.]).unwrap();
    });
    rt.render(Vec2::new(600., 240.));
    assert!(rt.needs_frame());
    let f = step(&mut rt, &mut input);
    assert_eq!(
        f.actions
            .iter()
            .filter(|a| a.kind == UiActionKind::EditCancelled)
            .count(),
        1
    );
    assert!(!f.actions.iter().any(|a| a.kind == UiActionKind::Completed));
    rt.render(Vec2::new(600., 240.));
    assert!(!rt.needs_frame());
    input.primary_released();
    assert!(
        !step(&mut rt, &mut input)
            .actions
            .iter()
            .any(|a| a.kind == UiActionKind::Completed)
    );
}

#[test]
fn splitter_runtime_retired_nested_lease_flushes_before_hidden_and_never_replays() {
    let inner = make(2);
    let inner_id = inner.id;
    let mut outer = Splitter::new();
    outer
        .push_panel(SplitterPanel::new(inner).with_config(SplitterPanelConfig {
            collapsible: true,
            ..Default::default()
        }))
        .unwrap();
    outer
        .push_panel(SplitterPanel::new(Label::new("outer")))
        .unwrap();
    let (mut rt, mut input, outer_id) = runtime(outer);
    input.pointer_moved(Vec2::new(150., 120.));
    input.primary_pressed();
    let f = step(&mut rt, &mut input);
    assert!(
        f.actions
            .iter()
            .any(|a| a.source == inner_id && a.kind == UiActionKind::EditStarted)
    );
    mutate(&mut rt, inner_id, |s| {
        s.set_sizes(&[100., 200.]).unwrap();
    });
    mutate(&mut rt, outer_id, |s| {
        s.set_panel_collapsed(0, true).unwrap();
    });
    let f = step(&mut rt, &mut input);
    assert_eq!(
        f.actions
            .iter()
            .filter(|a| a.source == inner_id && a.kind == UiActionKind::EditCancelled)
            .count(),
        1
    );
    mutate(&mut rt, outer_id, |s| {
        s.set_panel_collapsed(0, false).unwrap();
    });
    let f = step(&mut rt, &mut input);
    assert!(!f.actions.iter().any(|a| a.source == inner_id));
    input.primary_released();
    assert!(
        !step(&mut rt, &mut input)
            .actions
            .iter()
            .any(|a| a.kind == UiActionKind::Completed)
    );
}

#[test]
fn splitter_explicit_style_survives_theme_and_stable_hover_is_paint_only() {
    let mut s = Splitter::with_style(SplitterStyle {
        bar_size: 4.,
        bar_color: Color32::from_rgb(1, 2, 3),
        ..Default::default()
    });
    s.push_panel(SplitterPanel::new(Label::new("a"))).unwrap();
    s.push_panel(SplitterPanel::new(Label::new("b"))).unwrap();
    s.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(600., 240.)));
    let style = *s.style();
    s.apply_theme(&Theme::light());
    assert_eq!(*s.style(), style);
    let p = Vec2::new(300., 90.);
    pointer(&mut s, PointerEventKind::Move, p, false);
    assert!(!s.layout_dirty);
    s.mark_clean();
    pointer(&mut s, PointerEventKind::Move, p + Vec2::new(0., 1.), false);
    assert_eq!(s.invalidation(), WidgetInvalidation::Clean);
}

#[test]
fn splitter_runtime_cancelled_keyboard_edit_ignores_auto_repeat() {
    let (mut rt, mut input, id) = runtime(make(2));
    rt.focus_widget(id);
    rt.update(Vec2::new(600., 240.));
    input.key_input(UiInputKey::ArrowRight, true, false);
    input.key_input(UiInputKey::ArrowRight, true, true);
    let held = step(&mut rt, &mut input);
    assert_eq!(
        held.actions
            .iter()
            .filter(|a| a.source == id && a.kind == UiActionKind::EditStarted)
            .count(),
        1
    );
    assert!(
        rt.scene()
            .with_widget(id, |w| w.as_any().downcast_ref::<Splitter>().unwrap().sizes()[0])
            .unwrap()
            > 300.
    );
    input.key_input(UiInputKey::Escape, true, false);
    let cancelled = step(&mut rt, &mut input);
    assert_eq!(
        cancelled
            .actions
            .iter()
            .filter(|a| a.source == id && a.kind == UiActionKind::EditCancelled)
            .count(),
        1
    );
    input.key_input(UiInputKey::Escape, false, false);
    input.key_input(UiInputKey::ArrowRight, true, true);
    input.key_input(UiInputKey::ArrowRight, false, false);
    let late = step(&mut rt, &mut input);
    assert!(!late.actions.iter().any(|a| a.source == id));
    let sizes = rt
        .scene()
        .with_widget(id, |w| {
            w.as_any()
                .downcast_ref::<Splitter>()
                .unwrap()
                .sizes()
                .to_vec()
        })
        .unwrap();
    near(&sizes, &[300., 300.]);
    input.key_input(UiInputKey::ArrowRight, true, false);
    input.key_input(UiInputKey::ArrowRight, false, false);
    let fresh = step(&mut rt, &mut input);
    assert_eq!(
        fresh
            .actions
            .iter()
            .filter(|a| a.source == id && a.kind == UiActionKind::EditConfirmed)
            .count(),
        1
    );
}
