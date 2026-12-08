//! Real composed UI arbitration: one global batch, canonical Input only.
use super::*;
use crate::ApplicationRun;
use eui::{SemanticsAction, SemanticsActionRequest};

fn focus_input(
    host: &mut RuntimeUiHost,
    run: &mut ApplicationRun<PreparedRunInput>,
    node: UiNodeId,
    collector: &mut input::UiInputCollector,
) {
    let owner = run.root_owner();
    host.focus_leaf(owner, Some(host.main_target(owner).unwrap()))
        .unwrap();
    host.driver_mut(owner).unwrap().focus(node).unwrap();
    collector.focus_gained();
    host.update_input_frame(
        run.session_mut(),
        owner,
        Vec2::new(480., 160.),
        &collector.next_frame_with_delta(None, 0.),
    )
    .unwrap();
}
fn bounds() -> math::Rect {
    math::Rect::from_min_max(Vec2::ZERO, Vec2::new(480., 160.))
}

#[test]
fn one_global_observer_visits_each_index_with_multiple_regions_or_no_ui() {
    let (mut host, mut run, _) = super::gate_tests::fixture();
    let a = run.root_owner();
    let app = run.application_owner();
    let source = host.input.frozen.assets[&host.input.frozen.root]
        .source
        .unwrap();
    let b = host
        .prepare_instance(run.session_mut(), app, source, Default::default())
        .unwrap();
    host.mount_prepared(run.session_mut(), b, "right").unwrap();
    host.arrange(b, Vec2::new(480., 160.)).unwrap();
    let mut collector = input::UiInputCollector::default();
    collector.focus_gained();
    collector.pointer_moved(Vec2::new(620., 60.));
    collector.primary_pressed();
    collector.primary_released();
    let input = collector.next_frame_with_delta(None, 0.125);
    let mut indexes = Vec::new();
    let batch = host
        .update_input_frame_in_regions(
            run.session_mut(),
            &[
                (a, bounds(), true),
                (
                    b,
                    math::Rect::from_min_max(Vec2::new(600., 0.), Vec2::new(1080., 160.)),
                    false,
                ),
            ],
            &input,
            |step| {
                indexes.push((step.index, step.event.is_some()));
                RuntimeUiInputDisposition::default()
            },
        )
        .unwrap();
    assert_eq!(
        indexes,
        (0..input.events().len())
            .map(|i| (i, true))
            .chain([(input.events().len(), false)])
            .collect::<Vec<_>>()
    );
    assert_eq!(
        batch
            .frames
            .iter()
            .map(|(owner, _)| *owner)
            .collect::<Vec<_>>(),
        vec![a, b]
    );
    assert_eq!(batch.focused, Some(b));
    indexes.clear();
    let empty = host
        .update_input_frame_in_regions(run.session_mut(), &[], &input, |step| {
            indexes.push((step.index, step.event.is_some()));
            RuntimeUiInputDisposition::default()
        })
        .unwrap();
    assert!(empty.frames.is_empty());
    assert_eq!(indexes.len(), input.events().len() + 1);
    assert_eq!(indexes.last(), Some(&(input.events().len(), false)));
    run.stop(&mut host);
}

#[test]
fn ax_focus_precedes_same_index_camera_keyboard_arbitration_and_ime_commit() {
    let (mut host, mut run, node) = super::gate_tests::fixture();
    let owner = run.root_owner();
    let mut collector = input::UiInputCollector::default();
    collector.focus_gained();
    host.update_input_frame(
        run.session_mut(),
        owner,
        Vec2::new(480., 160.),
        &collector.next_frame_with_delta(None, 0.),
    )
    .unwrap();
    host.blur_owner(owner).unwrap();
    host.queue_accessibility_action_after_input(
        SemanticsActionRequest {
            target: host.driver(owner).unwrap().widget_for(node).unwrap(),
            action: SemanticsAction::SetValue("AX".into()),
        },
        0,
    )
    .unwrap();
    collector.key_input(input::UiInputKey::Character("w".into()), true, false);
    collector.command(input::UiInputCommand::SelectAll);
    collector.preedit_text("拼音", Some((0, 6)));
    collector.preedit_text("", None);
    collector.insert_text("中文");
    let input = collector.next_frame_with_delta(None, 0.125);
    let mut key_blocked = None;
    host.update_input_frame_in_regions(
        run.session_mut(),
        &[(owner, bounds(), false)],
        &input,
        |step| {
            if step
                .events
                .iter()
                .any(|e| matches!(e, UiEventKind::KeyState { .. }))
            {
                key_blocked = Some(step.ui_keyboard_blocked);
            }
            RuntimeUiInputDisposition::default()
        },
    )
    .unwrap();
    assert_eq!(
        key_blocked,
        Some(true),
        "AX must focus the actual TextInput before camera sees W"
    );
    assert_eq!(host.driver(owner).unwrap().get_text(node).unwrap(), "中文");
    assert_eq!(host.canonical_focused_region, Some(owner));
    run.stop(&mut host);
}

