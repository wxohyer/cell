//! Regression fixtures use only pure definitions and the runtime, never an editor.
use super::*;
use crate::program_compiler::graph_run_definition;
use blueprint::{DefinitionSourceKey, FrozenResourceRef, ResourceVersion, SourceOwner};
use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator};
use std::collections::BTreeMap;

const PRINT_COLOR: [f32; 4] = [0.25, 0.5, 0.75, 0.375];

fn fixture() -> (BlueprintDefinition, SourceOwner, DefinitionSourceKey) {
    let mut ids = SequenceIdGenerator::new(98_100_000);
    let mut definition = BlueprintDefinition::new(ids.generate());
    let graph = ids.generate();
    let event = ids.generate();
    let begin = NodeData::new(ids.generate(), NodeTemplate::BeginPlay);
    let mut print = NodeData::new(ids.generate(), NodeTemplate::PrintString);
    if let NodeProperty::PrintString(settings) = &mut print.property {
        settings.text = "pure compiler output".into();
        settings.color = blueprint_definition::PrintStringColor::Rgba(PRINT_COLOR);
    }
    let edge = ConnectionData {
        from_node: begin.id,
        from_pin: begin.pins[0],
        to_node: print.id,
        to_pin: print.pins[0],
    };
    definition.main_event_graph = Some(graph);
    definition.events.push(EventDeclaration {
        id: event,
        name: "Ready".into(),
        host_event: Some("blueprint.ready".into()),
        entry: Some(begin.id),
        parameters: vec![],
    });
    definition.handlers.push(EventHandlerDeclaration {
        id: ids.generate(),
        event,
        graph,
        entry: begin.id,
        target: None,
        host_event: "blueprint.ready".into(),
    });
    definition.graphs.push(GraphDefinition {
        id: graph,
        name: "Main".into(),
        locals: vec![],
        data: GraphData {
            nodes: vec![begin, print],
            connections: vec![edge],
            presentation: Default::default(),
        },
    });
    let owner = SourceOwner {
        project: ids.next_raw(),
        resource: ids.next_raw(),
        definition: definition.id,
    };
    let source = DefinitionSourceKey {
        definition: definition.id,
        resource: FrozenResourceRef {
            project: owner.project,
            resource: owner.resource,
            kind: blueprint::ResourceKind::Blueprint,
            version: ResourceVersion::Author {
                project_revision: 1,
                document_revision: 1,
                fingerprint: [3; 32],
            },
        },
    };
    (definition, owner, source)
}

fn compile(
    definition: &BlueprintDefinition,
    owner: SourceOwner,
    source: DefinitionSourceKey,
) -> Result<blueprint::CompiledProgram, ProgramCompileError> {
    compile_definition(CompileDefinitionInput {
        owner,
        source,
        definition,
        module: CompileModuleKind::Blueprint {
            main_graph: definition.main_event_graph.unwrap(),
        },
        required_bindings: &BTreeMap::new(),
        imports: &BTreeMap::new(),
        host_specs: &[],
        library_catalog: &[],
    })
}

#[derive(Default)]
struct MessageCaptureHost {
    console_messages: Vec<String>,
    screen_colors: Vec<[f32; 4]>,
    screen_keys: Vec<Option<String>>,
}
impl blueprint::Host for MessageCaptureHost {
    fn state_epoch(&self, _: &blueprint::InvocationScope) -> u64 {
        0
    }
    fn variable_get(
        &mut self,
        _: &blueprint::InvocationScope,
        _: VariableId,
    ) -> Result<blueprint::Value, String> {
        Err("unused".into())
    }
    fn variable_set(
        &mut self,
        _: &blueprint::InvocationScope,
        _: VariableId,
        _: blueprint::Value,
    ) -> Result<(), String> {
        Err("unused".into())
    }
    fn self_value(&mut self, _: &blueprint::InvocationScope) -> Result<blueprint::Value, String> {
        Err("unused".into())
    }
    fn operation_spec(
        &self,
        _: blueprint_definition::HostOperation,
    ) -> Option<blueprint::HostOperationSpec> {
        None
    }
    fn emit_event(
        &mut self,
        _: &blueprint::InvocationScope,
        _: &blueprint::EffectCallId,
        _: EventId,
        _: blueprint::InstanceHandle,
        _: blueprint::NamedValues,
    ) -> Result<(), String> {
        Err("unused".into())
    }
    fn query(
        &mut self,
        _: &blueprint::InvocationScope,
        _: &blueprint::EffectCallId,
        _: blueprint_definition::HostOperation,
        _: blueprint::HostValues,
    ) -> Result<blueprint::HostValues, String> {
        Err("unused".into())
    }
    fn command(
        &mut self,
        _: &blueprint::InvocationScope,
        _: &blueprint::EffectCallId,
        _: blueprint_definition::HostOperation,
        _: blueprint::HostValues,
    ) -> Result<blueprint::HostValues, String> {
        Err("unused".into())
    }
    fn begin_task(
        &mut self,
        _: &blueprint::InvocationScope,
        _: &blueprint::EffectCallId,
        _: blueprint_definition::HostOperation,
        _: blueprint::HostValues,
    ) -> Result<blueprint::HostTaskHandle, String> {
        Err("unused".into())
    }
    fn publish_messages(
        &mut self,
        _: &blueprint::InvocationScope,
        _: &blueprint::EffectCallId,
        messages: Vec<blueprint::RuntimeMessage>,
    ) -> Result<(), String> {
        for message in messages {
            match message.channel {
                blueprint::RuntimeMessageChannel::Console => {
                    self.console_messages.push(message.text);
                }
                blueprint::RuntimeMessageChannel::Screen => {
                    self.screen_colors.push(message.color);
                    self.screen_keys.push(message.key);
                }
            }
        }
        Ok(())
    }
}

