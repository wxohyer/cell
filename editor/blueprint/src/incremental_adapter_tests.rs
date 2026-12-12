use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{ProjectDocumentBytes, ProjectDomainAdapter};
use cell_semantics::SemanticActionRequest;

fn document(count: usize) -> (AssetId, BlueprintProgramDocument) {
    let mut ids = SequenceIdGenerator::new(81_000_000);
    let asset: AssetId = ids.generate();
    let mut body = behavior::deterministic_initial_behavior(asset.into_raw());
    for index in 0..count {
        body.definition.graphs[0].data.push_node(
            NodeData::new(ids.generate(), NodeTemplate::Float),
            [index as f32, 8.],
        );
    }
    let main = body.definition.graphs[0].id;
    let slot = ids.generate();
    (
        asset,
        BlueprintProgramDocument::new(BehaviorAttachment::from_inline(slot, body), main),
    )
}
fn action(
    asset: AssetId,
    document: &BlueprintProgramDocument,
    node: usize,
    revision: u64,
    value: f64,
) -> SemanticActionRequest {
    let definition = document.attachment.inline_definition().unwrap();
    let graph = &definition.graphs[0];
    SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: node_semantic_ref(
            asset.into_raw(),
            GraphTarget::Definition {
                definition: definition.id,
                graph: graph.id,
            },
            graph.data.nodes[node].id,
        ),
        operation: "blueprint.property_set".parse().unwrap(),
        arguments: BTreeMap::from([
            (
                name("blueprint.property_name"),
                SemanticValue::Text("blueprint.value".into()),
            ),
            (
                name("blueprint.property_value"),
                SemanticValue::Number(value),
            ),
        ]),
        expected_revision: Some(revision),
        dry_run: false,
    }
}
fn reset_counts() {
    COUNTS.with(|counts| counts.set((0, 0)));
}
fn counts() -> (usize, usize) {
    COUNTS.with(|counts| counts.get())
}

#[test]
fn scalar_delta_is_lossless_bounded_and_structurally_shared() {
    let (asset, document) = document(2048);
    let bytes = encode_program(&document).unwrap();
    let body = open_program(asset, &bytes).unwrap().unwrap();
    reset_counts();
    let mut request = action(asset, &document, 1024, 0, 42.);
    let applied = body.prepare_action(asset, 0, &request).unwrap().unwrap();
    assert!(json_len(&applied.delta) < 2048);
    assert!(json_len(&applied.diff) < MAX_DIFF_BYTES);
    assert!(
        !serde_json::to_string(&applied.diff)
            .unwrap()
            .contains("behavior.graph_record")
    );
    let next = body.transition(&applied.delta, false).unwrap();
    let undone = next.transition(&applied.delta, true).unwrap();
    let redone = undone.transition(&applied.delta, false).unwrap();
    assert_eq!(
        counts(),
        (0, 0),
        "warm delta and both history directions never encode/decode the body"
    );
    let lazy = ProjectDocumentBytes::from_working_state(redone);
    let captured = lazy.clone();
    assert!(lazy.ptr_eq(&captured));
    assert!(!lazy.is_materialized());
    let saved = decode_program(&lazy).unwrap();
    assert_eq!(
        saved.attachment.inline_definition().unwrap().graphs[0]
            .data
            .nodes[1024]
            .property,
        NodeProperty::Float(42.)
    );
    assert_eq!(counts(), (0, 1));
    assert_eq!(captured.as_ref(), lazy.as_ref());
    assert_eq!(
        counts(),
        (0, 1),
        "all read snapshots share one memoized encoding"
    );
    assert_eq!(
        undone.encode(),
        bytes,
        "inverse restores even the exact baseline byte image"
    );
    request.target.kind = name("blueprint.pin");
    assert!(body.prepare_action(asset, 0, &request).is_err());
    let mut tampered = applied.delta.clone();
    tampered["asset"] =
        serde_json::to_value(cell_id::SystemIdGenerator.generate::<AssetId>()).unwrap();
    assert!(body.transition(&tampered, false).is_err());
    assert!(
        next.transition(&applied.delta, false).is_err(),
        "old-value precondition prevents duplicate application"
    );
}

