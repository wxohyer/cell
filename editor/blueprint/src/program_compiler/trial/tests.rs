use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::ProjectDomainAdapter;

fn fixture() -> (BlueprintDefinition, GraphId, ExportId, SourceOwner) {
    let mut ids = SequenceIdGenerator::new(89_000_000);
    let asset: db::AssetId = ids.generate();
    let project: db::ProjectId = ids.generate();
    let document = crate::decode_program(
        &crate::BlueprintProjectAdapter::new()
            .create_document(asset)
            .unwrap(),
    )
    .unwrap();
    let mut definition = document.attachment.inline_definition().unwrap().clone();
    let graph = ids.generate();
    let export = ids.generate();
    definition.graphs.push(GraphDefinition {
        id: graph,
        name: "Unfinished".into(),
        locals: vec![],
        data: GraphData::default(),
    });
    definition.interfaces.push(InterfaceDeclaration {
        id: export,
        name: "Unfinished".into(),
        kind: InterfaceKind::Function,
        purity: FunctionPurity::Impure,
        visibility: InterfaceVisibility::Private,
        inputs: vec![],
        outputs: vec![PortDeclaration {
            id: ids.generate(),
            name: "answer".into(),
            data_type: PinType::Integer,
        }],
        graph: Some(graph),
        variable: None,
        event: None,
    });
    crate::function_layout::initialize_function(&mut definition, export).unwrap();
    let owner = SourceOwner {
        project: project.into_raw(),
        resource: asset.into_raw(),
        definition: definition.id,
    };
    (definition, document.main_graph, export, owner)
}

fn compile(
    definition: &BlueprintDefinition,
    graph: GraphId,
    owner: SourceOwner,
) -> Result<CompiledProgram, ProgramCompileError> {
    crate::compile_definition(CompileDefinitionInput {
        owner,
        definition,
        source: blueprint::DefinitionSourceKey {
            resource: blueprint::FrozenResourceRef {
                project: owner.project,
                resource: owner.resource,
                kind: blueprint::ResourceKind::Blueprint,
                version: blueprint::ResourceVersion::Author {
                    project_revision: 1,
                    document_revision: 1,
                    fingerprint: [7; 32],
                },
            },
            definition: owner.definition,
        },
        imports: &BTreeMap::new(),
        required_bindings: &BTreeMap::new(),
        host_specs: &[],
        library_catalog: &[],
        module: CompileModuleKind::Blueprint { main_graph: graph },
    })
}

#[test]
fn uncalled_incomplete_function_does_not_block_entry_trial_or_modify_author_data() {
    let (definition, graph, _, owner) = fixture();
    let before = definition.clone();
    assert!(compile(&definition, graph, owner).is_err());
    let trial = trial_definition(&definition, graph, None).unwrap();
    let program = compile(&trial, graph, owner).unwrap();
    assert_eq!(program.graphs.len(), 1);
    assert!(program.graphs.contains_key(&graph));
    assert!(program.function_purities.is_empty());
    assert_eq!(definition, before);
}

#[test]
fn called_incomplete_function_reports_function_node_and_pin_names() {
    let (mut definition, graph, export, owner) = fixture();
    let mut ids = SequenceIdGenerator::new(90_000_000);
    let mut call = NodeData::new(ids.generate(), NodeTemplate::CallFunction);
    call.property = NodeProperty::Export(Some(export));
    call.dynamic_pins =
        blueprint_definition::node_signature(&definition, graph, &call, &[]).unwrap();
    call.pins = call.dynamic_pins.iter().map(|_| ids.generate()).collect();
    let data = &mut definition
        .graphs
        .iter_mut()
        .find(|item| item.id == graph)
        .unwrap()
        .data;
    let entry = &data.nodes[0];
    data.connections.push(ConnectionData {
        from_node: entry.id,
        from_pin: entry.pins[0],
        to_node: call.id,
        to_pin: call.pins[0],
    });
    data.nodes.push(call);
    let trial = trial_definition(&definition, graph, None).unwrap();
    let error = compile(&trial, graph, owner).unwrap_err();
    let message = error.describe(&trial);
    assert!(message.contains("函数“Unfinished”"));
    assert!(message.contains("节点“函数返回：Unfinished”"));
    assert!(message.contains("引脚“answer”未连接"));
}
