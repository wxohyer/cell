use blueprint_editor::behavior::*;
use blueprint_editor::*;
use cell_id::{CellId, IdGenerator, IdGeneratorExt, SequenceIdGenerator};
use cell_project::{
    ProjectCommandError, ProjectDomainAdapter, ProjectDomainAssetReference, ProjectErrorCode,
};
use cell_semantics::*;
use std::collections::{BTreeMap, BTreeSet};

fn name(value: &str) -> SemanticName {
    value.parse().unwrap()
}
fn request(
    target: SemanticRef,
    operation: &str,
    arguments: BTreeMap<SemanticName, SemanticValue>,
    revision: u64,
) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: SequenceIdGenerator::new(500_000).generate(),
        target,
        operation: name(operation),
        arguments,
        expected_revision: Some(revision),
        dry_run: false,
    }
}
struct Host {
    owner: CellId,
    live: BTreeSet<u64>,
}
impl BehaviorHost<ProjectDomainAssetReference, u64> for Host {
    fn local_from_reference(&self, reference: &SemanticRef) -> Result<u64, ProjectCommandError> {
        let SemanticIdentity::DocumentPath { document, path } = &reference.identity else {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "local path required",
            ));
        };
        if *document != self.owner || reference.kind.as_str() != "test.widget" {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "foreign local target",
            ));
        }
        let id = path
            .as_str()
            .strip_prefix("widgets/")
            .and_then(|id| id.parse().ok())
            .ok_or_else(|| {
                ProjectCommandError::new(ProjectErrorCode::InvalidTarget, "invalid local")
            })?;
        self.validate_local(&id)?;
        Ok(id)
    }
    fn event_schema(
        &self,
        event: &str,
        target: Option<&u64>,
    ) -> Result<Vec<EventParameterSpec>, ProjectCommandError> {
        match (event, target) {
            ("test.ready", None) => Ok(vec![]),
            ("test.clicked", Some(id)) if self.live.contains(id) => Ok(vec![EventParameterSpec {
                name: "value".into(),
                data_type: PinType::Number,
            }]),
            _ => Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "unsupported actual host event",
            )),
        }
    }
    fn resource_from_value(
        &self,
        value: &SemanticValue,
    ) -> Result<ProjectDomainAssetReference, ProjectCommandError> {
        parse_resource_reference(value)
    }
    fn validate_resource(
        &self,
        _: &ProjectDomainAssetReference,
    ) -> Result<(), ProjectCommandError> {
        Ok(())
    }
    fn validate_local(&self, target: &u64) -> Result<(), ProjectCommandError> {
        if self.live.contains(target) {
            Ok(())
        } else {
            Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "local target was deleted",
            ))
        }
    }
}
fn fixture() -> (Host, SequenceIdGenerator) {
    let mut ids = SequenceIdGenerator::new(400_000);
    (
        Host {
            owner: ids.next_raw(),
            live: [7, 8].into(),
        },
        ids,
    )
}
fn local(owner: CellId, id: u64) -> SemanticRef {
    SemanticRef::document_path(
        name("test.widget"),
        owner,
        SemanticPath::new(format!("widgets/{id}")).unwrap(),
    )
}
fn event_args(owner: CellId, id: u64) -> BTreeMap<SemanticName, SemanticValue> {
    [
        (
            name("behavior.host_event"),
            SemanticValue::Text("test.clicked".into()),
        ),
        (
            name("behavior.target"),
            SemanticValue::Reference(Box::new(local(owner, id))),
        ),
    ]
    .into()
}

#[test]
fn main_event_graph_ensure_reuses_one_canvas_and_keeps_the_name_and_identity() {
    let (host, _) = fixture();
    let mut body = fresh_author_behavior::<ProjectDomainAssetReference, u64>();
    let main = body.definition.graphs[0].id;
    body.definition.main_event_graph = Some(main);
    body.definition.graphs[0].name = "主事件图".into();
    let before = body.clone();
    for (revision, target) in [(0, 7), (1, 8)] {
        let create = request(
            behavior_owner_ref(host.owner),
            "behavior.event_handler_ensure",
            event_args(host.owner, target),
            revision,
        );
        body = apply_behavior_request(host.owner, revision, Some(&body), &create, &host)
            .unwrap()
            .behavior
            .unwrap();
    }
    assert_eq!(body.definition.graphs.len(), 1);
    assert_eq!(body.definition.handlers.len(), 2);
    assert_eq!(body.definition.main_event_graph, Some(main));
    assert!(
        body.definition
            .handlers
            .iter()
            .all(|handler| handler.graph == main)
    );
    assert_ne!(
        body.definition.graphs[0].data.nodes[0].position,
        body.definition.graphs[0].data.nodes[1].position
    );
    let identities = body.definition.handlers.clone();
    let mut args = event_args(host.owner, 7);
    args.insert(name("behavior.name"), SemanticValue::Text("播放".into()));
    let rename = request(
        behavior_owner_ref(host.owner),
        "behavior.event_handler_ensure",
        args,
        2,
    );
    body = apply_behavior_request(host.owner, 2, Some(&body), &rename, &host)
        .unwrap()
        .behavior
        .unwrap();
    assert_eq!(body.definition.handlers, identities);
    assert_eq!(body.definition.graphs[0].name, "主事件图");
    let delete = request(
        graph_semantic_ref(
            host.owner,
            GraphTarget::Definition {
                definition: body.definition.id,
                graph: main,
            },
        ),
        "behavior.graph_delete",
        BTreeMap::new(),
        3,
    );
    assert!(apply_behavior_request(host.owner, 3, Some(&body), &delete, &host).is_err());
    assert_eq!(
        before.definition.graphs[0].name,
        body.definition.graphs[0].name
    );
}