#[test]
fn node_move_only_edits_presentation_and_inverse_removes_missing_entry() {
    let (asset, mut document) = document(2);
    let definition = match &mut document.attachment.source {
        BehaviorSource::Inline { definition } => definition,
        _ => unreachable!(),
    };
    let node = definition.graphs[0].data.nodes[0].id;
    definition.graphs[0].data.presentation.nodes.remove(&node);
    let bytes = encode_program(&document).unwrap();
    let body = open_program(asset, &bytes).unwrap().unwrap();
    let mut request = action(asset, &document, 0, 0, 0.);
    request.operation = name("blueprint.node_move");
    request.arguments = BTreeMap::from([
        (name("blueprint.position_x"), SemanticValue::Number(71.5)),
        (name("blueprint.position_y"), SemanticValue::Number(-33.)),
    ]);
    reset_counts();
    let applied = body.prepare_action(asset, 0, &request).unwrap().unwrap();
    let next = body.transition(&applied.delta, false).unwrap();
    let undone = next.transition(&applied.delta, true).unwrap();
    assert_eq!(counts(), (0, 0));
    let moved = decode_program(&next.encode()).unwrap();
    let before = &document.attachment.inline_definition().unwrap().graphs[0].data;
    let after = &moved.attachment.inline_definition().unwrap().graphs[0].data;
    assert_eq!(before.nodes, after.nodes);
    assert_eq!(before.connections, after.connections);
    assert_eq!(after.presentation.nodes[&node].position, [71.5, -33.]);
    assert_eq!(undone.encode(), bytes);
    request.arguments.insert(
        name("blueprint.position_x"),
        SemanticValue::Number(f64::MAX),
    );
    assert!(body.prepare_action(asset, 0, &request).is_err());
}

#[test]
fn library_uses_same_delta_and_structural_actions_explicitly_fall_back() {
    let (asset, program) = document(4);
    let library = BlueprintLibraryDocument {
        schema_id: blueprint_definition::BLUEPRINT_LIBRARY_SCHEMA_ID.into(),
        schema_version: blueprint_definition::BLUEPRINT_LIBRARY_SCHEMA_VERSION,
        definition: program.attachment.inline_definition().unwrap().clone(),
        requirements: LibraryRequirements {
            host_kind: LibraryHostKind::Utility,
            bindings: BTreeMap::new(),
        },
    };
    let adapter = BlueprintLibraryProjectAdapter::new();
    let bytes = library_document::encode_library(&library).unwrap();
    let body = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
    reset_counts();
    let mut request = action(asset, &program, 3, 0, 9.);
    let edit = body.prepare_action(asset, 0, &request).unwrap().unwrap();
    let next = body.transition(&edit.delta, false).unwrap();
    let reverted = next.transition(&edit.delta, true).unwrap();
    assert_eq!(counts(), (0, 0));
    assert_eq!(reverted.encode(), bytes);
    request.operation = name("blueprint.node_create");
    assert!(body.prepare_action(asset, 0, &request).unwrap().is_none());
    request.operation = name("blueprint.property_set");
    request.arguments.insert(
        name("blueprint.property_name"),
        SemanticValue::Text("blueprint.arguments".into()),
    );
    assert!(body.prepare_action(asset, 0, &request).unwrap().is_none());
}