#[test]
fn consumed_camera_drag_blurs_ime_and_never_replays_final_pointer_idle() {
    use crate::scene::camera_input::CameraInputAdapter;
    use cell_3d::camera_controller::CameraControllerKind;
    use math::camera_navigation::NavigationIntent;
    let (mut host, mut run, node) = super::gate_tests::fixture();
    let owner = run.root_owner();
    let mut collector = input::UiInputCollector::default();
    focus_input(&mut host, &mut run, node, &mut collector);
    collector.preedit_text("拼音", Some((0, 6)));
    host.update_input_frame(
        run.session_mut(),
        owner,
        Vec2::new(480., 160.),
        &collector.next_frame_with_delta(None, 0.),
    )
    .unwrap();
    assert!(host.composition_lease(owner).unwrap().is_some());
    // Start behind the UI, then finish over its real text editor. Capture must
    // keep the final release out of UI even though the pointer now hits it.
    collector.pointer_moved(Vec2::new(600., 70.));
    collector.primary_pressed();
    collector.pointer_moved(Vec2::new(80., 70.));
    collector.primary_released();
    let input = collector.next_frame_with_delta(None, 0.125);
    let mut camera = CameraInputAdapter::default();
    let mut intents = Vec::new();
    let viewport = math::Rect::from_min_max(Vec2::ZERO, Vec2::new(960., 600.));
    let result = host
        .update_input_frame_in_regions(
            run.session_mut(),
            &[(owner, bounds(), true)],
            &input,
            |step| {
                let mut consumed = false;
                let mut blur = false;
                for event in step.events {
                    let was = camera.capturing();
                    let (taken, next) = camera.event(
                        event,
                        CameraControllerKind::Orbit,
                        viewport,
                        step.window_focused,
                        step.ui_pointer_blocked || step.ui_pointer_captured,
                    );
                    consumed |= taken;
                    blur |= !was && camera.capturing();
                    intents.extend(next);
                }
                RuntimeUiInputDisposition {
                    consumed,
                    blur_ui: blur,
                    suppress_pointer_idle: camera.capturing(),
                }
            },
        )
        .unwrap();
    assert_eq!(result.focused, None);
    assert!(!camera.capturing());
    assert!(
        intents
            .iter()
            .any(|i| matches!(i, NavigationIntent::GestureBegin))
    );
    assert!(
        intents
            .iter()
            .any(|i| matches!(i,NavigationIntent::Orbit {delta} if *delta==[-520.,0.]))
    );
    assert!(matches!(intents.last(), Some(NavigationIntent::GestureEnd)));
    assert!(host.composition_lease(owner).unwrap().is_none());
    assert!(!host.driver(owner).unwrap().scene().is_window_focused());
    assert!(
        host.last_pointers.is_empty(),
        "camera release/terminal idle cannot restore stale UI pointer state"
    );
    assert_eq!(host.driver(owner).unwrap().get_text(node).unwrap(), "seed");
    run.stop(&mut host);
}

