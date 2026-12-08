//! Execution acceptance for the extraction planner. Deliberately independent of
//! frontend wiring and Project transaction integration owned by the main worker.
use blueprint::*;
#[path = "support/current.rs"]
mod current;
use blueprint_definition::{NodeId as AuthorNodeId, NodeTemplate as T, *};
use blueprint_editor::program_compiler::{self, CompileDefinitionInput, CompileModuleKind};
use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator};
use current::fixture_source;
use std::{collections::BTreeMap, sync::Arc};

use blueprint_editor::extraction::*;

struct Fixture {
    ids: SequenceIdGenerator,
    def: BlueprintDefinition,
    graph: GraphId,
    begin: AuthorNodeId,
    owner: SourceOwner,
}
impl Fixture {
    fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(76_000_000);
        let mut def = BlueprintDefinition::new(ids.generate());
        let graph = ids.generate();
        let begin = NodeData::new(ids.generate(), T::BeginPlay);
        let begin_id = begin.id;
        let mut data = GraphData::default();
        data.push_node(begin, [0., 0.]);
        def.graphs.push(GraphDefinition {
            id: graph,
            name: "Main".into(),
            locals: vec![],
            data,
        });
        let event = ids.generate();
        def.main_event_graph = Some(graph);
        def.events.push(EventDeclaration {
            id: event,
            name: "Ready".into(),
            parameters: vec![],
            host_event: Some("blueprint.ready".into()),
            entry: Some(begin_id),
        });
        def.handlers.push(EventHandlerDeclaration {
            id: ids.generate(),
            event,
            graph,
            entry: begin_id,
            target: None,
            host_event: "blueprint.ready".into(),
        });
        let owner = SourceOwner {
            project: ids.next_raw(),
            resource: ids.next_raw(),
            definition: def.id,
        };
        Self {
            ids,
            def,
            graph,
            begin: begin_id,
            owner,
        }
    }
    fn add(&mut self, template: T, property: Option<NodeProperty>) -> AuthorNodeId {
        let mut n = NodeData::new(self.ids.generate(), template);
        if let Some(p) = property {
            n.property = p;
        }
        if template.has_dynamic_signature() {
            n.dynamic_pins = node_signature(
                &self.def,
                self.graph,
                &n,
                &program_compiler::host_signatures(&builtin_operation_specs()).unwrap(),
            )
            .unwrap();
            n.pins = n.dynamic_pins.iter().map(|_| self.ids.generate()).collect();
        }
        let id = n.id;
        let x = self.def.graph(self.graph).unwrap().nodes.len() as f32 * 180.;
        self.def.graphs[0].data.push_node(n, [x, 30.]);
        id
    }
    fn wire(&mut self, a: AuthorNodeId, out: &str, b: AuthorNodeId, input: &str) {
        let edge = ConnectionData {
            from_node: a,
            from_pin: pin(&self.def, self.graph, a, out),
            to_node: b,
            to_pin: pin(&self.def, self.graph, b, input),
        };
        self.def.graphs[0].data.connections.push(edge);
    }
    fn extract(
        &self,
        nodes: &[AuthorNodeId],
        mode: ExtractionMode,
    ) -> Result<ExtractionPlan, ExtractionError> {
        extract_function(
            &self.def,
            &ExtractionRequest {
                graph: self.graph,
                nodes: nodes.to_vec(),
                name: "Extracted".into(),
                kind: if mode == ExtractionMode::Task {
                    InterfaceKind::Task
                } else {
                    InterfaceKind::Function
                },
                pure: mode == ExtractionMode::PureFunction,
            },
            &builtin_operation_specs(),
        )
    }
    fn compile(&self, def: &BlueprintDefinition) -> Arc<CompiledProgram> {
        Arc::new(
            program_compiler::compile_definition(CompileDefinitionInput {
                library_catalog: &[],
                owner: self.owner,
                definition: def,
                source: fixture_source(self.owner),
                imports: &BTreeMap::new(),
                required_bindings: &BTreeMap::new(),
                host_specs: &builtin_operation_specs(),
                module: CompileModuleKind::Blueprint {
                    main_graph: self.graph,
                },
            })
            .unwrap(),
        )
    }
    fn invoke(
        &mut self,
        def: &BlueprintDefinition,
        host: &mut TestHost,
        delay: bool,
    ) -> Vec<String> {
        let program = self.compile(def);
        let key = program.startup[0];
        let run = self.ids.generate();
        let owner = OwnerHandle {
            run,
            owner: self.ids.generate(),
            generation: 1,
        };
        let scope = InvocationScope {
            run,
            owner,
            instance: InstanceHandle {
                owner,
                instance: self.ids.generate(),
                generation: 1,
            },
            invocation: self.ids.generate(),
            task: self.ids.generate(),
        };
        let mut invocation = ProgramInvocation::new(
            program,
            key,
            scope,
            NamedValues::new(),
            ExecutionLimits::default(),
        )
        .unwrap();
        let mut states = Vec::new();
        for _ in 0..30 {
            match invocation.step(host, 4096).state {
                InvocationState::Completed(_) => {
                    states.push("completed".into());
                    return states;
                }
                InvocationState::Suspended(Suspension::Delay(duration)) if delay => {
                    states.push(format!("delay:{duration:?}"));
                    // The read must happen after resume, including in a child Task frame.
                    if let Some((variable, value)) = host.on_resume.clone() {
                        host.values.insert(variable, value);
                        host.epoch += 1;
                    }
                    invocation.resume(ResumePayload::DelayElapsed).unwrap();
                }
                InvocationState::Yielded => {
                    states.push("yield".into());
                }
                other => panic!("unexpected execution state: {other:?}"),
            }
        }
        panic!("invocation did not finish");
    }
}
fn pin(def: &BlueprintDefinition, graph: GraphId, id: AuthorNodeId, key: &str) -> BlueprintPinId {
    let n = def
        .graph(graph)
        .unwrap()
        .nodes
        .iter()
        .find(|n| n.id == id)
        .unwrap();
    n.pins[(0..n.pin_count())
        .find(|i| n.pin(*i).unwrap().id.as_ref() == key)
        .unwrap()]
}
#[derive(Default)]
struct TestHost {
    values: BTreeMap<VariableId, Value>,
    trace: Vec<String>,
    epoch: u64,
    on_resume: Option<(VariableId, Value)>,
}
impl Host for TestHost {
    fn variable_get(&mut self, _: &InvocationScope, id: VariableId) -> Result<Value, String> {
        let value = self.values.get(&id).cloned().ok_or("missing variable")?;
        self.trace.push(format!("get:{id}:{value:?}"));
        Ok(value)
    }
    fn variable_set(
        &mut self,
        _: &InvocationScope,
        id: VariableId,
        value: Value,
    ) -> Result<(), String> {
        self.trace.push(format!("set:{id}:{value:?}"));
        self.values.insert(id, value);
        self.epoch += 1;
        Ok(())
    }
    fn self_value(&mut self, scope: &InvocationScope) -> Result<Value, String> {
        Ok(Value::Handle(RuntimeHandle::Instance(scope.instance)))
    }
    fn operation_spec(&self, operation: HostOperation) -> Option<HostOperationSpec> {
        builtin_operation_specs()
            .into_iter()
            .find(|s| s.operation == operation)
    }
    fn state_epoch(&self, _: &InvocationScope) -> u64 {
        self.epoch
    }
    fn query(
        &mut self,
        _: &InvocationScope,
        _: &EffectCallId,
        _: HostOperation,
        _: HostValues,
    ) -> Result<HostValues, String> {
        Err("unused query".into())
    }
    fn command(
        &mut self,
        _: &InvocationScope,
        _: &EffectCallId,
        _: HostOperation,
        _: HostValues,
    ) -> Result<HostValues, String> {
        Err("unused command".into())
    }
    fn begin_task(
        &mut self,
        _: &InvocationScope,
        _: &EffectCallId,
        _: HostOperation,
        _: HostValues,
    ) -> Result<HostTaskHandle, String> {
        Err("unused task".into())
    }
    fn publish_messages(
        &mut self,
        _: &InvocationScope,
        _: &EffectCallId,
        messages: Vec<RuntimeMessage>,
    ) -> Result<(), String> {
        self.trace.extend(
            messages
                .into_iter()
                .map(|m| format!("print:{:?}:{}", m.channel, m.text)),
        );
        Ok(())
    }
}