fn run_startup_vm(
    program: blueprint::CompiledProgram,
) -> (blueprint::StepResult, MessageCaptureHost) {
    let entry = program.startup[0];
    run_vm(std::sync::Arc::new(program), entry)
}

fn run_vm(
    program: std::sync::Arc<blueprint::CompiledProgram>,
    entry: blueprint::EntryKey,
) -> (blueprint::StepResult, MessageCaptureHost) {
    let mut ids = SequenceIdGenerator::new(98_500_000);
    let run = ids.generate();
    let owner = blueprint::OwnerHandle {
        run,
        owner: ids.generate(),
        generation: 1,
    };
    let instance = blueprint::InstanceHandle {
        owner,
        instance: ids.generate(),
        generation: 1,
    };
    let scope = blueprint::InvocationScope {
        run,
        owner,
        instance,
        invocation: ids.generate(),
        task: ids.generate(),
    };
    let mut vm = blueprint::ProgramInvocation::new(
        program,
        entry,
        scope,
        blueprint::NamedValues::new(),
        blueprint::ExecutionLimits::default(),
    )
    .unwrap();
    let mut host = MessageCaptureHost::default();
    let result = vm.step(&mut host, 1024);
    (result, host)
}

#[test]
fn pure_compiler_emits_executable_startup_without_author_mutation() {
    let (definition, owner, source) = fixture();
    let original = definition.clone();
    let program = compile(&definition, owner, source).unwrap();
    assert_eq!(definition, original);
    assert_eq!(program.startup.len(), 1);
    let (result, host) = run_startup_vm(program);
    assert!(matches!(
        result.state,
        blueprint::InvocationState::Completed(_)
    ));
    assert_eq!(host.console_messages, ["pure compiler output"]);
    assert_eq!(host.screen_colors, [PRINT_COLOR]);
}

#[test]
fn full_and_trial_execution_use_defaults_when_a_connected_source_is_disabled() {
    let (mut definition, owner, source) = fixture();
    let graph = definition.main_event_graph.unwrap();
    let mut ids = SequenceIdGenerator::new(98_400_000);
    let mut literal = NodeData::new(ids.generate(), NodeTemplate::String);
    literal.property = NodeProperty::Text("wired input".into());
    let data = &mut definition.graphs[0].data;
    let print = &data.nodes[1];
    data.connections.push(ConnectionData {
        from_node: literal.id,
        from_pin: literal.pins[0],
        to_node: print.id,
        to_pin: print.pins[1],
    });
    data.nodes.push(literal);

    for (enabled, expected) in [(true, "wired input"), (false, "pure compiler output")] {
        definition.graphs[0].data.nodes.last_mut().unwrap().enabled = enabled;
        let trial = trial_definition(&definition, graph, None).unwrap();
        for (mode, input) in [("full", &definition), ("trial", &trial)] {
            let program = compile(input, owner, source).unwrap();
            let (result, host) = run_startup_vm(program);
            assert!(
                matches!(result.state, blueprint::InvocationState::Completed(_)),
                "{mode}, enabled={enabled}"
            );
            assert_eq!(
                host.console_messages,
                [expected],
                "{mode}, enabled={enabled}"
            );
        }
    }
}

fn add_input_handler(
    definition: &mut BlueprintDefinition,
    ids: &mut SequenceIdGenerator,
    node: NodeId,
    binding: BlueprintInputEvent,
) {
    let event = ids.generate();
    definition.events.push(EventDeclaration {
        id: event,
        name: binding.label(),
        entry: Some(node),
        host_event: Some(binding.host_event()),
        parameters: Vec::new(),
    });
    definition.handlers.push(EventHandlerDeclaration {
        id: ids.generate(),
        event,
        graph: definition.main_event_graph.unwrap(),
        entry: node,
        target: None,
        host_event: binding.host_event(),
    });
}