#[test]
fn observer_release_preserves_its_last_global_position() {
    use super::input_frame::observer_events;
    let raw = input::UiInputEvent {
        key_binding: None,
        pointer_binding_consumed: false,
        kind: input::UiInputEventKind::PointerButton {
            button: input::UiPointerButton::Primary,
            pressed: false,
        },
        pointer_position: Some(Vec2::new(73., 91.)),
        pointer_down: false,
        secondary_pointer_down: false,
        modifiers: Default::default(),
    };
    assert!(
        matches!(&observer_events(Some(&raw))[..],[UiEventKind::Pointer(event)] if event.kind==eui::PointerEventKind::Up && event.position==Vec2::new(73.,91.))
    );
    let missing = input::UiInputEvent {
        pointer_position: None,
        ..raw
    };
    assert!(
        matches!(&observer_events(Some(&missing))[..], [UiEventKind::Pointer(event)] if event.kind == eui::PointerEventKind::Cancel)
    );
}

#[test]
fn overlapping_live_regions_reject_before_ax_input_or_delta_but_shared_edge_routes_once() {
    let (mut host, mut run, node) = super::gate_tests::fixture();
    let a = run.root_owner();
    let app = run.application_owner();
    let source = host.input.frozen.assets[&host.input.frozen.root]
        .source
        .unwrap();
    let b = host
        .prepare_instance(run.session_mut(), app, source, Default::default())
        .unwrap();
    host.mount_prepared(run.session_mut(), b, "right").unwrap();
    host.arrange(b, Vec2::new(480., 160.)).unwrap();
    let mut collector = input::UiInputCollector::default();
    focus_input(&mut host, &mut run, node, &mut collector);
    collector.preedit_text("拼音", Some((0, 6)));
    host.update_input_frame(
        run.session_mut(),
        a,
        Vec2::new(480., 160.),
        &collector.next_frame_with_delta(None, 0.),
    )
    .unwrap();
    host.queue_accessibility_action_after_input(
        SemanticsActionRequest {
            target: host.driver(a).unwrap().widget_for(node).unwrap(),
            action: SemanticsAction::SetValue("AX".into()),
        },
        0,
    )
    .unwrap();
    // The left edge of B is exactly the excluded right edge of A. A later
    // valid batch must deliver this pointer and text to B only.
    let widget = host.driver(b).unwrap().widget_for(node).unwrap();
    let y = host
        .driver(b)
        .unwrap()
        .scene()
        .with_widget(widget, |widget| {
            (widget.bounds().min.y + widget.bounds().max.y) * 0.5
        })
        .unwrap();
    collector.pointer_moved(Vec2::new(480., y));
    collector.primary_pressed();
    collector.primary_released();
    collector.command(input::UiInputCommand::SelectAll);
    collector.insert_text("right");
    let input = collector.next_frame_with_delta(None, 0.75);
    let leases = [host.input_lease(a).unwrap(), host.input_lease(b).unwrap()];
    let composition = host.composition_lease(a).unwrap();
    let paint = [
        host.driver(a).unwrap().paint_revision(),
        host.driver(b).unwrap().paint_revision(),
    ];
    let meshes = [
        host.driver(a).unwrap().cached_mesh(),
        host.driver(b).unwrap().cached_mesh(),
    ];
    let before = run.observe();
    let mut observed = 0;
    let result = host.update_input_frame_in_regions(
        run.session_mut(),
        &[
            (a, bounds(), true),
            (
                b,
                math::Rect::from_min_max(Vec2::new(240., 0.), Vec2::new(720., 160.)),
                false,
            ),
        ],
        &input,
        |_| {
            observed += 1;
            RuntimeUiInputDisposition::default()
        },
    );
    assert_eq!(result.err(), Some(RuntimeUiHostError::InvalidValue));
    assert_eq!(observed, 0);
    assert_eq!(host.canonical_accessibility_actions.len(), 1);
    assert_eq!(host.composition_lease(a).unwrap(), composition);
    for (index, owner) in [a, b].into_iter().enumerate() {
        assert_eq!(host.driver(owner).unwrap().get_text(node).unwrap(), "seed");
        assert_eq!(host.input_lease(owner).unwrap(), leases[index]);
        assert_eq!(host.driver(owner).unwrap().paint_revision(), paint[index]);
        assert!(Arc::ptr_eq(
            &host.driver(owner).unwrap().cached_mesh(),
            &meshes[index]
        ));
    }
    assert_eq!(run.observe().queued_events, before.queued_events);
    assert_eq!(run.observe().active_time, before.active_time);
    let batch = host
        .update_input_frame_in_regions(
            run.session_mut(),
            &[
                (a, bounds(), true),
                (
                    b,
                    math::Rect::from_min_max(Vec2::new(480., 0.), Vec2::new(960., 160.)),
                    false,
                ),
            ],
            &input,
            |_| {
                observed += 1;
                RuntimeUiInputDisposition::default()
            },
        )
        .unwrap();
    assert_eq!(observed, input.events().len() + 1);
    assert_eq!(batch.focused, Some(b));
    assert_eq!(host.driver(a).unwrap().get_text(node).unwrap(), "AX");
    assert_eq!(host.driver(b).unwrap().get_text(node).unwrap(), "right");
    assert!(host.canonical_accessibility_actions.is_empty());
    let right = &batch
        .frames
        .iter()
        .find(|(owner, _)| *owner == b)
        .unwrap()
        .1;
    assert_eq!(
        right
            .events
            .iter()
            .filter(|event| event.source == node && event.kind == RuntimeUiEventKind::ValueChanged)
            .count(),
        1
    );
    run.stop(&mut host);
}