#[test]
fn automatic_extraction_names_survive_consecutive_author_commands() {
    use blueprint_editor::author_commands::{BlueprintAuthorPlan, BlueprintEditKind};
    use blueprint_editor::{
        BlueprintEditor, StandaloneBehaviorHost, behavior::apply_behavior_request,
    };

    let mut f = Fixture::new();
    let first = f.add(T::Float, Some(NodeProperty::Float(1.)));
    let second = f.add(T::Float, Some(NodeProperty::Float(2.)));
    let sum = f.add(T::Add, None);
    f.wire(first, "value", sum, "a");
    f.wire(second, "value", sum, "b");
    let asset = db::AssetId::from_raw(f.owner.resource);
    let graph = GraphTarget::Definition {
        definition: f.def.id,
        graph: f.graph,
    };
    let mut body = EmbeddedBehavior {
        definition: f.def,
        slot: BehaviorSlot::default(),
    };
    for (revision, (node, expected_name)) in [(first, "新函数"), (second, "新函数 2")]
        .into_iter()
        .enumerate()
    {
        let editor =
            BlueprintEditor::from_graph_data(body.definition.graph(f.graph).unwrap()).unwrap();
        let plan = BlueprintAuthorPlan::from_kind_for_graph(
            asset,
            graph,
            &editor,
            BlueprintEditKind::ExtractFunction {
                nodes: vec![node],
                name: None,
                task: false,
                pure: true,
            },
        )
        .unwrap()
        .unwrap();
        let command = cell_semantics::SemanticActionRequest {
            request_id: f.ids.generate(),
            target: plan.target,
            operation: plan.operation.parse().unwrap(),
            arguments: plan.arguments,
            expected_revision: Some(revision as u64),
            dry_run: false,
        };
        if revision == 1 {
            let mut duplicate = command.clone();
            duplicate.arguments.insert(
                "behavior.name".parse().unwrap(),
                cell_semantics::SemanticValue::Text("新函数".into()),
            );
            assert!(
                apply_behavior_request(
                    asset.into_raw(),
                    revision as u64,
                    Some(&body),
                    &duplicate,
                    &StandaloneBehaviorHost,
                )
                .is_err()
            );
        }
        body = apply_behavior_request(
            asset.into_raw(),
            revision as u64,
            Some(&body),
            &command,
            &StandaloneBehaviorHost,
        )
        .unwrap()
        .behavior
        .unwrap();
        let interface = body.definition.interfaces.last().unwrap();
        assert_eq!(interface.name, expected_name);
        let extracted = body
            .definition
            .graphs
            .iter()
            .find(|graph| Some(graph.id) == interface.graph)
            .unwrap();
        assert_eq!(extracted.name, expected_name);
    }
}