#[test]
fn input_event_compiles_both_phases_with_shared_key_and_authored_sources() {
    for input in [
        BlueprintInput::Keyboard(BlueprintKey::Space),
        BlueprintInput::Mouse(BlueprintMouseButton::Secondary),
    ] {
        let (mut definition, owner, source) = fixture();
        let graph = definition.main_event_graph.unwrap();
        let mut ids = SequenceIdGenerator::new(98_600_000);
        let node = NodeData::new(ids.generate(), NodeTemplate::InputEvent);
        let phases = [BlueprintInputPhase::Pressed, BlueprintInputPhase::Released];
        let modifiers = BlueprintInputModifiers {
            control: true,
            ..Default::default()
        };
        for (index, phase) in phases.into_iter().enumerate() {
            add_input_handler(
                &mut definition,
                &mut ids,
                node.id,
                BlueprintInputEvent {
                    input,
                    phase,
                    modifiers,
                },
            );
            let mut print = NodeData::new(ids.generate(), NodeTemplate::PrintString);
            if let NodeProperty::PrintString(settings) = &mut print.property {
                settings.text = phase.label().into();
            }
            let data = &mut definition.graphs[0].data;
            for (from, to) in [(index, 0), (2, 6)] {
                data.connections.push(ConnectionData {
                    from_node: node.id,
                    from_pin: node.pins[from],
                    to_node: print.id,
                    to_pin: print.pins[to],
                });
            }
            data.nodes.push(print);
        }
        definition.graphs[0].data.nodes.push(node.clone());
        let once = trial_definition(&definition, graph, Some(node.id)).unwrap();
        assert_eq!(once.graphs[0].data.nodes.len(), 2);
        assert!(compile(&once, owner, source).is_ok());
        let trial = graph_run_definition(&definition, graph, Some(node.id)).unwrap();
        for definition in [&definition, &trial] {
            let program = std::sync::Arc::new(compile(definition, owner, source).unwrap());
            let authored_sites = program.debug_sites();
            assert_eq!(
                authored_sites
                    .iter()
                    .filter(|site| site.source.node == Some(node.id))
                    .count(),
                2
            );
            let key_source = program
                .sources
                .pins
                .values()
                .find(|location| location.pin == Some(node.pins[2]))
                .unwrap();
            assert_eq!(key_source.node, Some(node.id));
            assert_eq!(program.startup.len(), 1);
            for (index, phase) in phases.into_iter().enumerate() {
                let binding = BlueprintInputEvent {
                    input,
                    phase,
                    modifiers,
                };
                let route = program
                    .handlers
                    .iter()
                    .find(|handler| handler.host_event == binding.host_event())
                    .unwrap();
                let entry = &program.entries[&route.entry];
                assert!(entry.inputs.is_empty());
                assert_eq!(
                    program.sources.pins[&(graph, entry.node.clone(), "then".into())].pin,
                    Some(node.pins[index])
                );
                let (result, host) = run_vm(program.clone(), route.entry);
                assert!(matches!(
                    result.state,
                    blueprint::InvocationState::Completed(_)
                ));
                assert_eq!(host.console_messages, [phase.label()]);
                assert_eq!(host.screen_keys, [Some(input.id().into())]);
            }
        }
    }
}

#[test]
fn trial_preserves_input_binding_for_key_dependency_and_full_compile_skips_disabled_input() {
    let (mut definition, owner, source) = fixture();
    let mut ids = SequenceIdGenerator::new(98_700_000);
    let graph = definition.main_event_graph.unwrap();
    let ready = definition.handlers[0].entry;
    let node = NodeData::new(ids.generate(), NodeTemplate::InputEvent);
    let input = BlueprintInput::Keyboard(BlueprintKey::A);
    for phase in [BlueprintInputPhase::Pressed, BlueprintInputPhase::Released] {
        add_input_handler(
            &mut definition,
            &mut ids,
            node.id,
            BlueprintInputEvent {
                input,
                phase,
                modifiers: Default::default(),
            },
        );
    }
    let data = &mut definition.graphs[0].data;
    let print = &data.nodes[1];
    data.connections.push(ConnectionData {
        from_node: node.id,
        from_pin: node.pins[2],
        to_node: print.id,
        to_pin: print.pins[6],
    });
    data.nodes.push(node);

    let trial = trial_definition(&definition, graph, Some(ready)).unwrap();
    let program = compile(&trial, owner, source).unwrap();
    let (result, host) = run_startup_vm(program);
    assert!(matches!(
        result.state,
        blueprint::InvocationState::Completed(_)
    ));
    assert_eq!(host.screen_keys, [Some(input.id().into())]);

    definition.graphs[0].data.nodes.last_mut().unwrap().enabled = false;
    let trial = graph_run_definition(&definition, graph, None).unwrap();
    for definition in [&definition, &trial] {
        let program = compile(definition, owner, source).unwrap();
        assert_eq!(program.handlers.len(), 1);
        assert_eq!(program.handlers[0].host_event, "blueprint.ready");
        let (result, host) = run_startup_vm(program);
        assert!(matches!(
            result.state,
            blueprint::InvocationState::Completed(_)
        ));
        assert_eq!(host.screen_keys, [None]);
    }
}

