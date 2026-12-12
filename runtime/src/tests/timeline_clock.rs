use super::*;

fn start_timeline(
    session: &mut RunSession,
    host: &mut NullHost,
    configure: impl FnOnce(&mut Graph),
) -> (TaskHandle, VariableId) {
    let mut ids = SequenceIdGenerator::new(79_320_000);
    let (mut program, count, _, entry) = counter(&mut ids);
    let code = Arc::make_mut(&mut program);
    let graph_id = code.entries[&entry].graph;
    let graph = Arc::make_mut(code.graphs.get_mut(&graph_id).unwrap());
    graph.add_node(Node::new(
        "timeline",
        NodeKind::Timeline(Arc::new(TimelineDefinition {
            length: 0.2,
            use_last_keyframe: false,
            tracks: vec![TimelineTrack {
                id: "midpoint".into(),
                name: "Midpoint".into(),
                kind: TimelineTrackKind::Event {
                    keys: vec![TimelineEventKey { time: 0.1 }],
                },
            }],
            ..Default::default()
        })),
    ));
    graph
        .connect_execution("begin", "then", "timeline")
        .unwrap();
    graph
        .connect_execution("timeline", "update", "set")
        .unwrap();
    configure(graph);
    let instance = instance(session, host, OwnerKind::Ui, program);
    let task = session.start(instance, entry, Default::default()).unwrap();
    // Playback begins when Play runs, even if the Run clock is already nonzero.
    session.tick(Duration::from_secs(1), host).unwrap();
    assert_eq!(session.variable(instance, count).unwrap(), Value::Int(1));
    (
        TaskHandle {
            instance,
            task,
            generation: 1,
        },
        count,
    )
}

#[test]
fn late_timeline_ticks_match_short_ticks_and_exclude_debug_pause() {
    for (input, frames) in [
        ("play_from_start", &[100][..]),
        ("play_from_start", &[25; 4]),
        ("play_from_start", &[10; 10]),
        ("reverse_from_end", &[50; 2]),
    ] {
        let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
        let mut host = NullHost;
        let (task, count) = start_timeline(&mut session, &mut host, |graph| {
            graph
                .connect_execution_pin("begin", "then", "timeline", input)
                .unwrap();
            for pin in ["midpoint", "finished"] {
                graph.connect_execution("timeline", pin, "set").unwrap();
            }
        });
        let lease = session.debug_pause(task, 42).unwrap();
        session.tick(Duration::from_secs(5), &mut host).unwrap();
        assert!(matches!(
            session.debug_wait(&lease).unwrap().unwrap().kind,
            DebugWaitKind::Delay { remaining } if remaining == Duration::from_secs_f64(1.0 / 60.0)
        ));
        session
            .debug_control(&lease, DebugCommand::Continue, &mut host)
            .unwrap();
        for &ms in frames {
            session.tick(Duration::from_millis(ms), &mut host).unwrap();
        }
        assert_eq!(session.observe().active_time, Duration::from_millis(1100));
        // Initial update, six samples and the exact 100 ms event.
        assert_eq!(
            session.variable(task.instance, count).unwrap(),
            Value::Int(8)
        );
        session.tick(Duration::from_millis(100), &mut host).unwrap();
        // Another six samples and exactly one Finished.
        assert_eq!(
            session.variable(task.instance, count).unwrap(),
            Value::Int(15)
        );
        assert_eq!(session.observe().tasks, 0);
        assert!(session.observe().diagnostics.is_empty());
    }
}

#[test]
fn late_delay_wakes_timeline_but_new_delay_runs_its_full_duration_before_stop() {
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let mut host = NullHost;
    let (task, count) = start_timeline(&mut session, &mut host, |graph| {
        graph.add_node(Node::new(
            "seq",
            NodeKind::FlowControl(FlowControl::Sequence {
                outputs: vec!["out_0".into(), "out_1".into()],
            }),
        ));
        graph.connect_execution("begin", "then", "seq").unwrap();
        graph.connect_execution("seq", "out_0", "timeline").unwrap();
        for (name, seconds) in [("first", 0.007), ("next", 0.02)] {
            let input = format!("{name}_duration");
            graph.add_node(Node::new(
                &input,
                NodeKind::Const {
                    value: Value::Float(seconds),
                },
            ));
            graph.add_node(Node::new(name, NodeKind::Delay));
            graph.connect(&input, "out", name, "duration").unwrap();
        }
        graph.connect_execution("seq", "out_1", "first").unwrap();
        graph
            .connect_execution("first", "completed", "next")
            .unwrap();
        graph
            .connect_execution_pin("next", "completed", "timeline", "stop")
            .unwrap();
    });

    // The 7 ms timer wakes at 40 ms. The next Delay starts now and stops at 60 ms.
    for (elapsed_ms, samples, waiting) in [(40, 3, 1), (19, 4, 1), (1, 4, 0), (100, 4, 0)] {
        session
            .tick(Duration::from_millis(elapsed_ms), &mut host)
            .unwrap();
        assert_eq!(
            session.variable(task.instance, count).unwrap(),
            Value::Int(samples)
        );
        assert_eq!(session.observe().waiting, waiting);
        assert!(session.observe().diagnostics.is_empty());
    }
    assert_eq!(session.observe().tasks, 0);
}
