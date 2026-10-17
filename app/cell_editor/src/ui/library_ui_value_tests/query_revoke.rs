//! Pending data-demand uses the real author commands, original VM and current
//! App revoke entry. Debug watch observes the cache without evaluating a query.
use super::*;
use ::blueprint::{DebugCommand, DebugPinState, DebugSnapshotLimits};
use cell_runtime::{DebugFrameLease, RunLimits, RunState};
use std::time::Duration;

fn drain_run(app: &mut CellEditor) {
    for _ in 0..256 {
        let mut shared = app.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().unwrap();
        if live.run.observe().tasks == 0 {
            return;
        }
        live.run.tick(Duration::ZERO, &mut live.host).unwrap();
    }
    panic!("real UI run did not drain its bounded demand");
}

fn pause_at_cached_read(app: &mut CellEditor, read: NodeId) {
    let mut shared = app.application_run_ui.shared.borrow_mut();
    let live = shared.as_mut().unwrap();
    let targets = live.run.session().debug_targets(128).unwrap();
    assert_eq!(
        targets.len(),
        1,
        "one actual UI event demand must be pending"
    );
    live.run
        .session_mut()
        .debug_pause(targets[0].task, 1)
        .unwrap();
    let site = live
        .run
        .session()
        .debug_pin_sites(targets[0].task.instance)
        .unwrap()
        .into_iter()
        .find(|site| site.source.node == Some(read) && !site.input)
        .unwrap();
    for _ in 0..128 {
        let lease = live.run.session().debug_selection().unwrap();
        if lease.core_pause_generation.is_some() {
            let frames = live
                .run
                .session()
                .debug_frames(&lease, DebugSnapshotLimits::default())
                .unwrap();
            for frame in frames.frames {
                let frame = DebugFrameLease {
                    task: lease.clone(),
                    frame: frame.frame,
                };
                let watch = live
                    .run
                    .session()
                    .debug_watch(&frame, &site.source, DebugSnapshotLimits::default())
                    .unwrap();
                if watch.state == DebugPinState::Cached {
                    assert_eq!(watch.value, Some(::blueprint::Value::Float(0.25)));
                    assert_eq!(live.run.observe().state, RunState::Paused);
                    assert!(live.run.observe().tasks > 0);
                    eprintln!(
                        "PENDING_REVOKE cached_read=0.25 actual_scope={:?}",
                        lease.scope
                    );
                    return;
                }
            }
            live.run
                .session_mut()
                .debug_control(&lease, DebugCommand::StepInto, &mut live.host)
                .unwrap();
        } else {
            live.run
                .session_mut()
                .debug_advance(&lease, &mut live.host)
                .unwrap();
        }
    }
    panic!("real bound query never became a cached pending dependency");
}