#[test]
fn pure_boundary_parameters_and_fanout_execute_identically_and_move_ids() {
    let mut f = Fixture::new();
    let a = f.add(T::Float, Some(NodeProperty::Float(3.)));
    let b = f.add(T::Float, Some(NodeProperty::Float(4.)));
    let sum = f.add(T::Add, None);
    let product = f.add(T::Multiply, None);
    let print_a = f.add(T::PrintString, None);
    let print_b = f.add(T::PrintString, None);
    f.wire(a, "value", sum, "a");
    f.wire(b, "value", sum, "b");
    f.wire(sum, "result", product, "a");
    f.wire(a, "value", product, "b");
    f.wire(f.begin, "then", print_a, "exec");
    f.wire(print_a, "then", print_b, "exec");
    f.wire(sum, "result", print_a, "value");
    f.wire(product, "result", print_b, "value");
    let old = f.def.clone();
    let old_pins = f
        .def
        .graph(f.graph)
        .unwrap()
        .nodes
        .iter()
        .find(|n| n.id == sum)
        .unwrap()
        .pins
        .clone();
    let plan = f
        .extract(&[sum, product], ExtractionMode::PureFunction)
        .unwrap();
    assert_eq!(f.def, old);
    assert_eq!(plan.inputs.len(), 2); // a fans out, but has one parameter.
    assert_eq!(plan.outputs.len(), 2);
    assert_eq!(
        plan.id_map.nodes[&(f.graph, sum)],
        (plan.extracted_graph, sum)
    );
    assert_eq!(
        plan.definition
            .graph(plan.extracted_graph)
            .unwrap()
            .nodes
            .iter()
            .find(|n| n.id == sum)
            .unwrap()
            .pins,
        old_pins
    );
    for p in old_pins {
        assert_eq!(
            plan.id_map.pins[&(f.graph, sum, p)],
            (plan.extracted_graph, sum, p)
        );
    }
    let mut before = TestHost::default();
    let mut after = TestHost::default();
    assert_eq!(
        f.invoke(&old, &mut before, false),
        f.invoke(&plan.definition, &mut after, false)
    );
    assert_eq!(before.trace, after.trace);
    assert!(after.trace.iter().any(|t| t.ends_with(":7")));
    assert!(after.trace.iter().any(|t| t.ends_with(":21")));
    let bytes = serde_json::to_vec(&plan.definition).unwrap();
    let reopened: BlueprintDefinition = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(reopened, plan.definition);
    reopened.validate(Default::default()).unwrap();
    let mut reopened_host = TestHost::default();
    f.invoke(&reopened, &mut reopened_host, false);
    assert_eq!(after.trace, reopened_host.trace);
}