#[test]
fn legacy_definition_wire_omits_main_event_graph_and_attachment_epoch_is_not_underreported() {
    let (host, _) = fixture();
    let legacy =
        deterministic_initial_behavior::<ProjectDomainAssetReference, NoLocalTarget>(host.owner);
    let wire = serde_json::to_vec(&legacy).unwrap();
    assert!(
        !String::from_utf8(wire.clone())
            .unwrap()
            .contains("main_event_graph")
    );
    let restored: EmbeddedBehavior<ProjectDomainAssetReference, NoLocalTarget> =
        serde_json::from_slice(&wire).unwrap();
    assert_eq!(serde_json::to_vec(&restored).unwrap(), wire);
    let main = legacy.definition.graphs[0].id;
    let mut document = BlueprintProgramDocument {
        schema_version: 4,
        attachment: BehaviorAttachment::from_inline(cell_id::SystemIdGenerator.generate(), legacy),
        main_graph: main,
        legacy_view: None,
    };
    document
        .attachment
        .inline_definition_mut()
        .unwrap()
        .main_event_graph = Some(main);
    let bytes = encode_program(&document).unwrap();
    assert_eq!(
        BlueprintProjectAdapter::reuse_authoring()
            .minimum_document_epoch(&bytes)
            .unwrap(),
        12
    );
    let old = StandaloneBlueprintDocument {
        schema_version: 3,
        behavior: EmbeddedBehavior {
            definition: document.attachment.inline_definition().unwrap().clone(),
            slot: Default::default(),
        },
        main_graph: main,
        legacy_view: None,
    };
    assert!(
        encode_definition(&old)
            .unwrap_err()
            .message
            .contains("NeedsMigration")
    );
    assert_eq!(decode_program(&bytes).unwrap(), document);
}

#[test]
fn explicit_event_canvas_conversion_preserves_member_identity_edges_and_is_idempotent() {
    let (host, _) = fixture();
    let mut body = None;
    for (revision, target) in [(0, 7), (1, 8)] {
        let create = request(
            behavior_owner_ref(host.owner),
            "behavior.event_handler_ensure",
            event_args(host.owner, target),
            revision,
        );
        body = apply_behavior_request(host.owner, revision, body.as_ref(), &create, &host)
            .unwrap()
            .behavior;
    }
    let mut body = body.unwrap();
    let main = body.definition.graphs[0].id;
    for graph in &mut body.definition.graphs[1..] {
        let entry = &graph.data.nodes[0];
        let node = NodeData::new(
            cell_id::SystemIdGenerator.generate(),
            NodeTemplate::PrintString,
            [240., 0.],
        );
        let input = node.pins[node
            .template
            .pins()
            .iter()
            .position(|pin| pin.id.as_ref() == "exec")
            .unwrap()];
        graph.data.connections.push(ConnectionData {
            from_node: entry.id,
            from_pin: entry.pins[0],
            to_node: node.id,
            to_pin: input,
        });
        graph.data.nodes.push(node);
    }
    let before = body.clone();
    let nodes: BTreeMap<_, _> = body
        .definition
        .graphs
        .iter()
        .flat_map(|graph| &graph.data.nodes)
        .map(|node| (node.id, node.clone()))
        .collect();
    let edges: Vec<_> = body
        .definition
        .graphs
        .iter()
        .flat_map(|graph| graph.data.connections.clone())
        .collect();
    let convert = request(
        definition_ref(host.owner, body.definition.id),
        "behavior.main_event_graph_normalize",
        BTreeMap::from([(
            name("behavior.graph"),
            SemanticValue::Reference(Box::new(graph_semantic_ref(
                host.owner,
                GraphTarget::Definition {
                    definition: body.definition.id,
                    graph: main,
                },
            ))),
        )]),
        2,
    );
    let result = apply_behavior_request(host.owner, 2, Some(&body), &convert, &host).unwrap();
    let normalized = result.behavior.unwrap();
    assert_eq!(body, before);
    assert_eq!(normalized.definition.graphs.len(), 1);
    for (before, after) in before
        .definition
        .events
        .iter()
        .zip(&normalized.definition.events)
    {
        assert_eq!(
            (before.id, &before.name, &before.parameters),
            (after.id, &after.name, &after.parameters)
        );
        assert!(after.entry.is_some());
        assert_eq!(after.host_event.as_deref(), Some("test.clicked"));
    }
    assert_eq!(normalized.definition.variables, before.definition.variables);
    assert_eq!(normalized.definition.bindings, before.definition.bindings);
    assert_eq!(normalized.slot, before.slot);
    for (old, new) in before
        .definition
        .handlers
        .iter()
        .zip(&normalized.definition.handlers)
    {
        let mut expected = old.clone();
        expected.graph = main;
        assert_eq!(new, &expected);
    }
    assert_eq!(normalized.definition.graphs[0].data.connections, edges);
    for node in &normalized.definition.graphs[0].data.nodes {
        let mut expected = nodes[&node.id].clone();
        expected.position = node.position;
        assert_eq!(node, &expected);
    }
    let snapshot = shared_behavior_snapshot(host.owner, 3, Some(&normalized), &host).unwrap();
    let root = snapshot
        .nodes
        .iter()
        .find(|node| node.reference == definition_ref(host.owner, normalized.definition.id))
        .unwrap();
    assert!(!root.properties[&name("blueprint.main_event_graph")].mutable);
    let mut repeat = convert.clone();
    repeat.expected_revision = Some(3);
    let repeated =
        apply_behavior_request(host.owner, 3, Some(&normalized), &repeat, &host).unwrap();
    assert_eq!(repeated.behavior.unwrap(), normalized);
    assert!(repeated.diff.changes.is_empty());
}

#[test]
fn event_canvas_conversion_rejects_local_scope_changes_without_mutating_the_source() {
    let (host, mut ids) = fixture();
    let create = request(
        behavior_owner_ref(host.owner),
        "behavior.event_handler_ensure",
        event_args(host.owner, 7),
        0,
    );
    let mut body = apply_behavior_request(host.owner, 0, None, &create, &host)
        .unwrap()
        .behavior
        .unwrap();
    body.definition.graphs[1]
        .locals
        .push(LocalVariableDeclaration {
            id: ids.generate(),
            name: "local".into(),
            data_type: PinType::Number,
            default: AuthorValue::Number(2.),
        });
    let before = body.clone();
    let error =
        main_event_graph::plan_main_event_graph(&body.definition, body.definition.graphs[0].id)
            .unwrap_err();
    assert!(error.message.contains("lexical locals"));
    assert_eq!(body, before);
}