#[test]
fn move_many_is_one_sparse_reversible_atomic_batch() {
    let (asset, document) = document(2048);
    let bytes = encode_program(&document).unwrap();
    let body = open_program(asset, &bytes).unwrap().unwrap();
    let definition = document.attachment.inline_definition().unwrap();
    let graph = GraphTarget::Definition {
        definition: definition.id,
        graph: document.main_graph,
    };
    let nodes = [0, 1023, 2047].map(|index| {
        node_semantic_ref(
            asset.into_raw(),
            graph,
            definition.graphs[0].data.nodes[index].id,
        )
    });
    let mut request = action(asset, &document, 0, 0, 0.);
    request.target = graph_semantic_ref(asset.into_raw(), graph);
    request.operation = name("blueprint.nodes_move");
    request.arguments = BTreeMap::from([
        (
            name("blueprint.nodes"),
            SemanticValue::List(
                nodes
                    .iter()
                    .map(|node| SemanticValue::Reference(Box::new(node.clone())))
                    .collect(),
            ),
        ),
        (
            name("blueprint.positions"),
            SemanticValue::List(
                (0..3)
                    .map(|index| {
                        SemanticValue::List(vec![
                            SemanticValue::Number(12. + index as f64),
                            SemanticValue::Number(88.),
                        ])
                    })
                    .collect(),
            ),
        ),
    ]);
    reset_counts();
    let applied = body.prepare_action(asset, 0, &request).unwrap().unwrap();
    assert_eq!(applied.delta["moves"].as_array().unwrap().len(), 3);
    let mut incomplete = applied.delta.clone();
    assert_eq!(
        incomplete.as_object_mut().unwrap().remove("groups"),
        Some(serde_json::json!([]))
    );
    assert!(body.transition(&incomplete, false).is_err());
    let next = body.transition(&applied.delta, false).unwrap();
    let inverse = next.transition(&applied.delta, true).unwrap();
    assert_eq!(counts(), (0, 0));
    assert_eq!(inverse.encode(), bytes);
    let lazy = ProjectDocumentBytes::from_working_state(next);
    let projected = project_working_graph(&lazy, graph).unwrap();
    for (index, reference) in nodes.iter().enumerate() {
        assert_eq!(
            projected
                .node_presentation(parse_node_target(reference).unwrap().2)
                .unwrap()
                .position,
            [12. + index as f32, 88.]
        );
    }
    assert!(!lazy.is_materialized());
    let SemanticValue::List(targets) = request.arguments.get_mut(&name("blueprint.nodes")).unwrap()
    else {
        unreachable!()
    };
    let SemanticValue::Reference(last) = &mut targets[2] else {
        unreachable!()
    };
    last.kind = name("blueprint.pin");
    assert!(
        body.prepare_action(asset, 0, &request).is_err(),
        "a late invalid reference rejects the whole batch"
    );
    assert_eq!(body.encode(), bytes);
    let mut bad = applied.delta.clone();
    bad["moves"][2]["after"]["size"] = serde_json::json!([0., 0.]);
    assert!(body.transition(&bad, false).is_err());
    assert_eq!(body.encode(), bytes);
}

