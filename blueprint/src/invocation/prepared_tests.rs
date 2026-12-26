//! P6 deterministic shared-plan, frozen-version and private-budget regressions.
use super::*;
use crate::{
    DebugPinState, DebugPolicy, DebugSourceKind, DefinitionSourceKey, MAX_PREPARED_INDEX_BYTES,
};
use blueprint_definition::{DefinitionId, HandlerId};
use cell_id::{IdGenerator, IdGeneratorExt};

struct QuietHost;
impl Host for QuietHost {
    fn variable_get(
        &mut self,
        _: &InvocationScope,
        _: blueprint_definition::VariableId,
    ) -> Result<Value, String> {
        Err("unexpected variable read".into())
    }
    fn variable_set(
        &mut self,
        _: &InvocationScope,
        _: blueprint_definition::VariableId,
        _: Value,
    ) -> Result<(), String> {
        Err("unexpected variable write".into())
    }
    fn self_value(&mut self, scope: &InvocationScope) -> Result<Value, String> {
        Ok(Value::Handle(RuntimeHandle::Instance(scope.instance)))
    }
    fn operation_spec(&self, _: HostOperation) -> Option<HostOperationSpec> {
        None
    }
    fn state_epoch(&self, _: &InvocationScope) -> u64 {
        0
    }
    fn query(
        &mut self,
        _: &InvocationScope,
        _: &EffectCallId,
        _: HostOperation,
        _: HostValues,
    ) -> Result<HostValues, String> {
        Err("unexpected query".into())
    }
    fn command(
        &mut self,
        _: &InvocationScope,
        _: &EffectCallId,
        _: HostOperation,
        _: HostValues,
    ) -> Result<HostValues, String> {
        Err("unexpected command".into())
    }
    fn begin_task(
        &mut self,
        _: &InvocationScope,
        _: &EffectCallId,
        _: HostOperation,
        _: HostValues,
    ) -> Result<HostTaskHandle, String> {
        Err("unexpected task".into())
    }
}
fn scope() -> InvocationScope {
    let mut ids = cell_id::SystemIdGenerator;
    let run = ids.generate();
    let owner = OwnerHandle {
        run,
        owner: ids.generate(),
        generation: 1,
    };
    let instance = InstanceHandle {
        owner,
        instance: ids.generate(),
        generation: 1,
    };
    InvocationScope {
        run,
        owner,
        instance,
        invocation: ids.generate(),
        task: ids.generate(),
    }
}
fn payload(value: i64) -> (Arc<CompiledProgram>, EntryKey, GraphId, PortId) {
    let mut ids = cell_id::SystemIdGenerator;
    let owner = SourceOwner {
        project: ids.next_raw(),
        resource: ids.next_raw(),
        definition: ids.generate::<DefinitionId>(),
    };
    let graph_id = ids.generate();
    let key = EntryKey::Handler(ids.generate::<HandlerId>());
    let output = ids.generate();
    let mut graph = Graph::new();
    graph.add_node(Node::new(
        "value",
        NodeKind::Const {
            value: Value::Int(value),
        },
    ));
    let mut program = CompiledProgram::new(owner);
    program.graphs.insert(graph_id, Arc::new(graph));
    program.entries.insert(
        key,
        CompiledEntry {
            graph: graph_id,
            node: "value".into(),
            inputs: vec![],
            outputs: vec![EntryPort {
                id: output,
                name: "result".into(),
                ty: ValueType::Int,
            }],
        },
    );
    (Arc::new(program), key, graph_id, output)
}
fn run(plan: Arc<PreparedProgram>, key: EntryKey) -> (NamedValues, u64, usize) {
    let mut vm = ProgramInvocation::new_prepared(
        plan,
        key,
        scope(),
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    loop {
        let result = vm.step(&mut QuietHost, 1);
        match result.state {
            InvocationState::Ready | InvocationState::Yielded => {}
            InvocationState::Completed(values) => {
                return (values, vm.steps_used(), vm.retained_bytes());
            }
            other => panic!("unexpected state: {other:?}"),
        }
    }
}
fn mark_source(
    program: &mut CompiledProgram,
    graph: GraphId,
    node: &str,
    author: blueprint_definition::NodeId,
    pin: blueprint_definition::BlueprintPinId,
) -> SourceLocation {
    let source = SourceLocation {
        owner: program.owner,
        graph,
        node: Some(author),
        pin: None,
        port: None,
    };
    program
        .sources
        .nodes
        .insert((graph, node.into()), source.clone());
    let pin_source = SourceLocation {
        pin: Some(pin),
        ..source
    };
    program
        .sources
        .pins
        .insert((graph, node.into(), "out".into()), pin_source.clone());
    pin_source
}
#[test]
fn prepared_original_public_payload_and_cow_modification_reprepare_independently() {
    let (mut original, key, graph, output) = payload(41);
    let first = PreparedProgram::prepare(original.clone()).unwrap();
    assert!(Arc::ptr_eq(first.program(), &original));
    assert!(Arc::get_mut(&mut original).is_none());
    let modified = Arc::make_mut(&mut original);
    Arc::make_mut(modified.graphs.get_mut(&graph).unwrap())
        .nodes
        .get_mut("value")
        .unwrap()
        .kind = NodeKind::Const {
        value: Value::Int(42),
    };
    let second = PreparedProgram::prepare(original.clone()).unwrap();
    assert!(!Arc::ptr_eq(first.program(), second.program()));
    assert_eq!(run(first.clone(), key).0[&output], Value::Int(41));
    assert_eq!(run(second, key).0[&output], Value::Int(42));
    assert_eq!(run(first, key).0[&output], Value::Int(41));
}
#[test]
fn prepared_two_frozen_versions_keep_sources_and_breakpoint_versions_isolated() {
    let (mut original, key, graph, output) = payload(7);
    let author = cell_id::SystemIdGenerator.generate();
    let pin = cell_id::SystemIdGenerator.generate();
    let program = Arc::make_mut(&mut original);
    let pin_source = mark_source(program, graph, "value", author, pin);
    let code_source = DefinitionSourceKey {
        resource: FrozenResourceRef {
            project: program.owner.project,
            resource: program.owner.resource,
            kind: ResourceKind::Blueprint,
            version: ResourceVersion::Author {
                project_revision: 2,
                document_revision: 3,
                fingerprint: [1; 32],
            },
        },
        definition: program.owner.definition,
    };
    program.definition_source = Some(code_source);
    let old = PreparedProgram::prepare(original.clone()).unwrap();
    let changed = Arc::make_mut(&mut original);
    let new_source = DefinitionSourceKey {
        resource: FrozenResourceRef {
            version: ResourceVersion::Author {
                project_revision: 2,
                document_revision: 4,
                fingerprint: [2; 32],
            },
            ..code_source.resource
        },
        ..code_source
    };
    changed.definition_source = Some(new_source);
    Arc::make_mut(changed.graphs.get_mut(&graph).unwrap())
        .nodes
        .get_mut("value")
        .unwrap()
        .kind = NodeKind::Const {
        value: Value::Int(8),
    };
    let new = PreparedProgram::prepare(original).unwrap();
    let policy = DebugPolicy {
        source: Some(code_source),
        breakpoints: vec![SourceLocation {
            pin: None,
            ..pin_source.clone()
        }],
        ..Default::default()
    };
    old.validate_debug_policy(&policy).unwrap();
    assert!(new.validate_debug_policy(&policy).is_err());
    assert_eq!(old.debug_sites()[0].definition_source, Some(code_source));
    assert_eq!(new.debug_sites()[0].definition_source, Some(new_source));
    assert_eq!(run(old, key).0[&output], Value::Int(7));
    assert_eq!(run(new, key).0[&output], Value::Int(8));
}
#[test]
fn prepared_shared_instances_reuse_exact_layouts_and_keep_frame_state_private() {
    let (program, key, _, _) = payload(9);
    let plan = PreparedProgram::prepare(program).unwrap();
    let mut first = ProgramInvocation::new_prepared(
        plan.clone(),
        key,
        scope(),
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    let mut second = ProgramInvocation::new_prepared(
        plan.clone(),
        key,
        scope(),
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    assert!(Arc::ptr_eq(
        first.prepared_program(),
        second.prepared_program()
    ));
    assert!(Arc::ptr_eq(
        &first.frames[0].layout,
        &second.frames[0].layout
    ));
    assert!(Arc::ptr_eq(
        &first.frames[0].parameters,
        &second.frames[0].parameters
    ));
    assert!(Arc::ptr_eq(&first.frames[0].entry, &second.frames[0].entry));
    assert_ne!(first.frames[0].id, second.frames[0].id);
    assert_ne!(first.scope(), second.scope());
    assert_eq!(
        first.retained_bytes(),
        ProgramInvocation::base_control_bytes() + first.frames[0].entry.node.len()
    );
    assert_eq!(
        second.retained_bytes(),
        ProgramInvocation::base_control_bytes() + second.frames[0].entry.node.len()
    );
    first.step(&mut QuietHost, 1);
    second.step(&mut QuietHost, 1);
    assert!(Arc::ptr_eq(
        &first.frames[0].eval[0].keys,
        &second.frames[0].eval[0].keys
    ));
    let bytes = plan.index_bytes();
    first.cancel(&mut QuietHost);
    assert!(matches!(first.state(), InvocationState::Cancelled));
    assert!(matches!(
        second.step(&mut QuietHost, 64).state,
        InvocationState::Completed(_)
    ));
    assert_eq!(plan.index_bytes(), bytes);
}
#[test]
fn prepared_creation_is_bounded_before_index_allocations_and_exact_reservation_reuses() {
    let (program, key, _, _) = payload(3);
    assert_eq!(
        PreparedProgram::prepare_with_index_budget(program.clone(), 0)
            .err()
            .unwrap(),
        "prepared program index budget exhausted"
    );
    let plan = PreparedProgram::prepare(program.clone()).unwrap();
    let bytes = plan.index_bytes();
    assert!(bytes > 0 && bytes <= MAX_PREPARED_INDEX_BYTES);
    assert_eq!(
        PreparedProgram::prepare_with_index_budget(program.clone(), bytes)
            .unwrap()
            .index_bytes(),
        bytes
    );
    assert_eq!(
        PreparedProgram::prepare_with_index_budget(program, bytes - 1)
            .err()
            .unwrap(),
        "prepared program index budget exhausted"
    );
    let mut vm = ProgramInvocation::new_prepared(
        plan,
        key,
        scope(),
        NamedValues::new(),
        ExecutionLimits {
            steps: 1,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        vm.retained_bytes(),
        ProgramInvocation::base_control_bytes() + vm.frames[0].entry.node.len()
    );
    assert!(matches!(
        vm.step(&mut QuietHost, 64).state,
        InvocationState::Faulted(_)
    ));
    assert_eq!(vm.steps_used(), 1);
}
#[test]
fn prepared_layout_growth_is_linear_and_many_invocations_do_not_rebuild_directories() {
    for count in [32usize, 128, 512] {
        let (mut program, key, graph_id, _) = payload(1);
        let p = Arc::make_mut(&mut program);
        let graph = Arc::make_mut(p.graphs.get_mut(&graph_id).unwrap());
        for index in 0..count {
            let id = format!("add-{index}");
            graph.add_node(Node::new(&id, NodeKind::Add));
            let previous = if index == 0 {
                "value".into()
            } else {
                format!("add-{}", index - 1)
            };
            graph
                .connect(
                    &previous,
                    if index == 0 { "out" } else { "sum" },
                    &id,
                    "lhs",
                )
                .unwrap();
            graph.connect("value", "out", &id, "rhs").unwrap();
        }
        p.entries.get_mut(&key).unwrap().node = format!("add-{}", count - 1);
        let plan = PreparedProgram::prepare(program).unwrap();
        let graph = &plan.program().graphs[&graph_id];
        let layout = plan.graph_layout(graph).unwrap();
        assert_eq!(layout.len(), count + 1);
        assert_eq!(
            layout
                .indexed
                .iter()
                .map(|node| node.layout.keys.len())
                .sum::<usize>(),
            count * 2
        );
        let bytes = plan.index_bytes();
        for _ in 0..64 {
            let vm = ProgramInvocation::new_prepared(
                plan.clone(),
                key,
                scope(),
                NamedValues::new(),
                ExecutionLimits::default(),
            )
            .unwrap();
            assert!(Arc::ptr_eq(&vm.frames[0].layout, &layout));
            assert_eq!(vm.steps_used(), 0);
        }
        assert_eq!(plan.index_bytes(), bytes);
        let (_, steps, _) = run(plan, key);
        assert!(steps < (count as u64) * 8 + 16);
    }
}
#[test]
fn prepared_debug_catalog_and_canonical_pin_match_legacy_without_rebuilding() {
    let (mut program, key, graph, _) = payload(5);
    let author = cell_id::SystemIdGenerator.generate();
    let pin = cell_id::SystemIdGenerator.generate();
    let p = Arc::make_mut(&mut program);
    let source = mark_source(p, graph, "value", author, pin);
    Arc::make_mut(p.graphs.get_mut(&graph).unwrap()).add_node(Node::new(
        "z-alias",
        NodeKind::Const {
            value: Value::Int(99),
        },
    ));
    mark_source(p, graph, "z-alias", author, pin);
    Arc::make_mut(p.graphs.get_mut(&graph).unwrap()).add_node(Node::new(
        "generated",
        NodeKind::Const {
            value: Value::Int(0),
        },
    ));
    mark_source(
        p,
        graph,
        "generated",
        cell_id::SystemIdGenerator.generate(),
        cell_id::SystemIdGenerator.generate(),
    );
    p.sources.debug_sources.insert(
        (graph, "generated".into()),
        DebugSourceKind::GeneratedDefault,
    );
    let old_sites = p.debug_sites();
    let old_pins = p.debug_pin_sites();
    let plan = PreparedProgram::prepare(program).unwrap();
    assert_eq!(plan.debug_sites(), old_sites);
    assert_eq!(plan.debug_pin_sites(), old_pins);
    assert_eq!(plan.debug_pin_sites().len(), 1);
    assert_eq!(plan.debug_pin_sites()[0].runtime_node, "value");
    let mut vm = ProgramInvocation::new_prepared(
        plan.clone(),
        key,
        scope(),
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    vm.set_debug_policy(DebugPolicy {
        stop_on_entry: true,
        ..Default::default()
    })
    .unwrap();
    assert!(matches!(
        vm.step(&mut QuietHost, 64).state,
        InvocationState::DebugPaused(_)
    ));
    let pause = vm.debug_pause().unwrap().clone();
    let before = (vm.steps_used(), vm.retained_bytes());
    for _ in 0..128 {
        let watch = vm
            .debug_watch(
                pause.generation,
                pause.cursor.frame,
                &source,
                Default::default(),
            )
            .unwrap();
        assert_eq!(watch.state, DebugPinState::NotEvaluated);
        assert_eq!(watch.value, None);
    }
    assert_eq!((vm.steps_used(), vm.retained_bytes()), before);
    let source = SourceLocation {
        pin: None,
        ..source
    };
    assert!(
        plan.validate_debug_policy(&DebugPolicy {
            breakpoints: vec![source.clone(), source],
            ..Default::default()
        })
        .is_err()
    );
}
#[test]
fn prepared_entry_parameter_directory_accepts_aliases_and_rejects_unknown_ports() {
    let (mut program, key, graph, output) = payload(0);
    let input = cell_id::SystemIdGenerator.generate();
    let p = Arc::make_mut(&mut program);
    p.entries.get_mut(&key).unwrap().inputs = vec![EntryPort {
        id: input,
        name: "argument".into(),
        ty: ValueType::Int,
    }];
    *Arc::make_mut(p.graphs.get_mut(&graph).unwrap())
        .nodes
        .get_mut("value")
        .unwrap() = Node::new(
        "value",
        NodeKind::Input {
            name: "argument".into(),
            ty: ValueType::Int,
        },
    );
    let plan = PreparedProgram::prepare(program).unwrap();
    let mut first = ProgramInvocation::new_prepared(
        plan.clone(),
        key,
        scope(),
        NamedValues::from([(input, Value::Int(21))]),
        Default::default(),
    )
    .unwrap();
    let mut second = ProgramInvocation::new_prepared(
        plan.clone(),
        key,
        scope(),
        NamedValues::from([(input, Value::Int(34))]),
        Default::default(),
    )
    .unwrap();
    assert_eq!(
        first.frames[0].context.inputs[&input.to_string()],
        Value::Int(21)
    );
    assert!(Arc::ptr_eq(
        &first.frames[0].parameters,
        &second.frames[0].parameters
    ));
    assert_eq!(
        first.step(&mut QuietHost, 64).state,
        InvocationState::Completed(NamedValues::from([(output, Value::Int(21))]))
    );
    assert_eq!(
        second.step(&mut QuietHost, 64).state,
        InvocationState::Completed(NamedValues::from([(output, Value::Int(34))]))
    );
    assert!(
        ProgramInvocation::new_prepared(
            plan,
            key,
            scope(),
            NamedValues::from([(cell_id::SystemIdGenerator.generate(), Value::Int(2))]),
            Default::default()
        )
        .is_err()
    );
}
#[test]
fn prepared_synchronous_modes_preserve_distinct_debug_authorizations() {
    let (program, key, _, _) = payload(1);
    let plan = PreparedProgram::prepare(program).unwrap();
    let mut lifecycle = ProgramInvocation::new_synchronous_prepared(
        plan.clone(),
        key,
        scope(),
        NamedValues::new(),
        Default::default(),
    )
    .unwrap();
    assert!(lifecycle.set_debug_policy(DebugPolicy::default()).is_err());
    let mut public = ProgramInvocation::new_public_synchronous_prepared(
        plan,
        key,
        scope(),
        NamedValues::new(),
        Default::default(),
    )
    .unwrap();
    public
        .set_debug_policy(DebugPolicy {
            stop_on_entry: true,
            ..Default::default()
        })
        .unwrap();
    assert!(matches!(
        public.step(&mut QuietHost, 64).state,
        InvocationState::DebugPaused(_)
    ));
}
#[test]
fn prepared_nested_legacy_subgraphs_share_one_layout_but_keep_private_frames() {
    let (mut program, key, graph, output) = payload(0);
    let mut nested = Graph::new();
    nested.add_node(Node::new(
        "nested",
        NodeKind::Const {
            value: Value::Int(17),
        },
    ));
    let nested = Arc::new(nested);
    let p = Arc::make_mut(&mut program);
    *Arc::make_mut(p.graphs.get_mut(&graph).unwrap())
        .nodes
        .get_mut("value")
        .unwrap() = Node::new(
        "value",
        NodeKind::SubGraph {
            graph: nested.clone(),
            entry: "nested".into(),
            output_pin: "out".into(),
            output_ty: ValueType::Int,
            input_map: HashMap::new(),
        },
    );
    let plan = PreparedProgram::prepare(program).unwrap();
    let layout = plan.graph_layout(&nested).unwrap();
    assert!(Arc::ptr_eq(&layout, &plan.graph_layout(&nested).unwrap()));
    assert_eq!(run(plan.clone(), key).0[&output], Value::Int(17));
    assert_eq!(run(plan, key).0[&output], Value::Int(17));
}
#[test]
fn prepared_host_catalog_lookup_preserves_frozen_version_and_node_signature_checks() {
    let (mut program, _, graph, _) = payload(0);
    let p = Arc::make_mut(&mut program);
    let spec = HostOperationSpec {
        operation: HostOperation::RuntimeLog,
        version: 1,
        kind: HostOperationKind::Command,
        inputs: vec![],
        outputs: vec![HostParameter {
            name: "answer".into(),
            ty: ValueType::Int,
            object_kind: None,
        }],
    };
    p.required_specs.push(spec.clone());
    let mut other = spec.clone();
    other.version = 2;
    other.outputs[0].name = "other".into();
    Arc::make_mut(p.graphs.get_mut(&graph).unwrap()).add_node(Node::new(
        "host",
        NodeKind::HostCommand {
            operation: spec.operation,
            inputs: BTreeMap::new(),
            outputs: BTreeMap::from([("answer".into(), ValueType::Int)]),
        },
    ));
    Arc::make_mut(p.graphs.get_mut(&graph).unwrap()).add_node(Node::new(
        "mismatched-host",
        NodeKind::HostCommand {
            operation: spec.operation,
            inputs: BTreeMap::new(),
            outputs: BTreeMap::from([("other".into(), ValueType::Int)]),
        },
    ));
    let plan = PreparedProgram::prepare(program).unwrap();
    let graph = &plan.program().graphs[&graph];
    assert!(plan.accepts_host_spec(&spec));
    assert!(plan.accepts_node_host_spec(graph, "host", &spec));
    assert!(!plan.accepts_node_host_spec(graph, "mismatched-host", &spec));
    assert!(!plan.accepts_host_spec(&other));
    assert!(!plan.accepts_node_host_spec(graph, "host", &other));
    let mut stale = spec;
    stale.version = 3;
    assert!(!plan.accepts_host_spec(&stale));
}
#[test]
fn prepared_shared_value_computation_matches_expected_values_and_steps() {
    for (kind, expected) in [
        (NodeKind::Add, Value::Int(10)),
        (NodeKind::Mul, Value::Int(16)),
        (NodeKind::Subtract, Value::Int(6)),
        (NodeKind::Divide, Value::Float(4.0)),
        (NodeKind::Equal, Value::Bool(false)),
        (NodeKind::Less, Value::Bool(false)),
    ] {
        let node = Node::new("compute", kind);
        let mut values = FrameValues::default();
        let budget = RunBudget::default();
        let computed = crate::value_compute::compute_resolved(
            &node,
            &mut values,
            &budget,
            &HashMap::from([("lhs".into(), Value::Int(8)), ("rhs".into(), Value::Int(2))]),
        )
        .unwrap();
        assert_eq!(computed, expected);
        assert_eq!(budget.remaining_steps(), 100_000);
    }
    let node = Node::new("format", NodeKind::FormatText { arguments: 2 });
    let budget = RunBudget::default();
    let mut values = FrameValues::default();
    assert_eq!(
        crate::value_compute::compute_resolved(
            &node,
            &mut values,
            &budget,
            &HashMap::from([
                ("format".into(), Value::Str("{0}:{1}".into())),
                ("arg0".into(), Value::Int(2)),
                ("arg1".into(), Value::Int(3))
            ])
        )
        .unwrap(),
        Value::Str("2:3".into())
    );
    assert_eq!(budget.remaining_steps(), 99_998);
}

#[test]
fn program_invocation_short_circuits_select_select_int_and_or_without_div_zero_fault() {
    let mut ids = cell_id::SystemIdGenerator;
    let owner = SourceOwner {
        project: ids.next_raw(),
        resource: ids.next_raw(),
        definition: ids.generate::<DefinitionId>(),
    };
    let graph_id: GraphId = ids.generate();
    let handler_id: HandlerId = ids.generate();
    let cond_port: PortId = ids.generate();
    let idx_port: PortId = ids.generate();
    let out_sel_port: PortId = ids.generate();
    let out_int_port: PortId = ids.generate();
    let out_and_port: PortId = ids.generate();
    let out_or_port: PortId = ids.generate();
    let out_ne_port: PortId = ids.generate();

    let mut g = Graph::new();
    let mut entry = Node::new("entry", NodeKind::BeginPlay);
    entry.execution_outputs.insert("then".into(), "ret".into());
    g.add_node(entry);

    g.add_node(Node::new(
        "in_cond",
        NodeKind::Input {
            name: cond_port.to_string(),
            ty: ValueType::Bool,
        },
    ));
    g.add_node(Node::new(
        "in_idx",
        NodeKind::Input {
            name: idx_port.to_string(),
            ty: ValueType::Int,
        },
    ));

    let add_const = |g: &mut Graph, id: &str, v: Value| {
        g.add_node(Node::new(id, NodeKind::Const { value: v }));
    };
    add_const(&mut g, "one", Value::Float(1.0));
    add_const(&mut g, "zero", Value::Float(0.0));
    add_const(&mut g, "v42", Value::Float(42.0));
    add_const(&mut g, "v7", Value::Float(7.0));
    add_const(&mut g, "v99", Value::Float(99.0));
    add_const(&mut g, "b_false", Value::Bool(false));
    add_const(&mut g, "b_true", Value::Bool(true));

    // 1.0 / 0.0 node that faults if ever evaluated!
    let mut div_zero = Node::new("div_zero", NodeKind::Divide);
    div_zero
        .inputs
        .insert("lhs".into(), ("one".into(), "out".into()));
    div_zero
        .inputs
        .insert("rhs".into(), ("zero".into(), "out".into()));
    g.add_node(div_zero);

    // 0.0 < (1.0 / 0.0) boolean node that faults if ever evaluated!
    let mut lt_fault = Node::new("lt_fault", NodeKind::Less);
    lt_fault
        .inputs
        .insert("lhs".into(), ("zero".into(), "out".into()));
    lt_fault
        .inputs
        .insert("rhs".into(), ("div_zero".into(), "out".into()));
    g.add_node(lt_fault);

    let mut sel_true = Node::new("sel_true", NodeKind::Select);
    sel_true
        .inputs
        .insert("condition".into(), ("in_cond".into(), "out".into()));
    sel_true
        .inputs
        .insert("true_value".into(), ("v42".into(), "out".into()));
    sel_true
        .inputs
        .insert("false_value".into(), ("div_zero".into(), "out".into()));
    g.add_node(sel_true);

    let mut sel_int = Node::new("sel_int", NodeKind::SelectInt);
    sel_int
        .inputs
        .insert("index".into(), ("in_idx".into(), "out".into()));
    sel_int
        .inputs
        .insert("option_0".into(), ("div_zero".into(), "out".into()));
    sel_int
        .inputs
        .insert("option_1".into(), ("v99".into(), "out".into()));
    // option_2 intentionally unconnected -> falls back to default (7.0)!
    sel_int
        .inputs
        .insert("option_3".into(), ("div_zero".into(), "out".into()));
    sel_int
        .inputs
        .insert("default".into(), ("v7".into(), "out".into()));
    g.add_node(sel_int);

    let mut and_n = Node::new("and_n", NodeKind::And);
    and_n
        .inputs
        .insert("lhs".into(), ("b_false".into(), "out".into()));
    and_n
        .inputs
        .insert("rhs".into(), ("lt_fault".into(), "out".into()));
    g.add_node(and_n);

    let mut or_n = Node::new("or_n", NodeKind::Or);
    or_n.inputs
        .insert("lhs".into(), ("b_true".into(), "out".into()));
    or_n.inputs
        .insert("rhs".into(), ("lt_fault".into(), "out".into()));
    g.add_node(or_n);

    let mut ne_n = Node::new("ne_n", NodeKind::NearlyEqual);
    ne_n.inputs
        .insert("lhs".into(), ("one".into(), "out".into()));
    ne_n.inputs
        .insert("rhs".into(), ("one".into(), "out".into()));
    // tolerance intentionally unconnected -> defaults to 1e-4 without unconnected fault!
    g.add_node(ne_n);

    let outputs_schema = vec![
        (out_sel_port.to_string(), ValueType::Float),
        (out_int_port.to_string(), ValueType::Float),
        (out_and_port.to_string(), ValueType::Bool),
        (out_or_port.to_string(), ValueType::Bool),
        (out_ne_port.to_string(), ValueType::Bool),
    ];
    let mut ret = Node::new(
        "ret",
        NodeKind::Return {
            outputs: outputs_schema.iter().cloned().collect(),
        },
    );
    ret.inputs
        .insert(out_sel_port.to_string(), ("sel_true".into(), "out".into()));
    ret.inputs
        .insert(out_int_port.to_string(), ("sel_int".into(), "out".into()));
    ret.inputs
        .insert(out_and_port.to_string(), ("and_n".into(), "out".into()));
    ret.inputs
        .insert(out_or_port.to_string(), ("or_n".into(), "out".into()));
    ret.inputs
        .insert(out_ne_port.to_string(), ("ne_n".into(), "out".into()));
    g.add_node(ret);

    let mut program = CompiledProgram::new(owner);
    program.graphs.insert(graph_id, Arc::new(g));
    program.entries.insert(
        EntryKey::Handler(handler_id),
        CompiledEntry {
            graph: graph_id,
            node: "entry".into(),
            inputs: vec![
                EntryPort {
                    id: cond_port,
                    name: "cond".into(),
                    ty: ValueType::Bool,
                },
                EntryPort {
                    id: idx_port,
                    name: "idx".into(),
                    ty: ValueType::Int,
                },
            ],
            outputs: vec![
                EntryPort {
                    id: out_sel_port,
                    name: "out_sel".into(),
                    ty: ValueType::Float,
                },
                EntryPort {
                    id: out_int_port,
                    name: "out_int".into(),
                    ty: ValueType::Float,
                },
                EntryPort {
                    id: out_and_port,
                    name: "out_and".into(),
                    ty: ValueType::Bool,
                },
                EntryPort {
                    id: out_or_port,
                    name: "out_or".into(),
                    ty: ValueType::Bool,
                },
                EntryPort {
                    id: out_ne_port,
                    name: "out_ne".into(),
                    ty: ValueType::Bool,
                },
            ],
        },
    );
    let prepared = PreparedProgram::prepare(Arc::new(program)).unwrap();

    let run_case = |cond: bool, idx: i64| -> Result<NamedValues, String> {
        let mut args = NamedValues::new();
        args.insert(cond_port, Value::Bool(cond));
        args.insert(idx_port, Value::Int(idx));
        let mut vm = ProgramInvocation::new_synchronous_prepared(
            prepared.clone(),
            EntryKey::Handler(handler_id),
            scope(),
            args,
            ExecutionLimits::default(),
        )?;
        let mut host = QuietHost;
        match vm.step(&mut host, 1_000).state {
            InvocationState::Completed(out) => Ok(out),
            InvocationState::Faulted(err) => Err(err),
            other => Err(format!("unexpected state: {other:?}")),
        }
    };

    let out1 = run_case(true, 1).expect("short-circuit should prevent 1/0 fault");
    assert_eq!(out1.get(&out_sel_port), Some(&Value::Float(42.0)));
    assert_eq!(out1.get(&out_int_port), Some(&Value::Float(99.0)));
    assert_eq!(out1.get(&out_and_port), Some(&Value::Bool(false)));
    assert_eq!(out1.get(&out_or_port), Some(&Value::Bool(true)));
    assert_eq!(out1.get(&out_ne_port), Some(&Value::Bool(true)));

    let out2 =
        run_case(true, 2).expect("unconnected SelectInt option should fall back to default");
    assert_eq!(out2.get(&out_int_port), Some(&Value::Float(7.0)));

    let err = run_case(false, 1).expect_err("selecting 1/0 branch must fault");
    assert!(err.contains("zero"), "unexpected fault message: {err}");
}