#[test]
fn disabled_legacy_input_keeps_ready_executable_in_full_and_trial_compiles() {
    let (mut definition, owner, source) = fixture();
    let graph = definition.main_event_graph.unwrap();
    let mut ids = SequenceIdGenerator::new(98_750_000);
    let mut node = NodeData::new(ids.generate(), NodeTemplate::BeginPlay);
    node.enabled = false;
    let entry = node.id;
    definition.graphs[0].data.nodes.push(node);
    add_input_handler(
        &mut definition,
        &mut ids,
        entry,
        BlueprintInputEvent {
            input: BlueprintInput::Mouse(BlueprintMouseButton::Primary),
            phase: BlueprintInputPhase::Released,
            modifiers: Default::default(),
        },
    );

    let graph_trial = graph_run_definition(&definition, graph, None).unwrap();
    let one_shot = trial_definition(&definition, graph, None).unwrap();
    for input in [&definition, &graph_trial, &one_shot] {
        let program = compile(input, owner, source).unwrap();
        assert_eq!(program.handlers.len(), 1);
        assert_eq!(program.handlers[0].host_event, "blueprint.ready");
        let (result, host) = run_startup_vm(program);
        assert!(matches!(result.state, blueprint::InvocationState::Completed(_)));
        assert_eq!(host.console_messages, ["pure compiler output"]);
    }
    assert!(trial_definition(&definition, graph, Some(entry)).is_err());
}

#[test]
fn legacy_released_input_keeps_its_single_entry_and_output() {
    let (mut definition, owner, source) = fixture();
    let graph = definition.main_event_graph.unwrap();
    let original = definition.handlers.pop().unwrap();
    definition.events.clear();
    let binding = BlueprintInputEvent {
        input: BlueprintInput::Mouse(BlueprintMouseButton::Primary),
        phase: BlueprintInputPhase::Released,
        modifiers: Default::default(),
    };
    let mut ids = SequenceIdGenerator::new(98_800_000);
    add_input_handler(&mut definition, &mut ids, original.entry, binding);
    let trial = graph_run_definition(&definition, graph, None).unwrap();
    let program = std::sync::Arc::new(compile(&trial, owner, source).unwrap());
    assert!(program.startup.is_empty());
    assert_eq!(program.handlers.len(), 1);
    let route = &program.handlers[0];
    assert_eq!(route.host_event, binding.host_event());
    assert_eq!(
        program.entries[&route.entry].node,
        format!("editor_{}", original.entry)
    );
    let (result, host) = run_vm(program.clone(), route.entry);
    assert!(matches!(
        result.state,
        blueprint::InvocationState::Completed(_)
    ));
    assert_eq!(host.console_messages, ["pure compiler output"]);
}

#[test]
fn foreach_body_participates_in_synchronous_function_cycle_validation() {
    let (mut definition, owner, source) = fixture();
    let mut ids = SequenceIdGenerator::new(98_500_000);
    let graph = ids.generate();
    let export = ids.generate();
    let ty = ids.generate();
    definition.types.push(TypeDeclaration {
        id: ty,
        name: "Numbers".into(),
        body: TypeDeclarationKind::Array {
            element: PinType::Number,
            max_items: 1,
            element_numeric: None,
        },
    });
    definition.interfaces.push(InterfaceDeclaration {
        id: export,
        name: "Iterate".into(),
        kind: InterfaceKind::Function,
        purity: FunctionPurity::Impure,
        visibility: InterfaceVisibility::Private,
        inputs: vec![
            PortDeclaration {
                id: ids.generate(),
                name: "item".into(),
                data_type: PinType::Number,
            },
            PortDeclaration {
                id: ids.generate(),
                name: "index".into(),
                data_type: PinType::Integer,
            },
        ],
        outputs: vec![],
        graph: Some(graph),
        variable: None,
        event: None,
    });
    let mut entry = NodeData::new(ids.generate(), NodeTemplate::FunctionEntry);
    entry.property = NodeProperty::Export(Some(export));
    let mut array = NodeData::new(ids.generate(), NodeTemplate::ArrayMake);
    array.property = NodeProperty::Collection(CollectionProperty {
        ty: Some(PinType::NamedType(ty)),
        count: 1,
        ..Default::default()
    });
    let mut each = NodeData::new(ids.generate(), NodeTemplate::ForEach);
    each.property = NodeProperty::Collection(CollectionProperty {
        ty: Some(PinType::NamedType(ty)),
        body: Some(export),
        ..Default::default()
    });
    let mut return_node = NodeData::new(ids.generate(), NodeTemplate::Return);
    return_node.property = NodeProperty::Export(Some(export));
    for node in [&mut entry, &mut array, &mut each, &mut return_node] {
        node.dynamic_pins = node_signature(&definition, graph, node, &[]).unwrap();
        node.pins = node.dynamic_pins.iter().map(|_| ids.generate()).collect();
    }
    let value = NodeData::new(ids.generate(), NodeTemplate::Float);
    let pin = |node: &NodeData, name: &str| {
        let index = (0..node.pin_count())
            .find(|&i| node.pin(i).unwrap().id.as_ref() == name)
            .unwrap();
        node.pins[index]
    };
    let edge = |from: &NodeData, output, to: &NodeData, input| ConnectionData {
        from_node: from.id,
        from_pin: pin(from, output),
        to_node: to.id,
        to_pin: pin(to, input),
    };
    let connections = vec![
        edge(&entry, "then", &each, "exec"),
        edge(&each, "completed", &return_node, "exec"),
        edge(&value, "value", &array, "item0"),
        edge(&array, "out", &each, "array"),
    ];
    definition.graphs.push(GraphDefinition {
        id: graph,
        name: "Iterate".into(),
        locals: vec![],
        data: GraphData {
            nodes: vec![entry, return_node, array, value, each],
            connections,
            presentation: Default::default(),
        },
    });

    let error = compile(&definition, owner, source).unwrap_err();
    assert_eq!(error.graph, Some(graph));
    assert_eq!(
        error.node,
        Some(definition.graphs[1].data.nodes.last().unwrap().id)
    );
    assert!(error.message.contains("Iterate → Iterate"));
    definition.graphs[1].data.nodes.last_mut().unwrap().enabled = false;
    compile(&definition, owner, source).unwrap();
}