fn impure_fixture() -> (Fixture, Vec<AuthorNodeId>, VariableId) {
    let mut f = Fixture::new();
    let variable = f.ids.generate();
    f.def.variables.push(VariableDeclaration {
        id: variable,
        name: "counter".into(),
        data_type: PinType::Number,
        default: AuthorValue::Number(1.),
    });
    let read = f.add(T::GetVariable, Some(NodeProperty::Variable(Some(variable))));
    let one = f.add(T::Float, Some(NodeProperty::Float(1.)));
    let sum = f.add(T::Add, None);
    let set = f.add(T::SetVariable, Some(NodeProperty::Variable(Some(variable))));
    let print = f.add(T::PrintString, None);
    f.wire(f.begin, "then", set, "exec");
    f.wire(set, "then", print, "exec");
    f.wire(read, "out", sum, "a");
    f.wire(one, "value", sum, "b");
    f.wire(sum, "result", set, "value");
    f.wire(set, "out", print, "value");
    (f, vec![read, one, sum, set], variable)
}

#[test]
fn impure_preserves_read_write_order_and_effect_output() {
    let (mut f, selected, variable) = impure_fixture();
    let old = f.def.clone();
    let plan = f
        .extract(&selected, ExtractionMode::ImpureFunction)
        .unwrap();
    let mut before = TestHost {
        values: BTreeMap::from([(variable, Value::Float(1.))]),
        ..Default::default()
    };
    let mut after = TestHost {
        values: before.values.clone(),
        ..Default::default()
    };
    assert_eq!(
        f.invoke(&old, &mut before, false),
        f.invoke(&plan.definition, &mut after, false)
    );
    assert_eq!(before.trace, after.trace);
    assert_eq!(before.values, after.values);
    assert_eq!(after.values[&variable], Value::Float(2.));
    assert_eq!(plan.outputs.len(), 1);
    assert_eq!(plan.clone().into_candidate(&old).unwrap(), plan.definition);
    let mut stale = old.clone();
    stale.graphs[0].name = "Changed".into();
    assert_eq!(
        plan.into_candidate(&stale).unwrap_err().code,
        ExtractionErrorCode::StaleBaseline
    );
}