#[test]
fn attachment_main_event_mode_creates_one_canvas_from_the_first_event_without_legacy_rewrite() {
    let (host, _) = fixture();
    let first = request(
        behavior_owner_ref(host.owner),
        "behavior.event_handler_ensure",
        event_args(host.owner, 7),
        0,
    );
    let first = attachment_authoring::apply_attachment_request_mode(
        host.owner, 0, None, &first, None, &host, true,
    )
    .unwrap();
    let attached = first.attachment.unwrap();
    let definition = attached.inline_definition().unwrap();
    assert_eq!(definition.graphs.len(), 1);
    assert_eq!(definition.handlers.len(), 1);
    assert_eq!(definition.main_event_graph, Some(definition.graphs[0].id));
    let next = request(
        behavior_owner_ref(host.owner),
        "behavior.event_handler_ensure",
        event_args(host.owner, 8),
        1,
    );
    let next = attachment_authoring::apply_attachment_request_mode(
        host.owner,
        1,
        Some(&attached),
        &next,
        None,
        &host,
        true,
    )
    .unwrap()
    .attachment
    .unwrap();
    assert_eq!(next.slot_id, attached.slot_id);
    assert_eq!(next.inline_definition().unwrap().graphs.len(), 1);
    assert_eq!(next.inline_definition().unwrap().handlers.len(), 2);
    let legacy = request(
        behavior_owner_ref(host.owner),
        "behavior.event_handler_ensure",
        event_args(host.owner, 7),
        0,
    );
    let legacy =
        attachment_authoring::apply_attachment_request(host.owner, 0, None, &legacy, None, &host)
            .unwrap()
            .attachment
            .unwrap();
    assert_eq!(legacy.inline_definition().unwrap().graphs.len(), 2);
    assert_eq!(legacy.inline_definition().unwrap().main_event_graph, None);
    assert_eq!(
        BlueprintProjectAdapter::main_event_authoring().minimum_project_epoch(),
        12
    );
    assert_eq!(
        BlueprintProjectAdapter::reuse_authoring().minimum_project_epoch(),
        11
    );
}

#[test]
fn standalone_conversion_makes_legacy_startup_explicit_and_preserves_its_entry() {
    let mut ids = SequenceIdGenerator::new(961_000);
    let asset = ids.generate();
    let adapter = BlueprintProjectAdapter::reuse_authoring();
    let mut document = decode_program(&adapter.create_document(asset).unwrap()).unwrap();
    let legacy_entry = NodeData::new(ids.generate(), NodeTemplate::BeginPlay, [0., 0.]);
    let entry = legacy_entry.id;
    document.attachment.inline_definition_mut().unwrap().graphs[0]
        .data
        .nodes
        .push(legacy_entry);
    let create = request(
        behavior_owner_ref(asset.into_raw()),
        "behavior.event_handler_ensure",
        BTreeMap::from([(
            name("behavior.host_event"),
            SemanticValue::Text("blueprint.closed".into()),
        )]),
        0,
    );
    document = decode_program(
        &adapter
            .apply_action(asset, &encode_program(&document).unwrap(), 0, &create)
            .unwrap()
            .bytes,
    )
    .unwrap();
    let definition = document.attachment.inline_definition().unwrap();
    let owner = blueprint::SourceOwner {
        project: ids.next_raw(),
        resource: asset.into_raw(),
        definition: definition.id,
    };
    let compile = |definition: &BlueprintDefinition, main| {
        compile_program(CompileProgramInput {
            owner,
            definition,
            initial_values: &BTreeMap::new(),
            bindings: &BTreeMap::new(),
            host_specs: &[],
            module: CompileModuleKind::Blueprint { main_graph: main },
        })
        .unwrap()
    };
    assert_eq!(compile(definition, document.main_graph).startup.len(), 1);
    let main = definition.handlers[0].graph;
    let convert = request(
        definition_ref(asset.into_raw(), definition.id),
        "behavior.main_event_graph_normalize",
        BTreeMap::from([(
            name("behavior.graph"),
            SemanticValue::Reference(Box::new(graph_semantic_ref(
                asset.into_raw(),
                GraphTarget::Definition {
                    definition: definition.id,
                    graph: main,
                },
            ))),
        )]),
        1,
    );
    let normalized = decode_program(
        &adapter
            .apply_action(asset, &encode_program(&document).unwrap(), 1, &convert)
            .unwrap()
            .bytes,
    )
    .unwrap();
    assert_eq!(normalized.main_graph, main);
    let definition = normalized.attachment.inline_definition().unwrap();
    assert_eq!(definition.main_event_graph, Some(main));
    let program = compile(definition, main);
    assert_eq!(program.startup.len(), 1);
    assert_eq!(
        program.entries[&program.startup[0]].node,
        format!("editor_{entry}")
    );
    assert_eq!(
        definition
            .handlers
            .iter()
            .filter(|handler| handler.host_event == "blueprint.ready")
            .count(),
        1
    );
}