#[test]
fn presentation_does_not_change_executable_logic_or_exact_source() {
    let (mut definition, owner, source) = fixture();
    let baseline = compile(&definition, owner, source).unwrap();
    let node = definition.graphs[0].data.nodes[1].id;
    definition.graphs[0].data.presentation.nodes.insert(
        node,
        NodePresentation {
            position: [1345., -20.],
            size: [260., 170.],
        },
    );
    let changed = compile(&definition, owner, source).unwrap();
    // Graph/Node PartialEq compares keyed contents rather than randomized map order.
    assert_eq!(baseline.graphs, changed.graphs);
    assert_eq!(baseline.startup, changed.startup);
    assert_eq!(baseline.definition_source, changed.definition_source);
}

#[test]
fn ordinary_invalid_property_keeps_its_node_identity() {
    let mut ids = SequenceIdGenerator::new(98_200_000);
    let mut node = NodeData::new(ids.generate(), NodeTemplate::Integer);
    node.property = NodeProperty::Boolean(true);
    assert_eq!(
        node_lowering::runtime_kind_for_node(&node).unwrap_err(),
        node_lowering::CompileError::InvalidProperty(node.id),
    );
}

#[test]
fn nominal_types_still_require_exact_frozen_source_context() {
    let mut ids = SequenceIdGenerator::new(98_300_000);
    assert!(program_compiler::runtime_type(PinType::NamedType(ids.generate())).is_err());
    let (definition, mut owner, source) = fixture();
    owner.definition = ids.generate();
    assert_eq!(
        compile(&definition, owner, source).unwrap_err().message,
        "source owner definition mismatch"
    );
}

#[test]
fn flow_nodes_compile_through_the_authored_graph_and_preserve_control_inputs() {
    let (mut definition, owner, source) = fixture();
    let mut ids = SequenceIdGenerator::new(99_340_000);
    let graph = &mut definition.graphs[0].data;
    let begin = graph.nodes[0].id;
    let print = graph.nodes[1].id;
    graph.connections.clear();
    let templates = [
        NodeTemplate::SwitchOnInt,
        NodeTemplate::SwitchOnString,
        NodeTemplate::DoN,
        NodeTemplate::DoOnce,
        NodeTemplate::FlipFlop,
        NodeTemplate::ForLoop,
        NodeTemplate::ForLoopWithBreak,
        NodeTemplate::Gate,
        NodeTemplate::MultiGate,
        NodeTemplate::Sequence,
        NodeTemplate::WhileLoop,
    ];
    let nodes = templates.map(|template| NodeData::new(ids.generate(), template));
    let gate = nodes[7].id;
    let sequence = nodes[9].id;
    graph.nodes.extend(nodes);
    let pin = |node_id: NodeId, role: &str| {
        let node = graph.nodes.iter().find(|node| node.id == node_id).unwrap();
        let index = (0..node.pin_count())
            .find(|&i| node.pin(i).unwrap().id == role)
            .unwrap();
        node.pins[index]
    };
    let edges = [
        (begin, "then", sequence, "exec"),
        (sequence, "out_0", gate, "open"),
        (sequence, "out_1", gate, "exec"),
        (gate, "exit", print, "exec"),
    ]
    .map(|(from_node, from, to_node, to)| ConnectionData {
        from_node,
        from_pin: pin(from_node, from),
        to_node,
        to_pin: pin(to_node, to),
    });
    graph.connections.extend(edges);
    let program = compile(&definition, owner, source).unwrap();
    let compiled = &program.graphs[&definition.main_event_graph.unwrap()];
    assert_eq!(
        compiled.nodes.values()
            .filter(|n| matches!(n.kind, blueprint::NodeKind::FlowControl(_)))
            .count(),
        templates.len(),
    );
    let sequence_id = format!("editor_{sequence}");
    assert_eq!(compiled.nodes[&sequence_id].execution_input_pins["out_0"], "open");
    let (step, host) = run_startup_vm(program);
    assert!(matches!(step.state, blueprint::InvocationState::Completed(_)));
    assert_eq!(host.console_messages, ["pure compiler output"]);

    // 禁用序列后其所有出入边均不参与编译，作者图仍保留接线。
    let node = definition.graphs[0]
        .data
        .nodes
        .iter_mut()
        .find(|node| node.id == sequence)
        .unwrap();
    node.enabled = false;
    let disabled = compile(&definition, owner, source).unwrap();
    let compiled = &disabled.graphs[&definition.main_event_graph.unwrap()];
    assert!(!compiled.nodes.contains_key(&sequence_id));
    assert!(compiled.nodes[&format!("editor_{begin}")].execution_outputs.is_empty());
    assert!(run_startup_vm(disabled).1.console_messages.is_empty());
    assert_eq!(definition.graphs[0].data.connections.len(), 4);
}