#[test]
fn task_preserves_delay_resume_and_late_variable_read() {
    let (mut f, mut selected, variable) = impure_fixture();
    let set = *selected.last().unwrap();
    let delay = f.add(T::Delay, Some(NodeProperty::Duration(0.25)));
    f.def.graphs[0]
        .data
        .connections
        .retain(|e| !(e.from_node == f.begin && e.to_node == set));
    f.wire(f.begin, "then", delay, "exec");
    f.wire(delay, "completed", set, "exec");
    selected.push(delay);
    let old = f.def.clone();
    assert_eq!(
        f.extract(&selected, ExtractionMode::ImpureFunction)
            .unwrap_err()
            .code,
        ExtractionErrorCode::RequiresTask
    );
    let plan = f.extract(&selected, ExtractionMode::Task).unwrap();
    let mut before = TestHost {
        values: BTreeMap::from([(variable, Value::Float(1.))]),
        on_resume: Some((variable, Value::Float(9.))),
        ..Default::default()
    };
    let mut after = TestHost {
        values: before.values.clone(),
        on_resume: before.on_resume.clone(),
        ..Default::default()
    };
    assert_eq!(
        f.invoke(&old, &mut before, true),
        f.invoke(&plan.definition, &mut after, true)
    );
    assert_eq!(before.trace, after.trace);
    assert_eq!(after.values[&variable], Value::Float(10.));
}

#[test]
fn branch_with_uniform_continuation_executes_both_paths_and_terminal_branches() {
    for condition in [true, false] {
        for terminal in [true, false] {
            let mut f = Fixture::new();
            let branch = f.add(T::Branch, Some(NodeProperty::Boolean(condition)));
            let yes = f.add(
                T::PrintString,
                Some(NodeProperty::PrintString(PrintStringProperty {
                    text: "yes".into(),
                    ..Default::default()
                })),
            );
            let no = f.add(
                T::PrintString,
                Some(NodeProperty::PrintString(PrintStringProperty {
                    text: "no".into(),
                    ..Default::default()
                })),
            );
            f.wire(f.begin, "then", branch, "exec");
            f.wire(branch, "true", yes, "exec");
            f.wire(branch, "false", no, "exec");
            if !terminal {
                let tail = f.add(T::PrintString, None);
                f.wire(yes, "then", tail, "exec");
                f.wire(no, "then", tail, "exec");
            }
            let old = f.def.clone();
            let plan = f
                .extract(&[branch, yes, no], ExtractionMode::ImpureFunction)
                .unwrap();
            let mut before = TestHost::default();
            let mut after = TestHost::default();
            f.invoke(&old, &mut before, false);
            f.invoke(&plan.definition, &mut after, false);
            assert_eq!(before.trace, after.trace);
            assert!(after.trace.iter().any(|m| m.ends_with(if condition {
                ":yes"
            } else {
                ":no"
            })));
        }
    }
}

#[test]
fn collapsed_group_moves_members_geometry_annotations_and_internal_routes() {
    let (mut f, selected, _) = impure_fixture();
    let group = f.ids.generate();
    let child = f.ids.generate();
    let comment = f.ids.generate();
    let route = f.ids.generate();
    let data = &mut f.def.graphs[0].data;
    data.presentation.groups.insert(
        group,
        CollapsedGroup {
            id: group,
            title: "Increment".into(),
            members: selected.clone(),
            parent: None,
            position: [500., 200.],
            size: [220., 120.],
        },
    );
    data.presentation.groups.insert(
        child,
        CollapsedGroup {
            id: child,
            title: "Nested".into(),
            members: vec![selected[0]],
            parent: Some(group),
            position: [600., 100.],
            size: [100., 100.],
        },
    );
    data.presentation.comments.insert(
        comment,
        CommentBox {
            id: comment,
            title: "Moved".into(),
            members: selected.clone(),
            position: [0., 0.],
            size: [300., 100.],
            color: [1.; 4],
        },
    );
    let connection = data
        .connections
        .iter()
        .find(|e| selected.contains(&e.from_node) && selected.contains(&e.to_node))
        .unwrap()
        .clone();
    data.presentation.routes.insert(
        route,
        WireRoute {
            id: route,
            connection,
            points: vec![[25., 60.]],
            name: Some("internal".into()),
        },
    );
    let before = data.presentation.nodes.clone();
    let plan = extract_selection(
        &f.def,
        f.graph,
        &ExtractionSelection::CollapsedGroup(group),
        "Extracted",
        ExtractionMode::ImpureFunction,
        &builtin_operation_specs(),
    )
    .unwrap();
    let caller = plan.definition.graph(f.graph).unwrap();
    let callee = plan.definition.graph(plan.extracted_graph).unwrap();
    assert_eq!(
        caller.presentation.nodes[&plan.call_node].position,
        [500., 200.]
    );
    assert!(!caller.presentation.groups.contains_key(&group));
    assert_eq!(callee.presentation.groups[&child].parent, None);
    assert!(callee.presentation.comments.contains_key(&comment));
    assert!(callee.presentation.routes.contains_key(&route));
    for id in selected {
        assert_eq!(callee.presentation.nodes[&id], before[&id]);
    }
}

