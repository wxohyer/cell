//! Guards against inferring an idle clock from empty visual/VM queues.
//! These are current-contract regressions, not an idle scheduler implementation.
use super::*;

#[test]
fn static_ui_without_behaviors_still_exposes_an_advancing_active_clock() {
    let mut host = NullHost;
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let ui = session.create_owner(OwnerKind::Ui, None).unwrap();
    session.mount_owner(ui, &mut host).unwrap();
    assert!(session.instances.is_empty());
    assert!(session.scheduler.tasks.is_empty());
    assert!(session.scheduler.timers.is_empty());
    assert!(session.events.events.is_empty());

    session.tick(Duration::from_millis(16), &mut host).unwrap();
    let status = session.observe();
    assert_eq!(status.state, RunState::Running);
    assert_eq!(status.tasks, 0);
    assert_eq!(status.ready_items, 0);
    assert_eq!(status.queued_events, 0);
    assert_eq!(status.waiting, 0);
    assert_eq!(status.active_time, Duration::from_millis(16));

    // A status/automation reader can distinguish a regular tick from a
    // zero-delta service turn even though there is no authored behavior.
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(session.observe().active_time, status.active_time);
    session.tick(Duration::from_millis(17), &mut host).unwrap();
    assert_eq!(session.observe().active_time, Duration::from_millis(33));
}

#[test]
fn status_reads_and_zero_delta_do_not_advance_or_rearm_the_original_delay() {
    let mut ids = SequenceIdGenerator::new(79_310_000);
    let (program, variable, entry) = delay_program(&mut ids);
    let mut host = NullHost;
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let owner = instance(&mut session, &mut host, OwnerKind::Ui, program);
    session.start(owner, entry, Default::default()).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    let timers = session
        .scheduler
        .timers
        .iter()
        .map(|(key, task)| (*key, *task))
        .collect::<Vec<_>>();
    assert_eq!(timers.len(), 1);
    assert_eq!(timers[0].0.0, Duration::from_secs(1));
    for _ in 0..4 {
        let status = session.observe();
        assert_eq!(status.active_time, Duration::ZERO);
        assert_eq!(status.ready_items, 0);
        assert_eq!(status.waiting, 1);
        session.tick(Duration::ZERO, &mut host).unwrap();
    }
    assert_eq!(
        session
            .scheduler
            .timers
            .iter()
            .map(|(key, task)| (*key, *task))
            .collect::<Vec<_>>(),
        timers
    );
    assert_eq!(session.variable(owner, variable).unwrap(), Value::Int(0));

    session.pause().unwrap();
    session.tick(Duration::from_secs(5), &mut host).unwrap();
    assert_eq!(session.observe().active_time, Duration::ZERO);
    assert_eq!(
        session
            .scheduler
            .timers
            .iter()
            .map(|(key, task)| (*key, *task))
            .collect::<Vec<_>>(),
        timers
    );
    session.resume().unwrap();
    session.tick(Duration::from_millis(250), &mut host).unwrap();
    assert_eq!(session.observe().active_time, Duration::from_millis(250));
    assert_eq!(session.variable(owner, variable).unwrap(), Value::Int(0));
    assert_eq!(
        session
            .scheduler
            .timers
            .iter()
            .map(|(key, task)| (*key, *task))
            .collect::<Vec<_>>(),
        timers
    );
    session.tick(Duration::from_millis(750), &mut host).unwrap();
    assert_eq!(session.observe().active_time, Duration::from_secs(1));
    assert_eq!(session.variable(owner, variable).unwrap(), Value::Int(1));
    assert!(session.scheduler.timers.is_empty());
}

#[test]
fn empty_event_and_delay_queues_do_not_hide_a_budget_sliced_active_flow() {
    let mut ids = SequenceIdGenerator::new(79_320_000);
    let (program, variable, _, entry) = counter(&mut ids);
    let mut host = NullHost;
    let mut session = RunSession::new(
        RunLimits {
            frame_steps: 1,
            owner_slice_steps: 1,
            ..Default::default()
        },
        Default::default(),
    )
    .unwrap();
    let owner = instance(&mut session, &mut host, OwnerKind::Ui, program);
    session.start(owner, entry, Default::default()).unwrap();
    let report = session.tick(Duration::ZERO, &mut host).unwrap();
    assert!(report.yielded > 0);
    assert!(session.events.events.is_empty());
    assert!(session.scheduler.timers.is_empty());
    assert!(!session.scheduler.active.is_empty());
    let status = session.observe();
    assert_eq!(
        status.ready_items, 0,
        "the active task no longer occupies the ready FIFO"
    );
    assert!(status.tasks > 0);
    assert_eq!(status.queued_events, 0);
    assert_eq!(session.variable(owner, variable).unwrap(), Value::Int(0));

    drain(&mut session, &mut host);
    assert_eq!(session.variable(owner, variable).unwrap(), Value::Int(1));
    assert_eq!(session.observe().tasks, 0);
    assert_eq!(session.observe().active_time, Duration::ZERO);
}
