#![cfg(all(feature = "native-wasm-runtime", not(target_arch = "wasm32")))]
use blueprint::*;
use blueprint_definition::{EventId, VariableId};
use cell_blueprint_function::node_v2::{FrameValue as F, NodeCallOutcome};
use cell_blueprint_function_wasm::unified_v2::ValidatedNodeV2Module;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_player::functions::{
    FunctionExecutionGrant, PreparedNodeV2Libraries, UnifiedNodeV2Host, unified_v2::ObjectRoutes,
};
use cell_runtime::{NullHost, OwnerKind, RunSession};
use std::{sync::Arc, time::Duration};

struct Fixture {
    program: Arc<CompiledProgram>,
    start: EntryKey,
    routes: ObjectRoutes,
    cycles: VariableId,
    angle: VariableId,
    failure: VariableId,
    advance: EventId,
    read: EventId,
}
fn fixture() -> Fixture {
    let mut ids = SequenceIdGenerator::new(32400);
    let mut p = CompiledProgram::new(SourceOwner {
        project: ids.generate::<OwnerId>().into_raw(),
        resource: ids.generate::<OwnerId>().into_raw(),
        definition: ids.generate(),
    });
    let cycles = ids.generate();
    p.variables.insert(cycles, (ValueType::Int, Value::Int(0)));
    let advance = ids.generate();
    let read = ids.generate();
    let completed = ids.generate();
    let delta = EntryPort {
        id: ids.generate(),
        name: "delta".into(),
        ty: ValueType::Float,
    };
    let snapshot = vec![
        EntryPort {
            id: ids.generate(),
            name: "cycles".into(),
            ty: ValueType::Int,
        },
        EntryPort {
            id: ids.generate(),
            name: "angle".into(),
            ty: ValueType::Float,
        },
    ];
    p.event_schemas.insert(advance, vec![delta.clone()]);
    p.event_schemas.insert(read, vec![]);

    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "step",
        NodeKind::Const {
            value: Value::Float(20.),
        },
    ));
    graph.add_node(Node::new(
        "advance",
        NodeKind::EmitEvent {
            event: advance,
            inputs: [(delta.id.to_string(), ValueType::Float)].into(),
        },
    ));
    graph
        .connect("step", "out", "advance", &delta.id.to_string())
        .unwrap();
    graph.connect_execution("begin", "then", "advance").unwrap();
    let start = EntryKey::Task(ids.generate());
    let graph_id = ids.generate();
    p.graphs.insert(graph_id, Arc::new(graph));
    p.entries.insert(
        start,
        CompiledEntry {
            graph: graph_id,
            node: "begin".into(),
            inputs: vec![],
            outputs: vec![],
        },
    );
    let reply = ids.generate();
    let failed = ids.generate();
    let angle = ids.generate();
    let failure = ids.generate();
    p.variables
        .insert(angle, (ValueType::Float, Value::Float(0.)));
    p.variables
        .insert(failure, (ValueType::Str, Value::Str(String::new())));
    let result = vec![EntryPort {
        id: ids.generate(),
        name: "result".into(),
        ty: ValueType::Float,
    }];
    let code = vec![EntryPort {
        id: ids.generate(),
        name: "code".into(),
        ty: ValueType::Str,
    }];
    for (event, inputs, variable, host_event) in [
        (completed, snapshot, cycles, "cycle_completed"),
        (reply, result, angle, "angle_result"),
        (failed, code, failure, "failed"),
    ] {
        p.event_schemas.insert(event, inputs.clone());
        let mut handler = Graph::new();
        handler.add_node(Node::new("begin", NodeKind::BeginPlay));
        handler.add_node(Node::new(
            "count",
            NodeKind::Input {
                name: inputs[0].id.to_string(),
                ty: inputs[0].ty.clone(),
            },
        ));
        handler.add_node(Node::new(
            "record",
            NodeKind::SetVariable {
                variable,
                ty: inputs[0].ty.clone(),
            },
        ));
        handler.connect("count", "out", "record", "value").unwrap();
        handler
            .connect_execution("begin", "then", "record")
            .unwrap();
        let entry = EntryKey::Task(ids.generate());
        let graph_id = ids.generate();
        p.graphs.insert(graph_id, Arc::new(handler));
        p.entries.insert(
            entry,
            CompiledEntry {
                graph: graph_id,
                node: "begin".into(),
                inputs,
                outputs: vec![],
            },
        );
        p.handlers.push(CompiledHandler {
            event,
            entry,
            order: 0,
            host_event: host_event.into(),
            target: None,
        });
    }
    let routes = ObjectRoutes {
        calls: [(advance, "advance".into()), (read, "read_angle".into())].into(),
        notifications: [("cycle_completed".into(), completed)].into(),
        replies: [("read_angle".into(), reply)].into(),
        failures: [("advance".into(), failed)].into(),
    };
    Fixture {
        program: Arc::new(p),
        start,
        routes,
        cycles,
        angle,
        failure,
        advance,
        read,
    }
}