#[test]
fn rejects_external_mutable_reads_and_outputs_without_mutation() {
    let (mut f, selected, _) = impure_fixture();
    let old = f.def.clone();
    assert_eq!(
        f.extract(&selected[1..], ExtractionMode::ImpureFunction)
            .unwrap_err()
            .code,
        ExtractionErrorCode::EvaluationTiming
    );
    assert_eq!(f.def, old);
    let print = f
        .def
        .graph(f.graph)
        .unwrap()
        .nodes
        .iter()
        .find(|n| n.template == T::PrintString)
        .unwrap()
        .id;
    let sum = selected[2];
    let input = pin(&f.def, f.graph, print, "value");
    f.def.graphs[0]
        .data
        .connections
        .retain(|e| e.to_pin != input);
    f.wire(sum, "result", print, "value");
    let old = f.def.clone();
    assert_eq!(
        f.extract(&selected, ExtractionMode::ImpureFunction)
            .unwrap_err()
            .code,
        ExtractionErrorCode::EvaluationTiming
    );
    assert_eq!(f.def, old);
}

#[test]
fn rejects_local_capture_cycles_multiple_entry_and_nonuniform_exit() {
    let mut f = Fixture::new();
    let local = f.ids.generate();
    f.def.graphs[0].locals.push(LocalVariableDeclaration {
        id: local,
        name: "local".into(),
        data_type: PinType::Number,
        default: AuthorValue::Number(0.),
    });
    let write = f.add(T::SetLocal, Some(NodeProperty::Local(Some(local))));
    f.wire(f.begin, "then", write, "exec");
    assert_eq!(
        f.extract(&[write], ExtractionMode::ImpureFunction)
            .unwrap_err()
            .code,
        ExtractionErrorCode::LocalCapture
    );
    let mut f = Fixture::new();
    let branch = f.add(T::Branch, None);
    let a = f.add(T::PrintString, None);
    let b = f.add(T::PrintString, None);
    f.wire(f.begin, "then", branch, "exec");
    f.wire(branch, "true", a, "exec");
    f.wire(branch, "false", b, "exec");
    assert_eq!(
        f.extract(&[a, b], ExtractionMode::ImpureFunction)
            .unwrap_err()
            .code,
        ExtractionErrorCode::ControlBoundary
    );
    assert_eq!(
        f.extract(&[branch], ExtractionMode::ImpureFunction)
            .unwrap_err()
            .code,
        ExtractionErrorCode::ControlBoundary
    );
    f.wire(a, "then", branch, "exec");
    assert_eq!(
        f.extract(&[branch, b], ExtractionMode::ImpureFunction)
            .unwrap_err()
            .code,
        ExtractionErrorCode::ControlBoundary
    );
    let old = f.def.clone();
    assert_eq!(
        f.extract(&[f.begin], ExtractionMode::ImpureFunction)
            .unwrap_err()
            .code,
        ExtractionErrorCode::Unsupported
    );
    assert_eq!(f.def, old);
}