#[test]
fn unchanged_member_form_payload_renames_and_sets_scalar_default_without_graph_clone_or_codec() {
    let (asset, mut document) = document(2048);
    let mut ids = SequenceIdGenerator::new(85_000_000);
    let variable = VariableDeclaration {
        id: ids.generate(),
        name: "counter".into(),
        data_type: PinType::Number,
        default: AuthorValue::Number(1.),
    };
    let interface = InterfaceDeclaration {
        id: ids.generate(),
        name: "compute".into(),
        kind: InterfaceKind::Function,
        purity: blueprint_definition::FunctionPurity::Impure,
        visibility: blueprint_definition::InterfaceVisibility::Public,
        inputs: vec![PortDeclaration {
            id: ids.generate(),
            name: "amount".into(),
            data_type: PinType::Number,
        }],
        outputs: Vec::new(),
        graph: None,
        variable: None,
        event: None,
    };
    let BehaviorSource::Inline { definition } = &mut document.attachment.source else {
        unreachable!()
    };
    definition.variables.push(variable.clone());
    definition.interfaces.push(interface.clone());
    let definition_id = definition.id;
    let bytes = encode_program(&document).unwrap();
    let body = open_program(asset, &bytes).unwrap().unwrap();
    let mut request = action(asset, &document, 0, 0, 0.);
    request.target =
        behavior::member_ref(asset.into_raw(), definition_id, "variables", variable.id);
    request.operation = name("behavior.variable_set");
    request.arguments = BTreeMap::from([
        (
            name("behavior.name"),
            SemanticValue::Text("counter_next".into()),
        ),
        (
            name("behavior.type"),
            public_interface::pin_type_semantic(variable.data_type),
        ),
        (
            name("behavior.value"),
            behavior::author_value_semantic(&AuthorValue::Number(42.)),
        ),
    ]);
    reset_counts();
    let var_delta = body.prepare_action(asset, 0, &request).unwrap().unwrap();
    let with_variable = body.transition(&var_delta.delta, false).unwrap();
    let variable_lease = project_working_definition(&ProjectDocumentBytes::from_working_state(
        with_variable.clone(),
    ))
    .unwrap();
    assert_eq!(
        variable_lease.variable(variable.id).unwrap().name,
        "counter_next"
    );
    assert_eq!(
        variable_lease.variable(variable.id).unwrap().default,
        AuthorValue::Number(42.)
    );
    request.target =
        behavior::member_ref(asset.into_raw(), definition_id, "interfaces", interface.id);
    request.operation = name("behavior.interface_set");
    request.expected_revision = Some(1);
    let cell_semantics::SemanticIdentity::DocumentPath {
        document: owner,
        path,
    } = &request.target.identity
    else {
        unreachable!()
    };
    let port = &interface.inputs[0];
    let port_ref = SemanticRef::document_path(
        name("blueprint.interface_port"),
        *owner,
        cell_semantics::SemanticPath::new(format!("{}/ports/{}", path.as_str(), port.id)).unwrap(),
    );
    request.arguments = BTreeMap::from([
        (
            name("behavior.name"),
            SemanticValue::Text("compute_next".into()),
        ),
        (
            name("behavior.kind"),
            SemanticValue::Text("function".into()),
        ),
        (name("behavior.pure"), SemanticValue::Bool(false)),
        (
            name("behavior.visibility"),
            SemanticValue::Text("public".into()),
        ),
        (
            name("behavior.inputs"),
            SemanticValue::List(vec![SemanticValue::Object(BTreeMap::from([
                (
                    name("behavior.name"),
                    SemanticValue::Text(port.name.clone()),
                ),
                (
                    name("behavior.type"),
                    public_interface::pin_type_semantic(port.data_type),
                ),
                (
                    name("behavior.port"),
                    SemanticValue::Reference(Box::new(port_ref)),
                ),
            ]))]),
        ),
        (name("behavior.outputs"), SemanticValue::List(Vec::new())),
    ]);
    let interface_delta = with_variable
        .prepare_action(asset, 1, &request)
        .unwrap()
        .unwrap();
    let changes = [cell_project::ProjectChange::Semantic {
        asset,
        diff: interface_delta.diff.clone(),
        before_author_revision: Some(1),
        after_author_revision: Some(2),
    }];
    assert_eq!(
        project_incremental_targets(&changes, asset).unwrap(),
        vec![BlueprintIncrementalTarget::Interface {
            definition: definition_id,
            interface: interface.id
        }]
    );
    let changes = [cell_project::ProjectChange::Semantic {
        asset,
        diff: var_delta.diff.clone(),
        before_author_revision: Some(0),
        after_author_revision: Some(1),
    }];
    assert_eq!(
        project_incremental_targets(&changes, asset).unwrap(),
        vec![BlueprintIncrementalTarget::Variable {
            definition: definition_id,
            variable: variable.id
        }]
    );
    let changed = with_variable
        .transition(&interface_delta.delta, false)
        .unwrap();
    let changed_lease =
        project_working_definition(&ProjectDocumentBytes::from_working_state(changed.clone()))
            .unwrap();
    assert_eq!(
        changed_lease.interface(interface.id).unwrap().name,
        "compute_next"
    );
    assert_eq!(
        changed_lease.interface(interface.id).unwrap().inputs,
        interface.inputs
    );
    let restored_interface = changed.transition(&interface_delta.delta, true).unwrap();
    let restored = restored_interface
        .transition(&var_delta.delta, true)
        .unwrap();
    assert_eq!(counts(), (0, 0));
    assert_eq!(restored.encode(), bytes);
    request
        .arguments
        .insert(name("behavior.pure"), SemanticValue::Bool(true));
    assert!(
        with_variable
            .prepare_action(asset, 1, &request)
            .unwrap()
            .is_none(),
        "purity change is structural"
    );
}

