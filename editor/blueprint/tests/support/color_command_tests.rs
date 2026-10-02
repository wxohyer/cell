//! Formal color/vector author commands, including persistence and rollback.
use super::*;

#[test]
fn color_and_vector_numeric_lists_are_atomic_typed_commands_and_preserve_saved_values() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        for kind in ["blueprint.data.color", "blueprint.data.vector"] {
            let revision = f
                .session
                .state()
                .working_copies
                .get(&f.asset)
                .map_or(0, |copy| copy.revision);
            let command = f.semantic_request(
                reference(f.asset, "blueprint.graph", "graph/main"),
                "blueprint.node_create",
                BTreeMap::from([
                    (
                        name("blueprint.node_kind"),
                        SemanticValue::Text(kind.into()),
                    ),
                    (name("blueprint.position_x"), SemanticValue::Number(20.)),
                    (name("blueprint.position_y"), SemanticValue::Number(40.)),
                ]),
                revision,
            );
            f.execute(command).await;
        }
        let adapter = BlueprintProjectAdapter::new();
        let original = adapter
            .decode(&f.session.state().working_copies[&f.asset].bytes)
            .unwrap();
        let color = original
            .nodes
            .iter()
            .find(|node| node.template == NodeTemplate::Color)
            .unwrap()
            .id;
        let vector = original
            .nodes
            .iter()
            .find(|node| node.template == NodeTemplate::Vector)
            .unwrap()
            .id;
        let values = [
            (color, vec![0.12345679, 0.2, 0.3, 0.5]),
            (vector, vec![1.25, -2.5, 3.75]),
        ];
        for (node, value) in values {
            let history = f.session.history_state().undo_len;
            let revision = f.session.state().working_copies[&f.asset].revision;
            let command = f.semantic_request(
                reference(
                    f.asset,
                    "blueprint.node",
                    &format!("graph/main/node/{node}"),
                ),
                "blueprint.property_set",
                BTreeMap::from([
                    (
                        name("blueprint.property_name"),
                        SemanticValue::Text("blueprint.value".into()),
                    ),
                    (
                        name("blueprint.property_value"),
                        SemanticValue::List(value.into_iter().map(SemanticValue::Number).collect()),
                    ),
                ]),
                revision,
            );
            f.execute(command).await;
            assert_eq!(f.session.history_state().undo_len, history + 1);
        }
        let changed = adapter
            .decode(&f.session.state().working_copies[&f.asset].bytes)
            .unwrap();
        assert_eq!(
            changed.node(color).unwrap().property,
            blueprint_editor::NodeProperty::Color([0.12345679, 0.2, 0.3, 0.5])
        );
        assert_eq!(
            changed.node(vector).unwrap().property,
            blueprint_editor::NodeProperty::Vector([1.25, -2.5, 3.75])
        );
        assert_eq!(
            changed.node(color).unwrap().pin_id(0),
            original.node(color).unwrap().pin_id(0)
        );
        let before = f.session.state().working_copies[&f.asset].clone();
        let history = f.session.history_state().undo_len;
        for invalid in [
            vec![0., 0., 0.],
            vec![1.1, 0., 0., 1.],
            vec![0., 0., 0., -0.1],
        ] {
            let command = f.semantic_request(
                reference(
                    f.asset,
                    "blueprint.node",
                    &format!("graph/main/node/{color}"),
                ),
                "blueprint.property_set",
                BTreeMap::from([
                    (
                        name("blueprint.property_name"),
                        SemanticValue::Text("blueprint.value".into()),
                    ),
                    (
                        name("blueprint.property_value"),
                        SemanticValue::List(
                            invalid.into_iter().map(SemanticValue::Number).collect(),
                        ),
                    ),
                ]),
                before.revision,
            );
            let request = f.project_request(command);
            assert_ne!(
                f.session.execute(&request).await.status,
                ProjectCommandStatus::Applied
            );
            assert_eq!(f.session.state().working_copies[&f.asset], before);
            assert_eq!(f.session.history_state().undo_len, history);
        }
        f.execute(ProjectCommand::Undo).await;
        assert_eq!(
            adapter
                .decode(&f.session.state().working_copies[&f.asset].bytes)
                .unwrap()
                .node(vector)
                .unwrap()
                .property,
            original.node(vector).unwrap().property
        );
        f.execute(ProjectCommand::Redo).await;
        assert_eq!(
            adapter
                .decode(&f.session.state().working_copies[&f.asset].bytes)
                .unwrap()
                .node(vector)
                .unwrap()
                .property,
            changed.node(vector).unwrap().property
        );
        f.execute(ProjectCommand::CommitWorkingCopy {
            asset: f.asset,
            message: "保存颜色常量".into(),
        })
        .await;
        let asset = f.asset;
        let storage = f.session.into_storage();
        let mut reopened = ProjectResourceSession::open(
            storage,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(30_000),
            Default::default(),
        )
        .await
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(BlueprintProjectAdapter::new()))
            .unwrap();
        let loaded = adapter
            .decode(&reopened.state().working_copies[&asset].bytes)
            .unwrap();
        assert_eq!(
            loaded.node(color).unwrap().property,
            changed.node(color).unwrap().property
        );
        assert_eq!(
            loaded.node(vector).unwrap().property,
            changed.node(vector).unwrap().property
        );
        assert_eq!(
            loaded.node(color).unwrap().pin_id(0),
            original.node(color).unwrap().pin_id(0)
        );
    });
}

#[test]
fn existing_color_output_compiles_to_print_color_without_alpha_quantization_or_log() {
    use blueprint::{ExecutionContext, Executor, FlowExecution, FlowStatus};
    use blueprint_editor::{BlueprintEditor, NodeProperty};
    let mut editor = BlueprintEditor::new();
    let entry = editor.add_node(NodeTemplate::BeginPlay, math::Vec2::ZERO);
    let color = editor.add_node(NodeTemplate::Color, math::Vec2::new(100., 0.));
    let print = editor.add_node(NodeTemplate::PrintString, math::Vec2::new(300., 0.));
    editor.node_mut(color).unwrap().property = NodeProperty::Color([0.12345679, 0.2, 0.3, 0.5]);
    let NodeProperty::PrintString(settings) = &mut editor.node_mut(print).unwrap().property else {
        panic!("Print String settings")
    };
    settings.print_to_screen = true;
    settings.print_to_log = false;
    editor.connect(entry, 0, print, 0).unwrap();
    editor.connect(color, 0, print, 4).unwrap();
    let before = editor.to_graph_data().unwrap();
    let compiled = editor.compile_runtime_graph().unwrap();
    let mut execution = FlowExecution::new(&compiled.entry);
    let mut context = ExecutionContext::default();
    assert!(matches!(
        Executor::new(&compiled.graph)
            .advance_flow(&mut execution, &mut context, std::time::Duration::ZERO)
            .unwrap(),
        FlowStatus::Complete(_)
    ));
    assert_eq!(context.screen_messages.len(), 1);
    assert_eq!(
        context.screen_messages[0].color,
        [0.12345679, 0.2, 0.3, 0.5]
    );
    assert!(context.console_messages.is_empty());
    assert_eq!(editor.to_graph_data().unwrap(), before);
}
