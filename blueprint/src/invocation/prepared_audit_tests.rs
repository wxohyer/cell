//! Audit inputs retained unchanged across failing and fixed runs.
use super::*;

fn assert_prepared_audit_scratch_rejection(program: Arc<CompiledProgram>, limit: usize) {
    crate::prepared_program::reset_validation_passes();
    crate::prepared_program::reset_directory_builds();
    assert_eq!(
        PreparedProgram::prepare_with_budgets(program, MAX_PREPARED_INDEX_BYTES, limit)
            .err()
            .unwrap(),
        "prepared validation scratch budget exhausted"
    );
    assert_eq!(crate::prepared_program::validation_passes(), 0);
    assert_eq!(crate::prepared_program::directory_builds(), 0);
}

fn assert_prepared_audit_scratch_boundary(
    program: Arc<CompiledProgram>,
    key: EntryKey,
    output: PortId,
    expected: usize,
) {
    assert_prepared_audit_scratch_rejection(program.clone(), expected - 1);
    let plan =
        PreparedProgram::prepare_with_budgets(program, MAX_PREPARED_INDEX_BYTES, expected).unwrap();
    assert_eq!(plan.scratch_bytes(), expected);
    assert!(crate::prepared_program::validation_passes() > 0);
    assert_eq!(run(plan, key).0[&output], Value::Int(42));
}

#[test]
fn prepared_audit_empty_event_schema_has_an_exact_scratch_charge() {
    let (mut program, key, _, output) = payload(42);
    let baseline = PreparedProgram::prepare(program.clone())
        .unwrap()
        .scratch_bytes();
    Arc::make_mut(&mut program)
        .event_schemas
        .insert(cell_id::SystemIdGenerator.generate(), vec![]);
    let row = (std::mem::size_of::<(blueprint_definition::EventId, &[EntryPort])>() + 64) * 4;
    assert_prepared_audit_scratch_boundary(program, key, output, baseline + row);
}

#[test]
fn prepared_audit_empty_local_map_has_an_exact_scratch_charge() {
    let (mut program, key, graph, output) = payload(42);
    let baseline = PreparedProgram::prepare(program.clone())
        .unwrap()
        .scratch_bytes();
    Arc::make_mut(&mut program)
        .locals
        .insert(graph, BTreeMap::new());
    let row = (std::mem::size_of::<(GraphId, usize)>() + 64) * 4;
    assert_prepared_audit_scratch_boundary(program, key, output, baseline + row);
}

#[test]
fn prepared_audit_empty_output_name_has_an_exact_scratch_charge() {
    let (mut program, key, graph, output) = payload(42);
    let baseline = PreparedProgram::prepare(program.clone())
        .unwrap()
        .scratch_bytes();
    Arc::make_mut(Arc::make_mut(&mut program).graphs.get_mut(&graph).unwrap())
        .nodes
        .get_mut("value")
        .unwrap()
        .outputs
        .push(String::new());
    let row = (std::mem::size_of::<&str>() + 64) * 4;
    assert_prepared_audit_scratch_boundary(program, key, output, baseline + row);
}

#[test]
fn prepared_audit_empty_event_schemas_obey_the_existing_declaration_limit() {
    let (mut program, key, _, output) = payload(42);
    let limit = blueprint_definition::DefinitionLimits::default().declarations;
    let p = Arc::make_mut(&mut program);
    for _ in 0..limit {
        p.event_schemas
            .insert(cell_id::SystemIdGenerator.generate(), vec![]);
    }
    assert_eq!(p.event_schemas.len(), limit);
    let plan = PreparedProgram::prepare(program.clone()).unwrap();
    assert_eq!(run(plan, key).0[&output], Value::Int(42));
    Arc::make_mut(&mut program)
        .event_schemas
        .insert(cell_id::SystemIdGenerator.generate(), vec![]);
    assert_prepared_audit_scratch_rejection(program, crate::MAX_PREPARED_SCRATCH_BYTES);
}

#[test]
fn prepared_audit_empty_local_maps_obey_the_existing_graph_limit() {
    let (mut program, key, graph, output) = payload(42);
    let limit = blueprint_definition::DefinitionLimits::default().graphs;
    let p = Arc::make_mut(&mut program);
    let shared_graph = p.graphs[&graph].clone();
    p.locals.insert(graph, BTreeMap::new());
    for _ in 1..limit {
        let graph = cell_id::SystemIdGenerator.generate();
        p.graphs.insert(graph, shared_graph.clone());
        p.locals.insert(graph, BTreeMap::new());
    }
    assert_eq!(p.locals.len(), limit);
    let plan = PreparedProgram::prepare(program.clone()).unwrap();
    assert_eq!(run(plan, key).0[&output], Value::Int(42));
    Arc::make_mut(&mut program)
        .locals
        .insert(cell_id::SystemIdGenerator.generate(), BTreeMap::new());
    assert_prepared_audit_scratch_rejection(program, crate::MAX_PREPARED_SCRATCH_BYTES);
}