#[test]
fn rejects_sequence_extraction_that_would_return_after_the_first_output() {
    let mut f = Fixture::new();
    let sequence = f.add(T::Sequence, None);
    f.wire(f.begin, "then", sequence, "exec");
    let before = f.def.clone();
    for mode in [ExtractionMode::ImpureFunction, ExtractionMode::Task] {
        assert_eq!(
            f.extract(&[sequence], mode).unwrap_err().code,
            ExtractionErrorCode::Unsupported
        );
    }
    assert_eq!(before, f.def);
}

#[test]
fn rejects_conditional_effect_result_and_consumer_bypass() {
    let mut f = Fixture::new();
    let variable = f.ids.generate();
    f.def.variables.push(VariableDeclaration {
        id: variable,
        name: "value".into(),
        data_type: PinType::Number,
        default: AuthorValue::Number(0.),
    });
    let branch = f.add(T::Branch, None);
    let set = f.add(T::SetVariable, Some(NodeProperty::Variable(Some(variable))));
    let no = f.add(T::PrintString, None);
    let tail = f.add(T::PrintString, None);
    f.wire(f.begin, "then", branch, "exec");
    f.wire(branch, "true", set, "exec");
    f.wire(branch, "false", no, "exec");
    f.wire(set, "then", tail, "exec");
    f.wire(no, "then", tail, "exec");
    f.wire(set, "out", tail, "value");
    assert_eq!(
        f.extract(&[branch, set, no], ExtractionMode::ImpureFunction)
            .unwrap_err()
            .code,
        ExtractionErrorCode::EvaluationTiming
    );
}

#[test]
fn rejects_empty_duplicate_missing_selection_name_and_bad_mode() {
    let f = Fixture::new();
    for nodes in [
        vec![],
        vec![f.begin, f.begin],
        vec![cell_id::SystemIdGenerator.generate()],
    ] {
        assert_eq!(
            f.extract(&nodes, ExtractionMode::PureFunction)
                .unwrap_err()
                .code,
            ExtractionErrorCode::InvalidSelection
        );
    }
    let req = ExtractionRequest {
        graph: f.graph,
        nodes: vec![f.begin],
        name: "Main".into(),
        kind: InterfaceKind::Function,
        pure: false,
    };
    assert_eq!(
        extract_function(&f.def, &req, &[]).unwrap_err().code,
        ExtractionErrorCode::InvalidName
    );
    let req = ExtractionRequest {
        kind: InterfaceKind::Task,
        pure: true,
        ..req
    };
    assert_eq!(
        extract_function(&f.def, &req, &[]).unwrap_err().code,
        ExtractionErrorCode::Unsupported
    );
}

#[test]
fn closed_pure_slice_and_same_pin_flow_fan_in_execute_identically() {
    let mut f = Fixture::new();
    let a = f.add(T::Float, Some(NodeProperty::Float(2.)));
    let b = f.add(T::Float, Some(NodeProperty::Float(5.)));
    let sum = f.add(T::Add, None);
    let print = f.add(T::PrintString, None);
    f.wire(a, "value", sum, "a");
    f.wire(b, "value", sum, "b");
    f.wire(f.begin, "then", print, "exec");
    f.wire(sum, "result", print, "value");
    let old = f.def.clone();
    let plan = f
        .extract(&[a, b, sum], ExtractionMode::PureFunction)
        .unwrap();
    assert!(plan.inputs.is_empty());
    let mut before = TestHost::default();
    let mut after = TestHost::default();
    f.invoke(&old, &mut before, false);
    f.invoke(&plan.definition, &mut after, false);
    assert_eq!(before.trace, after.trace);
    for condition in [false, true] {
        let mut f = Fixture::new();
        let branch = f.add(T::Branch, Some(NodeProperty::Boolean(condition)));
        let a = f.add(T::PrintString, None);
        let b = f.add(T::PrintString, None);
        let tail = f.add(T::PrintString, None);
        f.wire(f.begin, "then", branch, "exec");
        f.wire(branch, "true", a, "exec");
        f.wire(branch, "false", b, "exec");
        f.wire(a, "then", tail, "exec");
        f.wire(b, "then", tail, "exec");
        let old = f.def.clone();
        let plan = f.extract(&[tail], ExtractionMode::ImpureFunction).unwrap();
        let mut before = TestHost::default();
        let mut after = TestHost::default();
        f.invoke(&old, &mut before, false);
        f.invoke(&plan.definition, &mut after, false);
        assert_eq!(before.trace, after.trace);
    }
}