#[test]
#[ignore = "requires both Wasm artifacts built with examples/blueprint/object/build.py"]
fn blueprint_emit_calls_rust_and_c_and_delivers_exact_snapshot() {
    let root = std::path::PathBuf::from(std::env::var_os("CELL_OBJECT_GUESTS").unwrap());
    let mut libraries = PreparedNodeV2Libraries::default();
    let mut digests = vec![];
    for lang in ["rust", "c"] {
        let bytes = std::fs::read(root.join(format!("{lang}.sealed.wasm"))).unwrap();
        let module = ValidatedNodeV2Module::validate(bytes.into()).unwrap();
        digests.push(module.digest().to_owned());
        libraries.register_module(Arc::new(module)).unwrap();
    }
    assert_ne!(digests[0], digests[1]);
    assert_eq!(
        libraries.object_api(&digests[0]),
        libraries.object_api(&digests[1])
    );
    for digest in digests {
        assert!(libraries.lookup(&digest, "advance").is_none());
        let grant = FunctionExecutionGrant::approved();
        let host = UnifiedNodeV2Host::new(libraries.clone(), grant.clone()).unwrap();
        let mut run = RunSession::new(Default::default(), Default::default()).unwrap();
        let owner = run.create_owner(OwnerKind::Ui, None).unwrap();
        let f = fixture();
        let a = run
            .register_instance(owner, f.program.clone(), Default::default(), &NullHost)
            .unwrap();
        let b = run
            .register_instance(owner, f.program.clone(), Default::default(), &NullHost)
            .unwrap();
        run.mount_owner(owner, &mut NullHost).unwrap();
        let initial = [F::Float(710.), F::Int(9007199254740993)];
        let mut first = host
            .create_object(&mut run, a, &digest, &initial, f.routes)
            .unwrap();
        let mut second = host
            .create_object(&mut run, b, &digest, &initial, fixture().routes)
            .unwrap();
        for (angle, events) in [(10., 1), (30., 0)] {
            run.start(a, f.start, Default::default()).unwrap();
            for _ in 0..2 {
                assert_eq!(run.tick(Duration::ZERO, &mut NullHost).unwrap().faults, 0);
            }
            assert_eq!(
                first.service_one(&mut run).unwrap(),
                Some(NodeCallOutcome::Ok(vec![]))
            );
            assert_eq!(first.property(&run, "angle").unwrap(), Value::Float(angle));
            assert_eq!(
                run.tick(Duration::ZERO, &mut NullHost)
                    .unwrap()
                    .dispatched_events,
                events
            );
            assert_eq!(
                run.variable(a, f.cycles).unwrap(),
                Value::Int(9007199254740994)
            );
            assert_eq!(run.variable(b, f.cycles).unwrap(), Value::Int(0));
            assert_eq!(second.service_one(&mut run).unwrap(), None);
            assert_eq!(second.property(&run, "angle").unwrap(), Value::Float(710.));
        }
        run.emit(a, f.read, Default::default()).unwrap();
        let delta = f.program.event_schemas[&f.advance][0].id;
        run.emit(a, f.advance, [(delta, Value::Float(-1.))].into())
            .unwrap();
        run.tick(Duration::ZERO, &mut NullHost).unwrap();
        assert_eq!(
            first.service_one(&mut run).unwrap(),
            Some(NodeCallOutcome::Ok(vec![F::Float(30.)]))
        );
        assert!(
            matches!(first.service_one(&mut run).unwrap(),Some(NodeCallOutcome::BusinessError(e)) if e.code=="invalid_step")
        );
        assert_eq!(first.property(&run, "angle").unwrap(), Value::Float(30.));
        assert_eq!(
            run.tick(Duration::ZERO, &mut NullHost)
                .unwrap()
                .dispatched_events,
            2
        );
        assert_eq!(run.variable(a, f.angle).unwrap(), Value::Float(30.));
        assert_eq!(
            run.variable(a, f.failure).unwrap(),
            Value::Str("invalid_step".into())
        );
        assert_eq!(run.observe().queued_events, 0);
        first.release(&mut run).unwrap();
        run.emit(b, f.read, Default::default()).unwrap();
        run.tick(Duration::ZERO, &mut NullHost).unwrap();
        grant.revoke();
        assert!(second.service_one(&mut run).is_err());
        assert_eq!(run.observe().queued_events, 0);
        run.close_owner(owner, &mut NullHost).unwrap();
        assert!(second.service_one(&mut run).is_err());
    }
}