#[test]
fn timeline_lowers_with_typed_pins_and_a_zero_new_time_default() {
    let (mut definition, owner, source) = fixture();
    let graph = definition.main_event_graph.unwrap();
    let mut ids = SequenceIdGenerator::new(98_900_000);
    let timeline = NodeData::new(ids.generate(), NodeTemplate::Timeline);
    let id = format!("editor_{}", timeline.id);
    definition.graphs[0].data.nodes.push(timeline);

    let program = compile(&definition, owner, source).unwrap();
    let graph = &program.graphs[&graph];
    let node = &graph.nodes[&id];
    let blueprint::NodeKind::Timeline(def) = &node.kind else {
        panic!("Timeline was not lowered");
    };
    assert_eq!(def.length, 5.0);
    assert_eq!(def.tracks.len(), 1);
    assert_eq!(node.input_types["new_time"], blueprint::ValueType::Float);
    assert_eq!(node.output_types["direction"], blueprint::ValueType::Name);
    assert_eq!(node.output_types["track_0"], blueprint::ValueType::Float);
    let (input, _) = &node.inputs["new_time"];
    assert!(matches!(
        &graph.nodes[input].kind,
        blueprint::NodeKind::Const { value: blueprint::Value::Float(value) } if *value == 0.0
    ));
}