#[test]
fn inactive_os_focus_observation_cannot_dispatch_or_reactivate_ui_on_resume() {
    let (mut host, mut run, node) = super::gate_tests::fixture();
    let owner = run.root_owner();
    let mut collector = input::UiInputCollector::default();
    focus_input(&mut host, &mut run, node, &mut collector);
    assert_eq!(
        host.observe_inactive_window_focus(&input::UiInputFrame::default()),
        Err(RuntimeUiHostError::NotReady)
    );
    run.pause().unwrap();
    host.synchronize_gate(run.observe().state).unwrap();
    collector.focus_lost();
    collector.command(input::UiInputCommand::SelectAll);
    collector.insert_text("inactive input");
    let queued = run.observe().queued_events;
    let clock = run.observe().active_time;
    host.observe_inactive_window_focus(&collector.next_frame_with_delta(None, 0.75))
        .unwrap();
    assert!(!host.canonical_window_focused);
    assert!(!host.driver(owner).unwrap().scene().is_window_focused());
    assert_eq!(host.driver(owner).unwrap().get_text(node).unwrap(), "seed");
    assert_eq!(run.observe().queued_events, queued);
    assert_eq!(run.observe().active_time, clock);
    run.resume().unwrap();
    host.synchronize_gate(run.observe().state).unwrap();
    let target = host.driver(owner).unwrap().widget_for(node).unwrap();
    host.queue_accessibility_action_after_input(
        SemanticsActionRequest {
            target,
            action: SemanticsAction::SetValue("unfocused AX".into()),
        },
        0,
    )
    .unwrap();
    host.update_input_frame_in_regions(
        run.session_mut(),
        &[(owner, bounds(), true)],
        &collector.next_frame_with_delta(None, 0.),
        |_| RuntimeUiInputDisposition::default(),
    )
    .unwrap();
    assert_eq!(host.driver(owner).unwrap().get_text(node).unwrap(), "seed");
    assert!(!host.canonical_window_focused);
    collector.focus_gained();
    host.update_input_frame_in_regions(
        run.session_mut(),
        &[(owner, bounds(), true)],
        &collector.next_frame_with_delta(None, 0.),
        |_| RuntimeUiInputDisposition::default(),
    )
    .unwrap();
    assert!(host.canonical_window_focused);
    host.queue_accessibility_action_after_input(
        SemanticsActionRequest {
            target,
            action: SemanticsAction::SetValue("focused AX".into()),
        },
        0,
    )
    .unwrap();
    host.update_input_frame_in_regions(
        run.session_mut(),
        &[(owner, bounds(), true)],
        &collector.next_frame_with_delta(None, 0.),
        |_| RuntimeUiInputDisposition::default(),
    )
    .unwrap();
    assert_eq!(
        host.driver(owner).unwrap().get_text(node).unwrap(),
        "focused AX"
    );
    run.stop(&mut host);
}