#[test]
fn ensure_handler_is_atomic_idempotent_and_removed_objects_never_reuse_identity() {
    let (host, _) = fixture();
    let empty =
        shared_behavior_snapshot::<ProjectDomainAssetReference, u64>(host.owner, 0, None, &host)
            .unwrap();
    assert!(
        empty.nodes[0]
            .affordances
            .iter()
            .any(|action| action.operation.as_str() == "behavior.ensure")
    );
    let create = request(
        behavior_owner_ref(host.owner),
        "behavior.event_handler_ensure",
        event_args(host.owner, 7),
        0,
    );
    let first = apply_behavior_request(host.owner, 0, None, &create, &host).unwrap();
    let body = first.behavior.unwrap();
    assert_eq!(body.definition.handlers.len(), 1);
    assert_eq!(body.definition.graphs.len(), 2);
    assert_eq!(body.slot.targets.len(), 1);
    let repeated = request(
        behavior_owner_ref(host.owner),
        "behavior.event_handler_ensure",
        event_args(host.owner, 7),
        1,
    );
    let same = apply_behavior_request(host.owner, 1, Some(&body), &repeated, &host).unwrap();
    assert!(same.diff.changes.is_empty());
    assert_eq!(same.behavior, Some(body.clone()));
    let removed = apply_behavior_request(
        host.owner,
        1,
        Some(&body),
        &request(
            behavior_owner_ref(host.owner),
            "behavior.remove",
            BTreeMap::new(),
            1,
        ),
        &host,
    )
    .unwrap();
    assert!(removed.behavior.is_none());
    let fresh = apply_behavior_request(
        host.owner,
        2,
        None,
        &request(
            behavior_owner_ref(host.owner),
            "behavior.ensure",
            BTreeMap::new(),
            2,
        ),
        &host,
    )
    .unwrap()
    .behavior
    .unwrap();
    assert_ne!(fresh.definition.id, body.definition.id);
    assert_ne!(fresh.definition.graphs[0].id, body.definition.graphs[0].id);
    let old = request(
        definition_ref(host.owner, body.definition.id),
        "behavior.graph_create",
        [(name("behavior.name"), SemanticValue::Text("stale".into()))].into(),
        3,
    );
    assert!(apply_behavior_request(host.owner, 3, Some(&fresh), &old, &host).is_err());
    let handler = body.definition.handlers[0].clone();
    let without = apply_behavior_request(
        host.owner,
        1,
        Some(&body),
        &request(
            member_ref(host.owner, body.definition.id, "handlers", handler.id),
            "behavior.handler_remove",
            BTreeMap::new(),
            1,
        ),
        &host,
    )
    .unwrap()
    .behavior
    .unwrap();
    let readded = apply_behavior_request(
        host.owner,
        2,
        Some(&without),
        &request(
            behavior_owner_ref(host.owner),
            "behavior.event_handler_ensure",
            event_args(host.owner, 7),
            2,
        ),
        &host,
    )
    .unwrap()
    .behavior
    .unwrap();
    let next = readded.definition.handlers.last().unwrap();
    assert_ne!(next.id, handler.id);
    assert_ne!(next.event, handler.event);
    assert_ne!(next.graph, handler.graph);
    assert_ne!(next.entry, handler.entry);
}

#[test]
fn host_rejection_stale_revision_and_xor_do_not_create_partial_behavior() {
    let (host, mut ids) = fixture();
    let mut args = event_args(host.owner, 7);
    args.insert(
        name("behavior.host_event"),
        SemanticValue::Text("arbitrary.network".into()),
    );
    assert!(
        apply_behavior_request::<ProjectDomainAssetReference, u64>(
            host.owner,
            0,
            None,
            &request(
                behavior_owner_ref(host.owner),
                "behavior.event_handler_ensure",
                args,
                0
            ),
            &host
        )
        .is_err()
    );
    assert!(
        apply_behavior_request::<ProjectDomainAssetReference, u64>(
            host.owner,
            0,
            None,
            &request(
                behavior_owner_ref(host.owner),
                "behavior.event_handler_ensure",
                event_args(ids.next_raw(), 7),
                0
            ),
            &host
        )
        .is_err()
    );
    assert!(
        apply_behavior_request::<ProjectDomainAssetReference, u64>(
            host.owner,
            0,
            None,
            &request(
                behavior_owner_ref(host.owner),
                "behavior.ensure",
                BTreeMap::new(),
                1
            ),
            &host
        )
        .is_err()
    );
    assert!(
        apply_behavior_request::<ProjectDomainAssetReference, u64>(
            host.owner,
            0,
            None,
            &request(
                behavior_owner_ref(host.owner),
                "behavior.event_handler_ensure",
                BTreeMap::new(),
                0
            ),
            &host
        )
        .is_err()
    );
}

#[test]
fn variables_initial_values_interfaces_and_custom_events_share_complete_diff() {
    let (host, _) = fixture();
    let mut body = apply_behavior_request(
        host.owner,
        0,
        None,
        &request(
            behavior_owner_ref(host.owner),
            "behavior.ensure",
            BTreeMap::new(),
            0,
        ),
        &host,
    )
    .unwrap()
    .behavior
    .unwrap();
    let create = request(
        definition_ref(host.owner, body.definition.id),
        "behavior.variable_create",
        [
            (name("behavior.name"), SemanticValue::Text("count".into())),
            (name("behavior.type"), SemanticValue::Text("integer".into())),
        ]
        .into(),
        1,
    );
    let before = shared_behavior_snapshot(host.owner, 1, Some(&body), &host).unwrap();
    let result = apply_behavior_request(host.owner, 1, Some(&body), &create, &host).unwrap();
    body = result.behavior.unwrap();
    let after = shared_behavior_snapshot(host.owner, 2, Some(&body), &host).unwrap();
    assert_eq!(
        result.diff,
        diff_complete_snapshots(&before, &after).unwrap()
    );
    assert_eq!(
        result.reverse_diff,
        diff_complete_snapshots(&after, &before).unwrap()
    );
    let variable = body.definition.variables[0].id;
    let initial = request(
        member_ref(host.owner, body.definition.id, "variables", variable),
        "behavior.slot_initial_set",
        [(
            name("behavior.value"),
            author_value_semantic(&AuthorValue::Integer(3)),
        )]
        .into(),
        2,
    );
    body = apply_behavior_request(host.owner, 2, Some(&body), &initial, &host)
        .unwrap()
        .behavior
        .unwrap();
    assert_eq!(body.slot.initial_values[&variable], AuthorValue::Integer(3));
    let invalid = request(
        member_ref(host.owner, body.definition.id, "variables", variable),
        "behavior.slot_initial_set",
        [(
            name("behavior.value"),
            author_value_semantic(&AuthorValue::None),
        )]
        .into(),
        3,
    );
    assert!(apply_behavior_request(host.owner, 3, Some(&body), &invalid, &host).is_err());
    let export = request(
        definition_ref(host.owner, body.definition.id),
        "behavior.interface_create",
        [
            (name("behavior.name"), SemanticValue::Text("Count".into())),
            (
                name("behavior.kind"),
                SemanticValue::Text("property".into()),
            ),
            (
                name("behavior.variable"),
                SemanticValue::Reference(Box::new(member_ref(
                    host.owner,
                    body.definition.id,
                    "variables",
                    variable,
                ))),
            ),
        ]
        .into(),
        3,
    );
    body = apply_behavior_request(host.owner, 3, Some(&body), &export, &host)
        .unwrap()
        .behavior
        .unwrap();
    assert!(
        apply_behavior_request(
            host.owner,
            4,
            Some(&body),
            &request(
                member_ref(host.owner, body.definition.id, "variables", variable),
                "behavior.variable_delete",
                BTreeMap::new(),
                4
            ),
            &host
        )
        .is_err()
    );
    let event = request(
        definition_ref(host.owner, body.definition.id),
        "behavior.event_create",
        [(
            name("behavior.name"),
            SemanticValue::Text("Requested".into()),
        )]
        .into(),
        4,
    );
    body = apply_behavior_request(host.owner, 4, Some(&body), &event, &host)
        .unwrap()
        .behavior
        .unwrap();
    let id = body.definition.events[0].id;
    let handler = request(
        behavior_owner_ref(host.owner),
        "behavior.event_handler_ensure",
        [(
            name("behavior.event"),
            SemanticValue::Reference(Box::new(member_ref(
                host.owner,
                body.definition.id,
                "events",
                id,
            ))),
        )]
        .into(),
        5,
    );
    body = apply_behavior_request(host.owner, 5, Some(&body), &handler, &host)
        .unwrap()
        .behavior
        .unwrap();
    assert_eq!(body.definition.handlers[0].host_event, "behavior.custom");
    validate_behavior_content(&body, &host).unwrap();
}