#[test]
fn embedded_shell_preserves_other_host_fields_and_uses_no_warm_host_codecs() {
    struct Host {
        definition: BlueprintDefinition,
        calls: Arc<std::sync::atomic::AtomicUsize>,
    }
    impl EmbeddedBlueprintHost for Host {
        fn schema(&self) -> &'static str {
            "test.embedded.v2"
        }
        fn max_document_bytes(&self) -> usize {
            MAX_BODY_BYTES
        }
        fn validate_locations(
            &self,
            definitions: &[BlueprintDefinition],
        ) -> Result<(), ProjectCommandError> {
            if definitions == [self.definition.clone()] {
                Ok(())
            } else {
                Err(invalid("host exact location differs"))
            }
        }
        fn validate_action(
            &self,
            definition: DefinitionId,
            _: &SemanticActionRequest,
        ) -> Result<(), ProjectCommandError> {
            if definition == self.definition.id {
                Ok(())
            } else {
                Err(invalid("host owner/slot differs"))
            }
        }
        fn validate_delta(
            &self,
            definition: DefinitionId,
            _: &serde_json::Value,
        ) -> Result<(), ProjectCommandError> {
            if definition == self.definition.id {
                Ok(())
            } else {
                Err(invalid("host binding differs"))
            }
        }
        fn encode_with_definitions(&self, definitions: &[BlueprintDefinition]) -> Vec<u8> {
            self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            serde_json::to_vec_pretty(&serde_json::json!({"host_name":"keep host", "binding":"exact-owning-slot", "definition":definitions[0]})).unwrap()
        }
    }
    let (asset, document) = document(2048);
    let definition = document.attachment.inline_definition().unwrap().clone();
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let host = Arc::new(Host {
        definition: definition.clone(),
        calls: calls.clone(),
    });
    let bytes = host.encode_with_definitions(std::slice::from_ref(&definition));
    let body = open_embedded_blueprint_working_state(
        asset,
        &bytes,
        vec![definition.clone()],
        Vec::new(),
        host,
    )
    .unwrap()
    .unwrap();
    calls.store(0, std::sync::atomic::Ordering::SeqCst);
    reset_counts();
    let edit = body
        .prepare_action(asset, 0, &action(asset, &document, 2030, 0, 123.))
        .unwrap()
        .unwrap();
    let changed = body.transition(&edit.delta, false).unwrap();
    let reversed = changed.transition(&edit.delta, true).unwrap();
    let redone = reversed.transition(&edit.delta, false).unwrap();
    let lazy = ProjectDocumentBytes::from_working_state(redone);
    let graph = project_working_graph(
        &lazy,
        GraphTarget::Definition {
            definition: definition.id,
            graph: document.main_graph,
        },
    )
    .unwrap();
    assert_eq!(
        graph
            .node(definition.graphs[0].data.nodes[2030].id)
            .unwrap()
            .property,
        NodeProperty::Float(123.)
    );
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert_eq!(counts(), (0, 0));
    let rebuilt: serde_json::Value = serde_json::from_slice(&lazy).unwrap();
    assert_eq!(rebuilt["host_name"], "keep host");
    assert_eq!(rebuilt["binding"], "exact-owning-slot");
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(reversed.encode(), bytes);
}

#[test]
fn layout_organization_uses_small_lossless_move_history() {
    let (asset, document) = document(128);
    let definition = document.attachment.inline_definition().unwrap();
    let graph = &definition.graphs[0];
    let target = GraphTarget::Definition {
        definition: definition.id,
        graph: graph.id,
    };
    let bytes = encode_program(&document).unwrap();
    let body = open_program(asset, &bytes).unwrap().unwrap();
    let operation = organization::OrganizationOperation::AutoArrange {
        nodes: vec![],
        axis: organization::OrganizationAxis::Horizontal,
        spacing: [300., 80.],
    };
    let request = SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: graph_semantic_ref(asset.into_raw(), target),
        operation: name("blueprint.organize"),
        arguments: BTreeMap::from([(
            name("blueprint.organization"),
            SemanticValue::Text(serde_json::to_string(&operation).unwrap()),
        )]),
        expected_revision: Some(0),
        dry_run: false,
    };
    reset_counts();
    let applied = body.prepare_action(asset, 0, &request).unwrap().unwrap();
    let history = serde_json::to_string(&applied.diff).unwrap();
    assert!(!history.contains("behavior.graph_record"));
    assert!(!history.contains("behavior.attachment_record"));
    assert!(history.len() < 256 * 1024);
    let next = body.transition(&applied.delta, false).unwrap();
    let undone = next.transition(&applied.delta, true).unwrap();
    let redone = undone.transition(&applied.delta, false).unwrap();
    assert_eq!(
        counts(),
        (0, 0),
        "layout/history do not encode/decode author bytes"
    );
    assert_eq!(undone.encode(), bytes);
    let expected = organization::reduce_organization(&graph.data, &operation).unwrap();
    for state in [next, redone] {
        let materialized = decode_program(&state.encode()).unwrap();
        assert_eq!(
            materialized.attachment.inline_definition().unwrap().graphs[0]
                .data
                .presentation,
            expected
        );
    }
}