#[test]
fn running_display_suspension_observes_real_blur_retires_old_input_and_true_does_not_replay() {
    let (mut host, mut run, node) = super::gate_tests::fixture();
    let owner = run.root_owner();
    let mut collector = input::UiInputCollector::default();
    focus_input(&mut host, &mut run, node, &mut collector);
    let target = host.driver(owner).unwrap().widget_for(node).unwrap();
    let point = host
        .driver(owner)
        .unwrap()
        .scene()
        .with_widget(target, |widget| {
            let bounds = widget.bounds();
            (bounds.min + bounds.max) * 0.5
        })
        .unwrap();
    collector.pointer_moved(point);
    collector.primary_pressed();
    host.update_input_frame(
        run.session_mut(),
        owner,
        Vec2::new(480., 160.),
        &collector.next_frame_with_delta(None, 0.),
    )
    .unwrap();
    assert!(
        !host.input_captures().is_empty(),
        "real pointer down owns a held input lease"
    );
    collector.command(input::UiInputCommand::Paste);
    let batch = host
        .update_input_frame(
            run.session_mut(),
            owner,
            Vec2::new(480., 160.),
            &collector.next_frame_with_delta(None, 0.),
        )
        .unwrap();
    // Keep one AX and one real clipboard reply pending at the display boundary.
    host.queue_accessibility_action_after_input(
        SemanticsActionRequest {
            target,
            action: SemanticsAction::SetValue("must not replay".into()),
        },
        0,
    )
    .unwrap();
    let paste = batch
        .frame
        .clipboard_requests
        .iter()
        .find(|request| request.operation == eui::ClipboardOperation::Paste)
        .unwrap()
        .clone();
    host.complete_clipboard(paste.completion(Ok(Some("stale paste".into()))))
        .unwrap();
    let before = host.input_lease(owner).unwrap();
    let text = host.driver(owner).unwrap().get_text(node).unwrap();
    let state = run.observe().state;
    let queued = run.observe().queued_events;
    let clock = run.observe().active_time;
    assert_eq!(state, RunState::Running);
    assert_eq!(host.canonical_accessibility_actions.len(), 1);
    assert_eq!(host.canonical_clipboard_completions.len(), 1);
    host.observe_display_suspended_window_focus(false).unwrap();
    assert!(!host.canonical_window_focused);
    assert!(!host.driver(owner).unwrap().scene().is_window_focused());
    assert_ne!(host.input_lease(owner).unwrap(), before);
    assert!(host.canonical_accessibility_actions.is_empty());
    assert!(host.canonical_clipboard_completions.is_empty());
    assert!(host.input_captures().is_empty());
    assert!(host.last_pointers.is_empty());
    assert!(host.take_focus_intents().is_empty());
    let retired = host.input_lease(owner).unwrap();
    host.observe_display_suspended_window_focus(true).unwrap();
    assert!(host.canonical_window_focused);
    assert!(
        !host.driver(owner).unwrap().scene().is_window_focused(),
        "activation observation grants no content focus"
    );
    assert_eq!(
        host.input_lease(owner).unwrap(),
        retired,
        "true observation cannot mint an input lease"
    );
    assert_eq!(host.driver(owner).unwrap().get_text(node).unwrap(), text);
    assert_eq!(run.observe().state, state);
    assert_eq!(run.observe().queued_events, queued);
    assert_eq!(run.observe().active_time, clock);
    assert_eq!(host.current_input_gate(), RuntimeInputGate::Running);
    assert_eq!(
        host.observe_inactive_window_focus(&input::UiInputFrame::default()),
        Err(RuntimeUiHostError::NotReady)
    );
    // Observing real OS activation does not restore the retired content-focus
    // qualification required by the legacy focused-owner input entry point.
    assert!(matches!(
        host.update_input_frame(
            run.session_mut(),
            owner,
            Vec2::new(480., 160.),
            &collector.next_frame_with_delta(None, 0.),
        ),
        Err(RuntimeUiHostError::InvalidHandle)
    ));
    assert!(host.canonical_accessibility_actions.is_empty());
    assert!(host.canonical_clipboard_completions.is_empty());
    assert_eq!(
        host.driver(owner).unwrap().get_text(node).unwrap(),
        text,
        "old AX/paste were not replayed"
    );
    run.stop(&mut host);
}