#[test]
fn real_ui_revoke_invalidates_same_pending_query_demand_before_resume() {
    let (_temporary, mut app, asset, sliders, read, _) = fixture_with_pending_sum(true);
    app.application_run_ui.test_run_limits = Some(RunLimits {
        frame_steps: 1,
        owner_slice_steps: 1,
        ..Default::default()
    });
    let before = ui_test::author(&app, asset);
    let session = app.project_controller.application_run_source().unwrap().0;
    let history = session.history_state().unwrap();
    let cursor = session.author_cursor().unwrap();
    ui_test::start_current_ui(&mut app);
    ui_test::perform(
        &mut app,
        "Slider",
        RuntimeUiAction::SetValue {
            value: RuntimeUiScalar::Number(0.25),
        },
    );
    pause_at_cached_read(&mut app, read);
    assert!(
        ui_test::print_texts(&app).is_empty(),
        "consumer Print has not committed"
    );
    let run = ui_test::identity(&app).0;
    let generation = app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .host
        .ui_value_snapshot(run, RunState::Paused)
        .unwrap()
        .generation;
    app.revoke_application_ui_value(run, generation).unwrap();
    app.application_run_ui
        .shared
        .borrow_mut()
        .as_mut()
        .unwrap()
        .run
        .resume()
        .unwrap();
    drain_run(&mut app);
    ui_test::frame(&mut app);
    let shared = app.application_run_ui.shared.borrow();
    let observation = shared.as_ref().unwrap().run.observe();
    let permission = observation
        .diagnostics
        .iter()
        .filter_map(|error| error.library_error.as_ref())
        .any(|error| error.kind == ::blueprint::LibraryCallErrorKind::Permission);
    eprintln!(
        "PENDING_REVOKE after_resume diagnostics={:?} prints={:?}",
        observation.diagnostics,
        ui_test::print_texts(&app)
    );
    assert!(
        permission,
        "pending demand must reauthorize after the actual App revoke: {observation:?}"
    );
    drop(shared);
    assert!(ui_test::print_texts(&app).is_empty());
    assert_eq!(values(&app, &sliders)[0], 0.25);
    assert_eq!(ui_test::author(&app, asset), before);
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(session.author_cursor().unwrap(), cursor);
    app.stop_application_run();
    ui_test::frame(&mut app);
    ui_test::start_current_ui(&mut app);
    let next = ui_test::identity(&app).0;
    assert_ne!(next, run);
    ui_test::perform(
        &mut app,
        "Slider",
        RuntimeUiAction::SetValue {
            value: RuntimeUiScalar::Number(0.25),
        },
    );
    drain_run(&mut app);
    ui_test::frame(&mut app);
    assert!(ui_test::print_texts(&app).contains(&"0.5".to_owned()));
    assert_eq!(ui_test::author(&app, asset), before);
}

#[test]
fn real_ui_revoke_keeps_committed_values_and_stale_generation_does_not_stop_run() {
    let (_temporary, mut app, asset, sliders) = fixture();
    let before = ui_test::author(&app, asset);
    let session = app.project_controller.application_run_source().unwrap().0;
    let history = session.history_state().unwrap();
    let cursor = session.author_cursor().unwrap();
    ui_test::start_current_ui(&mut app);
    ui_test::perform(
        &mut app,
        "Slider",
        RuntimeUiAction::SetValue {
            value: RuntimeUiScalar::Number(0.25),
        },
    );
    assert_eq!(ui_test::print_texts(&app), ["0.25"]);
    let run = ui_test::identity(&app).0;
    let generation = app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .host
        .ui_value_snapshot(run, RunState::Running)
        .unwrap()
        .generation;
    assert!(
        app.revoke_application_ui_value(run, generation + 1)
            .is_err()
    );
    {
        let shared = app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        let access = live.host.ui_value_snapshot(run, RunState::Running).unwrap();
        assert_eq!(access.generation, generation);
        assert!(access.enabled);
        assert_eq!(live.run.observe().state, RunState::Running);
    }
    ui_test::perform(&mut app, "Button", RuntimeUiAction::Activate);
    assert_eq!(ui_test::print_texts(&app), ["0.25", "0.75"]);
    assert_eq!(values(&app, &sliders)[0], 0.75);
    app.revoke_application_ui_value(run, generation).unwrap();
    // These Prints are accepted old data, not requests to reread the UI model.
    assert_eq!(ui_test::print_texts(&app), ["0.25", "0.75"]);
    ui_test::perform(&mut app, "Button", RuntimeUiAction::Activate);
    let shared = app.application_run_ui.shared.borrow();
    let live = shared.as_ref().unwrap();
    assert!(live.run.observe().diagnostics.iter().any(|error| {
        error
            .library_error
            .as_ref()
            .is_some_and(|error| error.kind == ::blueprint::LibraryCallErrorKind::Permission)
    }));
    drop(shared);
    assert_eq!(ui_test::print_texts(&app), ["0.25", "0.75"]);
    assert_eq!(values(&app, &sliders)[0], 0.75);
    assert_eq!(ui_test::author(&app, asset), before);
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(session.author_cursor().unwrap(), cursor);
    eprintln!(
        "COMMITTED_REVOKE prints_retained=2 stale_generation_kept_running=true author_unchanged=true"
    );
}