#[test]
fn prepared_audit_empty_output_names_cannot_bypass_the_default_scratch_limit() {
    let (mut program, key, graph, output) = payload(42);
    let baseline = PreparedProgram::prepare(program.clone())
        .unwrap()
        .scratch_bytes();
    let row = (std::mem::size_of::<&str>() + 64) * 4;
    let count = (crate::MAX_PREPARED_SCRATCH_BYTES - baseline) / row;
    let outputs = &mut Arc::make_mut(Arc::make_mut(&mut program).graphs.get_mut(&graph).unwrap())
        .nodes
        .get_mut("value")
        .unwrap()
        .outputs;
    outputs.resize(outputs.len() + count, String::new());
    let plan = PreparedProgram::prepare(program.clone()).unwrap();
    assert_eq!(plan.scratch_bytes(), baseline + count * row);
    assert_eq!(run(plan, key).0[&output], Value::Int(42));
    Arc::make_mut(Arc::make_mut(&mut program).graphs.get_mut(&graph).unwrap())
        .nodes
        .get_mut("value")
        .unwrap()
        .outputs
        .push(String::new());
    assert_prepared_audit_scratch_rejection(program, crate::MAX_PREPARED_SCRATCH_BYTES);
}

#[test]
fn audit_canonical_input_namespace_is_never_overwritten_by_an_alias_in_either_order() {
    for reverse in [false, true] {
        for (selector, expected) in [(0, 11), (1, 22), (2, 11)] {
            let (mut program, key, graph, output) = payload(0);
            let a = cell_id::SystemIdGenerator.generate();
            let b = cell_id::SystemIdGenerator.generate();
            let p = Arc::make_mut(&mut program);
            let mut ports = vec![
                EntryPort {
                    id: a,
                    name: "first".into(),
                    ty: ValueType::Int,
                },
                EntryPort {
                    id: b,
                    name: a.to_string(),
                    ty: ValueType::Int,
                },
            ];
            if reverse {
                ports.reverse();
            }
            p.entries.get_mut(&key).unwrap().inputs = ports;
            *Arc::make_mut(p.graphs.get_mut(&graph).unwrap())
                .nodes
                .get_mut("value")
                .unwrap() = Node::new(
                "value",
                NodeKind::Input {
                    name: match selector {
                        0 => a.to_string(),
                        1 => b.to_string(),
                        _ => "first".into(),
                    },
                    ty: ValueType::Int,
                },
            );
            p.validate().unwrap();
            let plan = PreparedProgram::prepare(program).unwrap();
            let mut vm = ProgramInvocation::new_prepared(
                plan,
                key,
                scope(),
                NamedValues::from([(a, Value::Int(11)), (b, Value::Int(22))]),
                Default::default(),
            )
            .unwrap();
            assert_eq!(
                vm.step(&mut QuietHost, 64).state,
                InvocationState::Completed(NamedValues::from([(output, Value::Int(expected))]))
            );
        }
    }
}

#[test]
fn audit_zero_prepare_budget_never_enters_validator_scratch_even_with_256_parameters() {
    let (mut program, key, _, _) = payload(0);
    let p = Arc::make_mut(&mut program);
    p.entries.get_mut(&key).unwrap().inputs = (0..256)
        .map(|index| EntryPort {
            id: cell_id::SystemIdGenerator.generate(),
            name: format!("argument-{index}"),
            ty: ValueType::Int,
        })
        .collect();
    p.validate().unwrap();
    crate::prepared_program::reset_validation_passes();
    assert_eq!(
        PreparedProgram::prepare_with_index_budget(program, 0)
            .err()
            .unwrap(),
        "prepared program index budget exhausted"
    );
    assert_eq!(
        crate::prepared_program::validation_passes(),
        0,
        "validation containers must not be built before budget rejection"
    );
}

#[test]
fn audit_validation_scratch_cap_is_checked_before_program_or_graph_validation() {
    let (program, _, _, _) = payload(0);
    crate::prepared_program::reset_validation_passes();
    assert_eq!(
        PreparedProgram::prepare_with_budgets(program, MAX_PREPARED_INDEX_BYTES, 0)
            .err()
            .unwrap(),
        "prepared validation scratch budget exhausted"
    );
    assert_eq!(crate::prepared_program::validation_passes(), 0);
}

#[test]
fn audit_oversized_graph_structure_is_rejected_without_kahn_or_program_scratch() {
    let (mut program, _, graph, _) = payload(0);
    let p = Arc::make_mut(&mut program);
    let graph = p.graphs[&graph].clone();
    for _ in 1..128 {
        p.graphs
            .insert(cell_id::SystemIdGenerator.generate(), graph.clone());
    }
    crate::prepared_program::reset_validation_passes();
    assert!(PreparedProgram::prepare(program).is_err());
    assert_eq!(crate::prepared_program::validation_passes(), 0);
}