#[test]
fn timeline_executes_play_update_event_and_finished_in_the_vm() {
    let (mut definition, owner, source) = fixture();
    let mut ids = SequenceIdGenerator::new(98_950_000);
    let mut timeline = NodeData::new(ids.generate(), NodeTemplate::Timeline);
    let tl_def = blueprint_definition::TimelineDefinition {
        length: 0.05,
        use_last_keyframe: false,
        auto_play: false,
        looping: false,
        ignore_time_dilation: false,
        tracks: vec![
            blueprint_definition::TimelineTrack {
                id: "track_0".into(),
                name: "Alpha".into(),
                kind: blueprint_definition::TimelineTrackKind::Float {
                    keys: vec![
                        blueprint_definition::TimelineFloatKey::linear(0.0, 0.0),
                        blueprint_definition::TimelineFloatKey::linear(0.05, 1.0),
                    ],
                },
            },
            blueprint_definition::TimelineTrack {
                id: "track_1".into(),
                name: "MidEvent".into(),
                kind: blueprint_definition::TimelineTrackKind::Event {
                    keys: vec![blueprint_definition::TimelineEventKey { time: 0.025 }],
                },
            },
        ],
    };
    let tl_source = tl_def.encode();
    timeline.property = NodeProperty::Text(tl_source.clone());
    timeline.dynamic_pins = blueprint_definition::timeline_signature(&tl_source)
        .unwrap()
        .emit()
        .unwrap();
    timeline.pins = (0..timeline.dynamic_pins.len())
        .map(|_| ids.generate())
        .collect();

    let mut print_event = NodeData::new(ids.generate(), NodeTemplate::PrintString);
    if let NodeProperty::PrintString(settings) = &mut print_event.property {
        settings.text = "mid_event".into();
    }
    let mut print_finished = NodeData::new(ids.generate(), NodeTemplate::PrintString);
    if let NodeProperty::PrintString(settings) = &mut print_finished.property {
        settings.text = "finished".into();
    }

    let pin = |node: &NodeData, role: &str| {
        let index = (0..node.pin_count())
            .find(|&i| node.pin(i).unwrap().id.as_ref() == role)
            .unwrap();
        node.pins[index]
    };

    let data = &mut definition.graphs[0].data;
    let begin = data.nodes[0].clone();
    let print_update = data.nodes[1].clone();
    data.connections.clear();
    data.connections.extend([
        ConnectionData {
            from_node: begin.id,
            from_pin: pin(&begin, "then"),
            to_node: timeline.id,
            to_pin: pin(&timeline, "play_from_start"),
        },
        ConnectionData {
            from_node: timeline.id,
            from_pin: pin(&timeline, "update"),
            to_node: print_update.id,
            to_pin: pin(&print_update, "exec"),
        },
        ConnectionData {
            from_node: timeline.id,
            from_pin: pin(&timeline, "track_0"),
            to_node: print_update.id,
            to_pin: pin(&print_update, "value"),
        },
        ConnectionData {
            from_node: timeline.id,
            from_pin: pin(&timeline, "track_1"),
            to_node: print_event.id,
            to_pin: pin(&print_event, "exec"),
        },
        ConnectionData {
            from_node: timeline.id,
            from_pin: pin(&timeline, "finished"),
            to_node: print_finished.id,
            to_pin: pin(&print_finished, "exec"),
        },
    ]);
    data.nodes.extend([timeline, print_event, print_finished]);

    let program = std::sync::Arc::new(compile(&definition, owner, source).unwrap());
    let entry = program.startup[0];
    let mut run_ids = SequenceIdGenerator::new(98_500_000);
    let run = run_ids.generate();
    let owner_handle = blueprint::OwnerHandle {
        run,
        owner: run_ids.generate(),
        generation: 1,
    };
    let instance = blueprint::InstanceHandle {
        owner: owner_handle,
        instance: run_ids.generate(),
        generation: 1,
    };
    let scope = blueprint::InvocationScope {
        run,
        owner: owner_handle,
        instance,
        invocation: run_ids.generate(),
        task: run_ids.generate(),
    };
    let mut vm = blueprint::ProgramInvocation::new(
        program,
        entry,
        scope,
        blueprint::NamedValues::new(),
        blueprint::ExecutionLimits::default(),
    )
    .unwrap();
    let mut host = MessageCaptureHost::default();
    let mut steps = 0;
    loop {
        let step = vm.step(&mut host, 1024);
        steps += 1;
        assert!(steps < 64, "timeline did not finish in bounded steps");
        match step.state {
            blueprint::InvocationState::Completed(_) => break,
            blueprint::InvocationState::Suspended(blueprint::Suspension::Delay(_)) => {
                vm.resume(blueprint::ResumePayload::DelayElapsed).unwrap();
            }
            other => panic!("unexpected timeline state: {other:?}"),
        }
    }
    assert!(host.console_messages.iter().any(|m| m == "0"));
    assert!(host.console_messages.iter().any(|m| m == "mid_event"));
    assert!(host.console_messages.iter().any(|m| m == "1"));
    assert_eq!(host.console_messages.last().map(String::as_str), Some("finished"));
}

#[test]
fn math_expression_compiles_with_connected_and_default_inputs() {
    let (mut definition, owner, source) = fixture();
    let mut ids = SequenceIdGenerator::new(98_960_000);
    let mut x = NodeData::new(ids.generate(), NodeTemplate::Float);
    x.property = NodeProperty::Float(3.0);
    let mut math = NodeData::new(ids.generate(), NodeTemplate::MathExpression);
    let expr = blueprint_definition::MathExpression::parse("(1 + x) * 2 + y").unwrap();
    math.property = NodeProperty::Text(expr.source().into());
    math.dynamic_pins = expr.pin_definitions();
    math.pins = (0..math.dynamic_pins.len()).map(|_| ids.generate()).collect();
    let data = &mut definition.graphs[0].data;
    let print = &data.nodes[1];
    // 仅连接 x（索引 0），y（索引 1）保持未连接由编译器补默认值 0.0，结果输出为索引 2。
    data.connections.extend([
        ConnectionData {
            from_node: x.id,
            from_pin: x.pins[0],
            to_node: math.id,
            to_pin: math.pins[0],
        },
        ConnectionData {
            from_node: math.id,
            from_pin: math.pins[2],
            to_node: print.id,
            to_pin: print.pins[1],
        },
    ]);
    data.nodes.extend([x, math]);

    let (result, host) = run_startup_vm(compile(&definition, owner, source).unwrap());
    assert!(matches!(result.state, blueprint::InvocationState::Completed(_)));
    assert_eq!(host.console_messages, ["8"]);
}