#[test]
fn full_scoped_graph_actions_discover_containment_and_public_record_pruning() {
    let (host, _) = fixture();
    let mut body = apply_behavior_request(
        host.owner,
        0,
        None,
        &request(
            behavior_owner_ref(host.owner),
            "behavior.event_handler_ensure",
            event_args(host.owner, 7),
            0,
        ),
        &host,
    )
    .unwrap()
    .behavior
    .unwrap();
    let handler = body.definition.handlers[0].clone();
    let target = GraphTarget::Definition {
        definition: body.definition.id,
        graph: handler.graph,
    };
    let create = request(
        graph_semantic_ref(host.owner, target),
        "blueprint.node_create",
        [
            (
                name("blueprint.node_kind"),
                SemanticValue::Text("blueprint.data.string".into()),
            ),
            (name("blueprint.position_x"), SemanticValue::Number(30.)),
            (name("blueprint.position_y"), SemanticValue::Number(40.)),
        ]
        .into(),
        1,
    );
    body = apply_behavior_request(host.owner, 1, Some(&body), &create, &host)
        .unwrap()
        .behavior
        .unwrap();
    let mut snapshot = shared_behavior_snapshot(host.owner, 2, Some(&body), &host).unwrap();
    let def = snapshot
        .nodes
        .iter()
        .find(|node| node.reference == definition_ref(host.owner, body.definition.id))
        .unwrap();
    assert!(
        def.relations
            .iter()
            .any(|relation| relation.kind.as_str() == "semantic.contained_by"
                && relation.target == behavior_owner_ref(host.owner))
    );
    let graph = snapshot
        .nodes
        .iter()
        .find(|node| node.reference == graph_semantic_ref(host.owner, target))
        .unwrap();
    assert!(
        graph
            .relations
            .iter()
            .any(|relation| relation.target == def.reference)
    );
    assert!(
        graph
            .properties
            .contains_key(&name("behavior.graph_record"))
    );
    prune_behavior_snapshot_for_query(&mut snapshot);
    let graph = snapshot
        .nodes
        .iter()
        .find(|node| node.reference == graph_semantic_ref(host.owner, target))
        .unwrap();
    assert!(
        !graph
            .properties
            .contains_key(&name("behavior.graph_record"))
    );
    assert!(graph.properties.contains_key(&name("behavior.node_order")));
    assert!(body.definition.graph(handler.graph).unwrap().nodes.len() > 1);
}