#[test]
fn rejects_internal_control_cycle_and_mixed_terminal_exit_without_mutation() {
    let mut f = Fixture::new();
    let branch = f.add(T::Branch, None);
    let a = f.add(T::PrintString, None);
    let b = f.add(T::PrintString, None);
    f.wire(f.begin, "then", branch, "exec");
    f.wire(branch, "true", a, "exec");
    f.wire(branch, "false", b, "exec");
    let old = f.def.clone();
    assert_eq!(
        f.extract(&[branch, a], ExtractionMode::ImpureFunction)
            .unwrap_err()
            .code,
        ExtractionErrorCode::ControlBoundary
    );
    assert_eq!(f.def, old);
    f.wire(a, "then", branch, "exec");
    let old = f.def.clone();
    assert_eq!(
        f.extract(&[branch, a, b], ExtractionMode::Task)
            .unwrap_err()
            .code,
        ExtractionErrorCode::ControlBoundary
    );
    assert_eq!(f.def, old);
}

#[test]
fn rejects_effect_output_consumer_before_call_and_frozen_host_catalog_mismatch() {
    let (mut f, selected, _) = impure_fixture();
    let set = *selected.last().unwrap();
    let early = f.add(T::PrintString, None);
    let begin = f.begin;
    f.def.graphs[0]
        .data
        .connections
        .retain(|e| e.from_node != begin);
    f.wire(begin, "then", early, "exec");
    f.wire(early, "then", set, "exec");
    f.wire(set, "out", early, "value");
    let old = f.def.clone();
    assert_eq!(
        f.extract(&selected, ExtractionMode::ImpureFunction)
            .unwrap_err()
            .code,
        ExtractionErrorCode::EvaluationTiming
    );
    assert_eq!(f.def, old);
    let mut specs = builtin_operation_specs();
    specs[0].version = 0;
    let req = ExtractionRequest {
        graph: f.graph,
        nodes: selected,
        name: "Extracted".into(),
        kind: InterfaceKind::Function,
        pure: false,
    };
    assert_eq!(
        extract_function(&f.def, &req, &specs).unwrap_err().code,
        ExtractionErrorCode::Signature
    );
    assert_eq!(f.def, old);
}

#[test]
fn repeated_reads_after_two_writes_preserve_epoch_order() {
    let (mut f, mut selected, variable) = impure_fixture();
    let first = *selected.last().unwrap();
    let sum = selected[2];
    let tail = f
        .def
        .graph(f.graph)
        .unwrap()
        .nodes
        .iter()
        .find(|n| n.template == T::PrintString)
        .unwrap()
        .id;
    let second = f.add(T::SetVariable, Some(NodeProperty::Variable(Some(variable))));
    let tail_value = pin(&f.def, f.graph, tail, "value");
    f.def.graphs[0]
        .data
        .connections
        .retain(|e| !(e.from_node == first && e.to_node == tail) && e.to_pin != tail_value);
    f.wire(first, "then", second, "exec");
    f.wire(second, "then", tail, "exec");
    f.wire(sum, "result", second, "value");
    f.wire(second, "out", tail, "value");
    selected.push(second);
    let old = f.def.clone();
    let plan = f
        .extract(&selected, ExtractionMode::ImpureFunction)
        .unwrap();
    let mut before = TestHost {
        values: BTreeMap::from([(variable, Value::Float(1.))]),
        ..Default::default()
    };
    let mut after = TestHost {
        values: before.values.clone(),
        ..Default::default()
    };
    f.invoke(&old, &mut before, false);
    f.invoke(&plan.definition, &mut after, false);
    assert_eq!(before.trace, after.trace);
    assert_eq!(after.values[&variable], Value::Float(3.));
    assert_eq!(
        after.trace.iter().filter(|s| s.starts_with("get:")).count(),
        2
    );
}