#[test]
fn embedded_hosts_compile_timeline_math_expression_and_flow_control_identically() {
    let cases = [
        (
            "blueprint.ready",
            blueprint::ResourceKind::Blueprint,
            None,
        ),
        ("ui.mount", blueprint::ResourceKind::Ui, Some(CompileModuleKind::Ui)),
        (
            "scene.ready",
            blueprint::ResourceKind::Scene,
            Some(CompileModuleKind::Scene),
        ),
        (
            "prefab.ready",
            blueprint::ResourceKind::Prefab,
            Some(CompileModuleKind::Prefab),
        ),
    ];

    for (host_event, resource_kind, explicit_module) in cases {
        let (mut definition, owner, mut source) = fixture();
        source.resource.kind = resource_kind;
        definition.events[0].host_event = Some(host_event.into());
        definition.handlers[0].host_event = host_event.into();

        let mut ids = SequenceIdGenerator::new(98_970_000);
        let sequence = NodeData::new(ids.generate(), NodeTemplate::Sequence);
        let do_n = NodeData::new(ids.generate(), NodeTemplate::DoN);
        let switch_int = NodeData::new(ids.generate(), NodeTemplate::SwitchOnInt);
        let timeline = NodeData::new(ids.generate(), NodeTemplate::Timeline);
        let mut math = NodeData::new(ids.generate(), NodeTemplate::MathExpression);
        let expr = blueprint_definition::MathExpression::parse("a * 2 + 1").unwrap();
        math.property = NodeProperty::Text(expr.source().into());
        math.dynamic_pins = expr.pin_definitions();
        math.pins = (0..math.dynamic_pins.len()).map(|_| ids.generate()).collect();

        let data = &mut definition.graphs[0].data;
        let begin = data.nodes[0].clone();
        let print = data.nodes[1].clone();
        data.connections.clear();
        data.connections.extend([
            ConnectionData {
                from_node: begin.id,
                from_pin: begin.pins[0],
                to_node: sequence.id,
                to_pin: sequence.pins[0],
            },
            ConnectionData {
                from_node: sequence.id,
                from_pin: sequence.pins[1],
                to_node: timeline.id,
                to_pin: timeline.pins[0],
            },
            ConnectionData {
                from_node: math.id,
                from_pin: math.pins[1],
                to_node: print.id,
                to_pin: print.pins[1],
            },
            ConnectionData {
                from_node: sequence.id,
                from_pin: sequence.pins[2],
                to_node: print.id,
                to_pin: print.pins[0],
            },
        ]);
        data.nodes.extend([sequence, do_n, switch_int, timeline, math]);

        let module = explicit_module.unwrap_or(CompileModuleKind::Blueprint {
            main_graph: definition.main_event_graph.unwrap(),
        });
        let program = compile_definition(CompileDefinitionInput {
            owner,
            source,
            definition: &definition,
            module,
            required_bindings: &BTreeMap::new(),
            imports: &BTreeMap::new(),
            host_specs: &[],
            library_catalog: &[],
        })
        .unwrap_or_else(|err| panic!("host {host_event} failed to compile: {err}"));

        assert_eq!(program.startup.len(), 1, "host {host_event} startup");
        let compiled = &program.graphs[&definition.main_event_graph.unwrap()];
        assert!(
            compiled
                .nodes
                .values()
                .any(|node| matches!(node.kind, blueprint::NodeKind::Timeline(_))),
            "host {host_event} missing Timeline"
        );
        assert!(
            compiled
                .nodes
                .values()
                .any(|node| matches!(node.kind, blueprint::NodeKind::MathExpression(_))),
            "host {host_event} missing MathExpression"
        );
        assert_eq!(
            compiled
                .nodes
                .values()
                .filter(|node| matches!(node.kind, blueprint::NodeKind::FlowControl(_)))
                .count(),
            3,
            "host {host_event} flow control node count"
        );
    }
}

#[test]
fn deep_function_cycle_allows_recursion_but_rejects_a_command_in_the_middle() {
    use crate::program_compiler::validate_sync_entries;
    let mut ids = SequenceIdGenerator::new(99_000_000);
    let mut def = BlueprintDefinition::new(ids.generate());
    let exports: Vec<ExportId> = (0..2048).map(|_| ids.generate()).collect();
    for (i, &id) in exports.iter().enumerate() {
        let graph = ids.generate();
        let name = format!("Chain{i}");
        def.interfaces.push(InterfaceDeclaration {
            id,
            name: name.clone(),
            graph: Some(graph),
            kind: InterfaceKind::Function,
            purity: FunctionPurity::Impure,
            visibility: InterfaceVisibility::Private,
            inputs: vec![],
            outputs: vec![],
            variable: None,
            event: None,
        });
        let mut call = NodeData::new(ids.generate(), NodeTemplate::CallFunction);
        call.property = NodeProperty::Export(Some(exports[(i + 1) % exports.len()]));
        def.graphs.push(GraphDefinition {
            id: graph,
            name,
            locals: vec![],
            data: GraphData {
                nodes: vec![call],
                ..Default::default()
            },
        });
    }
    validate_sync_entries(&def).unwrap();
    def.interfaces[1024].kind = InterfaceKind::Command;
    let error = validate_sync_entries(&def).unwrap_err();
    assert_eq!(error.graph, Some(def.graphs[1023].id));
    assert_eq!(error.node, Some(def.graphs[1023].data.nodes[0].id));
    assert!(error.message.contains("Chain1023 → Chain1024"));
    def.graphs.last_mut().unwrap().data.nodes[0].enabled = false;
    validate_sync_entries(&def).unwrap();
}