#[test]
fn schema_three_migration_copy_and_exact_resource_versions_are_preserved() {
    let mut ids = SequenceIdGenerator::new(600_000);
    let asset = ids.generate();
    let copy = ids.generate();
    let resource = ids.generate();
    let old_revision = ids.generate();
    let new_resource = ids.generate();
    let new_revision = ids.generate();
    let adapter = BlueprintProjectAdapter::definition_authoring();
    let legacy = BlueprintProjectAdapter::new();
    let mut editor = BlueprintEditor::default();
    editor.view.zoom = 1.75;
    editor.view.origin = math::Vec2::new(18., 29.);
    let bytes = legacy.encode(&editor).unwrap();
    let migration = adapter.migrate_document(asset, &bytes).unwrap().unwrap();
    assert_eq!((migration.from_schema, migration.to_schema), (2, 3));
    assert_eq!(
        migration.bytes,
        adapter
            .migrate_document(asset, &bytes)
            .unwrap()
            .unwrap()
            .bytes
    );
    let mut document = adapter.decode_definition(&migration.bytes).unwrap();
    let main = document.main_graph;
    let definition = document.behavior.definition.id;
    let target = GraphTarget::Definition {
        definition,
        graph: main,
    };
    assert_eq!(
        document.behavior.definition.graph(main).unwrap(),
        &editor.to_graph_data().unwrap()
    );
    assert!(
        adapter
            .decode_graph(&migration.bytes, Some(GraphTarget::LegacyMain))
            .is_err()
    );
    assert!(legacy.decode(&migration.bytes).is_err());
    assert_eq!(adapter.minimum_document_epoch(&migration.bytes).unwrap(), 8);
    let other = ids.generate();
    document.behavior.definition.graphs.push(GraphDefinition {
        locals: Vec::new(),
        id: other,
        name: "B".into(),
        data: GraphData::default(),
    });
    let (_, main_view) = adapter
        .decode_graph(&adapter.encode_definition(&document).unwrap(), Some(target))
        .unwrap();
    let (_, other_view) = adapter
        .decode_graph(
            &adapter.encode_definition(&document).unwrap(),
            Some(GraphTarget::Definition {
                definition,
                graph: other,
            }),
        )
        .unwrap();
    assert_eq!(main_view.view.zoom, 1.75);
    assert_ne!(other_view.view.zoom, 1.75);
    let binding = ids.generate();
    document
        .behavior
        .definition
        .bindings
        .push(BindingDeclaration {
            id: binding,
            name: "UI".into(),
            kind: BindingKind::Resource,
        });
    document.behavior.slot.resources.insert(
        binding,
        ProjectDomainAssetReference {
            asset: resource,
            expected_kind: Some(db::AssetKind::Custom("ui".into())),
            pinned_revision: Some(old_revision),
        },
    );
    let bytes = adapter.encode_definition(&document).unwrap();
    let mut map = cell_project::ProjectDocumentIdentityMap {
        destination_project: None,
        assets: [(asset, copy), (resource, new_resource)].into(),
        revisions: Default::default(),
    };
    assert!(
        adapter
            .duplicate_document_with_identities(asset, copy, &bytes, &map)
            .is_err()
    );
    map.revisions.insert((resource, old_revision), new_revision);
    let copied = adapter
        .duplicate_document_with_identities(asset, copy, &bytes, &map)
        .unwrap();
    assert_eq!(
        copied,
        adapter
            .duplicate_document_with_identities(asset, copy, &bytes, &map)
            .unwrap()
    );
    let copied = adapter.decode_definition(&copied).unwrap();
    assert_ne!(copied.behavior.definition.id, definition);
    assert_ne!(copied.main_graph, main);
    let reference = copied.behavior.slot.resources.values().next().unwrap();
    assert_eq!(
        (reference.asset, reference.pinned_revision),
        (new_resource, Some(new_revision))
    );
    assert_eq!(
        reference.expected_kind,
        Some(db::AssetKind::Custom("ui".into()))
    );
}

#[test]
fn schema_three_property_replay_matches_complete_normalized_diff_for_all_field_edits() {
    let mut ids = SequenceIdGenerator::new(700_000);
    let asset = ids.generate();
    let adapter = BlueprintProjectAdapter::definition_authoring();
    let mut document = adapter
        .decode_definition(&adapter.create_document(asset).unwrap())
        .unwrap();
    let graph = document.main_graph;
    let target = GraphTarget::Definition {
        definition: document.behavior.definition.id,
        graph,
    };
    let mut editor = BlueprintEditor::new();
    let node = editor.add_node(NodeTemplate::Text, math::Vec2::ZERO);
    editor.selected_node = None;
    document.behavior.definition.graphs[0].data = editor.to_graph_data().unwrap();
    let mut bytes = adapter.encode_definition(&document).unwrap();
    for (revision, (field, value)) in [
        ("blueprint.value", SemanticValue::Text("Value".into())),
        ("blueprint.title", SemanticValue::Text("Title".into())),
        ("blueprint.enabled", SemanticValue::Bool(false)),
    ]
    .into_iter()
    .enumerate()
    {
        let (_, baseline) = adapter.decode_graph(&bytes, Some(target)).unwrap();
        let edit = request(
            node_semantic_ref(asset.into_raw(), target, node),
            "blueprint.property_set",
            [
                (
                    name("blueprint.property_name"),
                    SemanticValue::Text(field.into()),
                ),
                (name("blueprint.property_value"), value),
            ]
            .into(),
            revision as u64,
        );
        let applied = adapter
            .apply_action(asset, &bytes, revision as u64, &edit)
            .unwrap();
        let local = adapter
            .replay_confirmed_property_for_graph(
                asset,
                target,
                revision as u64,
                &baseline,
                &edit,
                &applied.diff,
            )
            .expect("complete metadata equality must permit local Applied replay");
        assert_eq!(
            local.to_graph_data().unwrap(),
            adapter
                .decode_graph(&applied.bytes, Some(target))
                .unwrap()
                .1
                .to_graph_data()
                .unwrap()
        );
        let mut partial = applied.diff.clone();
        partial.changes.retain(|change|!matches!(change,SemanticChange::PropertyChanged{property,..}if property.as_str()=="behavior.graph_record"));
        assert!(
            adapter
                .replay_confirmed_property_for_graph(
                    asset,
                    target,
                    revision as u64,
                    &baseline,
                    &edit,
                    &partial
                )
                .is_none()
        );
        bytes = applied.bytes;
    }
}

#[test]
fn strict_writer_rejects_unknown_fields_and_ui_resource_kind_uses_existing_identity() {
    let mut ids = SequenceIdGenerator::new(800_000);
    let asset = ids.generate();
    let adapter = BlueprintProjectAdapter::definition_authoring();
    let bytes = adapter.create_document(asset).unwrap();
    for path in ["root", "definition", "graph", "slot"] {
        let mut value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        match path {
            "root" => value["future"] = true.into(),
            "definition" => value["behavior"]["definition"]["future"] = true.into(),
            "graph" => value["behavior"]["definition"]["graphs"][0]["future"] = true.into(),
            _ => value["behavior"]["slot"]["future"] = true.into(),
        };
        assert!(
            adapter
                .decode_definition(&serde_json::to_vec(&value).unwrap())
                .is_err()
        );
    }
    let resource = parse_resource_reference(&SemanticValue::Object(
        [
            (
                name("behavior.asset"),
                SemanticValue::Text(asset.to_string()),
            ),
            (
                name("behavior.expected_kind"),
                SemanticValue::Text("ui".into()),
            ),
        ]
        .into(),
    ))
    .unwrap();
    assert_eq!(
        resource.expected_kind,
        Some(db::AssetKind::Custom("ui".into()))
    );
}