#[test]
fn audit_root_controls_are_nonzero_and_reject_before_budget_arc_allocation() {
    let (program, key, _, _) = payload(0);
    let plan = PreparedProgram::prepare(program).unwrap();
    crate::run_support::reset_budget_allocations();
    assert!(
        ProgramInvocation::new_prepared(
            plan.clone(),
            key,
            scope(),
            NamedValues::new(),
            ExecutionLimits {
                retained_bytes: ProgramInvocation::base_control_bytes() - 1,
                ..Default::default()
            }
        )
        .is_err()
    );
    assert_eq!(crate::run_support::budget_allocations(), 0);
    let vm =
        ProgramInvocation::new_prepared(plan, key, scope(), NamedValues::new(), Default::default())
            .unwrap();
    assert_eq!(crate::run_support::budget_allocations(), 3);
    assert!(vm.retained_bytes() >= ProgramInvocation::base_control_bytes());
}

#[test]
fn audit_dynamic_legacy_directory_rejects_before_build_and_child_fees_never_reset() {
    let (program, key, _, _) = payload(0);
    let entry = Arc::new(program.entries[&key].clone());
    let budget = RunBudget::with_limits(ExecutionLimits {
        retained_bytes: 1,
        ..Default::default()
    });
    crate::prepared_program::reset_directory_builds();
    assert!(PreparedProgram::legacy_entry(entry, &budget).is_err());
    assert_eq!(crate::prepared_program::directory_builds(), 0);
    assert_eq!(budget.remaining_bytes(), 1);

    let (mut program, key, graph, _) = payload(0);
    let mut nested = Graph::new();
    nested.add_node(Node::new(
        "nested",
        NodeKind::Const {
            value: Value::Int(17),
        },
    ));
    let p = Arc::make_mut(&mut program);
    *Arc::make_mut(p.graphs.get_mut(&graph).unwrap())
        .nodes
        .get_mut("value")
        .unwrap() = Node::new(
        "value",
        NodeKind::SubGraph {
            graph: Arc::new(nested),
            entry: "nested".into(),
            output_pin: "out".into(),
            output_ty: ValueType::Int,
            input_map: HashMap::new(),
        },
    );
    let plan = PreparedProgram::prepare(program).unwrap();
    let mut vm =
        ProgramInvocation::new_prepared(plan, key, scope(), NamedValues::new(), Default::default())
            .unwrap();
    let root = vm.retained_bytes();
    for _ in 0..64 {
        vm.step(&mut QuietHost, 1);
        if vm.frames.len() == 2 {
            break;
        }
    }
    assert_eq!(vm.frames.len(), 2);
    let child = vm.retained_bytes();
    assert!(child > root + Frame::control_bytes());
    loop {
        match vm.step(&mut QuietHost, 1).state {
            InvocationState::Ready | InvocationState::Yielded => {}
            InvocationState::Completed(_) => break,
            other => panic!("unexpected state: {other:?}"),
        }
    }
    assert!(vm.retained_bytes() >= child);
}

#[test]
fn audit_canonical_return_port_wins_over_alias_in_real_function_call() {
    let (mut program, key, main_graph, output) = payload(0);
    let a = cell_id::SystemIdGenerator.generate();
    let b = cell_id::SystemIdGenerator.generate();
    let export = cell_id::SystemIdGenerator.generate();
    let child_graph = cell_id::SystemIdGenerator.generate();
    let p = Arc::make_mut(&mut program);
    let ports = vec![
        EntryPort {
            id: a,
            name: "first".into(),
            ty: ValueType::Int,
        },
        EntryPort {
            id: b,
            name: a.to_string(),
            ty: ValueType::Int,
        },
    ];
    let outputs = BTreeMap::from([
        (a.to_string(), ValueType::Int),
        (b.to_string(), ValueType::Int),
    ]);
    let mut child = Graph::new();
    child.add_node(Node::new(
        "return",
        NodeKind::Return {
            outputs: outputs.clone(),
        },
    ));
    child.add_node(Node::new(
        "a",
        NodeKind::Const {
            value: Value::Int(11),
        },
    ));
    child.add_node(Node::new(
        "b",
        NodeKind::Const {
            value: Value::Int(22),
        },
    ));
    child.connect("a", "out", "return", &a.to_string()).unwrap();
    child.connect("b", "out", "return", &b.to_string()).unwrap();
    p.graphs.insert(child_graph, Arc::new(child));
    p.entries.insert(
        EntryKey::Function(export),
        CompiledEntry {
            graph: child_graph,
            node: "return".into(),
            inputs: vec![],
            outputs: ports,
        },
    );
    *Arc::make_mut(p.graphs.get_mut(&main_graph).unwrap())
        .nodes
        .get_mut("value")
        .unwrap() = Node::new(
        "value",
        NodeKind::CallFunction {
            export,
            purity: Default::default(),
            inputs: BTreeMap::new(),
            outputs,
        },
    );
    p.entries.get_mut(&key).unwrap().outputs[0].name = a.to_string();
    let plan = PreparedProgram::prepare(program).unwrap();
    assert_eq!(run(plan, key).0[&output], Value::Int(11));
}