#[test]
fn slot_duplicate_keys_and_typed_nil_are_rejected_without_silent_last_wins() {
    let mut ids = SequenceIdGenerator::new(810_000);
    let binding: BindingId = ids.generate();
    let variable: VariableId = ids.generate();
    for (field, id, first, second) in [
        ("resources", binding.to_string(), "1", "2"),
        ("targets", binding.to_string(), "7", "8"),
        (
            "initial_values",
            variable.to_string(),
            "{\"kind\":\"integer\",\"value\":1}",
            "{\"kind\":\"integer\",\"value\":2}",
        ),
    ] {
        let repeated = format!("{{\"{id}\":{first},\"{id}\":{second}}}");
        let resources = if field == "resources" {
            repeated.as_str()
        } else {
            "{}"
        };
        let targets = if field == "targets" {
            repeated.as_str()
        } else {
            "{}"
        };
        let initial = if field == "initial_values" {
            repeated.as_str()
        } else {
            "{}"
        };
        let payload = format!(
            "{{\"resources\":{resources},\"targets\":{targets},\"initial_values\":{initial}}}"
        );
        assert!(
            serde_json::from_str::<BehaviorSlot<u64, u64>>(&payload).is_err(),
            "duplicate {field} must not discard the first value"
        );
    }
    for ty in [
        PinType::Integer,
        PinType::Number,
        PinType::Boolean,
        PinType::String,
        PinType::Text,
        PinType::Name,
        PinType::Color,
        PinType::Vector,
    ] {
        assert!(AuthorValue::None.validate_type(ty).is_err());
    }
    assert!(AuthorValue::None.validate_type(PinType::Object).is_ok());
    assert!(AuthorValue::None.validate_type(PinType::Any).is_ok());
}

#[test]
fn public_query_pruning_keeps_short_variable_metadata_and_preserves_other_domains() {
    let (host, _) = fixture();
    let mut body: EmbeddedBehavior<ProjectDomainAssetReference, u64> = fresh_author_behavior();
    let mut ids = SequenceIdGenerator::new(820_000);
    let variable = VariableDeclaration {
        id: ids.generate(),
        name: "large".into(),
        data_type: PinType::Text,
        default: AuthorValue::Text("x".repeat(64 * 1024)),
    };
    body.definition.variables.push(variable.clone());
    let mut snapshot = shared_behavior_snapshot(host.owner, 0, Some(&body), &host).unwrap();
    let mut ui = snapshot.nodes[0].clone();
    ui.reference = local(host.owner, 7);
    ui.kind = name("ui.widget");
    ui.properties.insert(
        name("ui.large"),
        SemanticProperty {
            value: SemanticValue::Text("y".repeat(64 * 1024)),
            mutable: true,
            sensitive: false,
        },
    );
    let unchanged = ui.clone();
    snapshot.nodes.push(ui);
    prune_behavior_snapshot_for_query(&mut snapshot);
    let node = snapshot
        .nodes
        .iter()
        .find(|node| {
            node.reference == member_ref(host.owner, body.definition.id, "variables", variable.id)
        })
        .unwrap();
    assert_eq!(
        node.properties[&name("behavior.type")].value,
        SemanticValue::Text("text".into())
    );
    assert_eq!(
        node.properties[&name("behavior.name")].value,
        SemanticValue::Text("large".into())
    );
    assert!(
        node.properties
            .contains_key(&name("behavior.omitted_large_values"))
    );
    assert!(snapshot.nodes.contains(&unchanged));
    assert_eq!(body.definition.variables[0].default, variable.default);
}

#[test]
fn fresh_standalone_mode_advertises_epoch_nine_but_old_images_keep_their_floor() {
    let mut ids = SequenceIdGenerator::new(830_000);
    let asset = ids.generate();
    let old = BlueprintProjectAdapter::new();
    let modern = BlueprintProjectAdapter::definition_authoring();
    assert_eq!(old.minimum_project_epoch(), 3);
    assert_eq!(modern.minimum_project_epoch(), 9);
    let old_bytes = old.create_document(asset).unwrap();
    let modern_bytes = modern.create_document(asset).unwrap();
    assert_eq!(modern.minimum_document_epoch(&old_bytes).unwrap(), 3);
    assert_eq!(modern.minimum_document_epoch(&modern_bytes).unwrap(), 8);
}

#[test]
fn local_reference_create_one_candidate_contains_binding_slot_and_exact_graph_node_and_rejects_foreign()
 {
    let mut ids = SequenceIdGenerator::new(9_900_000);
    let host = Host {
        owner: ids.next_raw(),
        live: [7].into(),
    };
    let body: EmbeddedBehavior<ProjectDomainAssetReference, u64> = fresh_author_behavior();
    let graph = body.definition.graphs[0].id;
    let target = blueprint_editor::graph_semantic_ref(
        host.owner,
        GraphTarget::Definition {
            definition: body.definition.id,
            graph,
        },
    );
    let request = request(
        target,
        "behavior.local_reference_create",
        [
            (
                name("behavior.name"),
                SemanticValue::Text("Local Widget".into()),
            ),
            (
                name("behavior.target"),
                SemanticValue::Reference(Box::new(local(host.owner, 7))),
            ),
            (name("blueprint.position_x"), SemanticValue::Number(40.)),
            (name("blueprint.position_y"), SemanticValue::Number(80.)),
        ]
        .into(),
        0,
    );
    let result = apply_behavior_request(host.owner, 0, Some(&body), &request, &host).unwrap();
    let next = result.behavior.as_ref().unwrap();
    assert_eq!(next.definition.bindings.len(), 1);
    let binding = next.definition.bindings[0].id;
    assert_eq!(next.slot.targets[&binding], 7);
    let node = &next.definition.graphs[0].data.nodes[0];
    assert_eq!(node.position, [40., 80.]);
    assert_eq!(node.property, NodeProperty::Binding(Some(binding)));
    assert_eq!(node.pin(0).unwrap().data_type, PinType::Handle);
    assert!(!result.diff.changes.is_empty());
    assert!(body.definition.bindings.is_empty());
    let mut bad = request.clone();
    bad.arguments.insert(
        name("behavior.target"),
        SemanticValue::Reference(Box::new(local(ids.next_raw(), 7))),
    );
    assert!(apply_behavior_request(host.owner, 0, Some(&body), &bad, &host).is_err());
    assert!(body.slot.targets.is_empty());
}

#[test]
fn explicit_task_wrapper_retains_body_public_identity_and_moved_event_entry() {
    let mut ids = SequenceIdGenerator::new(99302100);
    let mut definition = BlueprintDefinition::new(ids.generate());
    let main: GraphId = ids.generate();
    let body: GraphId = ids.generate();
    definition.graphs.push(GraphDefinition {
        id: main,
        name: "main".into(),
        locals: vec![],
        data: GraphData::default(),
    });
    let entry = NodeData::new(ids.generate(), NodeTemplate::BeginPlay, [0., 0.]);
    let print = NodeData::new(ids.generate(), NodeTemplate::PrintString, [220., 0.]);
    let old_entry = entry.clone();
    let old_print = print.clone();
    definition.graphs.push(GraphDefinition {
        id: body,
        name: "LegacyMounted".into(),
        locals: vec![],
        data: GraphData {
            connections: vec![ConnectionData {
                from_node: entry.id,
                from_pin: entry.pins[0],
                to_node: print.id,
                to_pin: print.pins[0],
            }],
            nodes: vec![entry, print],
        },
    });
    let event: EventId = ids.generate();
    let export: ExportId = ids.generate();
    definition.events.push(EventDeclaration {
        host_event: None,
        entry: None,
        id: event,
        name: "Mounted".into(),
        parameters: vec![],
    });
    definition.handlers.push(EventHandlerDeclaration {
        id: ids.generate(),
        event,
        graph: body,
        entry: old_entry.id,
        target: None,
        host_event: "ui.mount".into(),
    });
    definition.interfaces.push(InterfaceDeclaration {
        id: export,
        name: "RefreshOnce".into(),
        kind: InterfaceKind::Task,
        inputs: vec![],
        outputs: vec![],
        graph: Some(body),
        variable: None,
        event: None,
    });
    let before = definition.clone();
    assert!(blueprint_editor::main_event_graph::plan_main_event_graph(&definition, main).is_err());
    let plan = blueprint_editor::main_event_graph::plan_main_event_graph_with_task_wrappers(
        &definition,
        main,
        true,
    )
    .unwrap();
    assert_eq!(definition, before);
    assert_eq!(plan.definition.interfaces, definition.interfaces);
    assert!(!plan.graph_map.contains_key(&body));
    let (moved, new_task, call) = plan.task_wrappers[&body];
    assert_eq!(moved, old_entry.id);
    assert_ne!(new_task, moved);
    let task = plan
        .definition
        .graphs
        .iter()
        .find(|g| g.id == body)
        .unwrap();
    assert_eq!(
        task.data
            .nodes
            .iter()
            .find(|n| n.id == old_print.id)
            .unwrap(),
        &old_print
    );
    assert_eq!(task.data.connections[0].from_node, new_task);
    assert_eq!(task.data.connections[0].to_pin, old_print.pins[0]);
    let main_graph = plan
        .definition
        .graphs
        .iter()
        .find(|g| g.id == main)
        .unwrap();
    assert_eq!(
        main_graph
            .data
            .nodes
            .iter()
            .find(|n| n.id == moved)
            .unwrap()
            .pins,
        old_entry.pins
    );
    assert_eq!(
        main_graph
            .data
            .nodes
            .iter()
            .find(|n| n.id == call)
            .unwrap()
            .property,
        NodeProperty::Export(Some(export))
    );
    let owner = blueprint::SourceOwner {
        project: ids.next_raw(),
        resource: ids.next_raw(),
        definition: definition.id,
    };
    let program = compile_program(CompileProgramInput {
        owner,
        definition: &plan.definition,
        initial_values: &BTreeMap::new(),
        bindings: &BTreeMap::new(),
        host_specs: &[],
        module: CompileModuleKind::Ui,
    })
    .unwrap();
    assert_eq!(program.startup.len(), 1);
    assert_eq!(program.entries[&program.startup[0]].graph, main);
    assert!(
        program
            .entries
            .values()
            .any(|entry| entry.graph == body && entry.node == format!("editor_{new_task}"))
    );
    definition.interfaces[0].kind = InterfaceKind::Function;
    assert!(
        blueprint_editor::main_event_graph::plan_main_event_graph_with_task_wrappers(
            &definition,
            main,
            true
        )
        .is_err()
    );
}

#[test]
fn library_first_event_creates_one_main_and_later_events_share_it() {
    let mut ids = SequenceIdGenerator::new(99555000);
    let asset = ids.generate();
    let adapter = BlueprintLibraryProjectAdapter::main_event_authoring();
    let mut library = blueprint_editor::library_document::decode_library(
        &adapter.create_document(asset).unwrap(),
    )
    .unwrap();
    let events: [EventId; 2] = [ids.generate(), ids.generate()];
    for (index, id) in events.into_iter().enumerate() {
        library.definition.events.push(EventDeclaration {
            host_event: None,
            entry: None,
            id,
            name: format!("custom{index}"),
            parameters: vec![],
        });
    }
    let mut bytes = blueprint_editor::library_document::encode_library(&library).unwrap();
    for (revision, event) in events.into_iter().enumerate() {
        let action = request(
            behavior_owner_ref(asset.into_raw()),
            "behavior.event_handler_ensure",
            [(
                name("behavior.event"),
                SemanticValue::Reference(Box::new(member_ref(
                    asset.into_raw(),
                    library.definition.id,
                    "events",
                    event,
                ))),
            )]
            .into(),
            revision as u64,
        );
        bytes = adapter
            .apply_action(asset, &bytes, revision as u64, &action)
            .unwrap()
            .bytes;
    }
    let definition = blueprint_editor::library_document::decode_library(&bytes)
        .unwrap()
        .definition;
    let main = definition.main_event_graph.unwrap();
    assert_eq!(definition.handlers.len(), 2);
    assert!(definition.handlers.iter().all(|h| h.graph == main));
    assert_eq!(definition.graphs.len(), 1);
    assert_eq!(required_behavior_epoch(&definition), 12);
}
