#[path = "support/current.rs"]
mod current;
#[path = "support/format_environment.rs"]
mod format_environment;
use blueprint_editor::behavior::*;
use blueprint_editor::*;
use cell_id::{CellId, IdGenerator, IdGeneratorExt, SequenceIdGenerator};
use cell_project::{
    ProjectCommandError, ProjectDomainAdapter, ProjectDomainAssetReference,
    ProjectDomainPrepareContext, ProjectEditCursor, ProjectErrorCode,
};
use cell_semantics::*;
use current::*;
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
    fn share_local_reference(&self, existing: &u64, incoming: &u64) -> bool {
        existing == incoming
    }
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
        body.definition.graphs[0]
            .data
            .node_presentation(&body.definition.graphs[0].data.nodes[0])
            .position,
        body.definition.graphs[0]
            .data
            .node_presentation(&body.definition.graphs[0].data.nodes[1])
            .position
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
fn attachment_events_create_one_canvas_and_share_it() {
    let (host, _) = fixture();
    let first = request(
        behavior_owner_ref(host.owner),
        "behavior.event_handler_ensure",
        event_args(host.owner, 7),
        0,
    );
    let first =
        attachment_authoring::apply_attachment_request(host.owner, 0, None, &first, None, &host)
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
    let next = attachment_authoring::apply_attachment_request(
        host.owner,
        1,
        Some(&attached),
        &next,
        None,
        &host,
    )
    .unwrap()
    .attachment
    .unwrap();
    assert_eq!(next.slot_id, attached.slot_id);
    assert_eq!(next.inline_definition().unwrap().graphs.len(), 1);
    assert_eq!(next.inline_definition().unwrap().handlers.len(), 2);
    let current = request(
        behavior_owner_ref(host.owner),
        "behavior.event_handler_ensure",
        event_args(host.owner, 7),
        0,
    );
    let current =
        attachment_authoring::apply_attachment_request(host.owner, 0, None, &current, None, &host)
            .unwrap()
            .attachment
            .unwrap();
    assert_eq!(current.inline_definition().unwrap().graphs.len(), 1);
    assert!(
        current
            .inline_definition()
            .unwrap()
            .main_event_graph
            .is_some()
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
    assert_eq!(body.definition.graphs.len(), 1);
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
    assert_eq!(
        next.graph, handler.graph,
        "recreating a handler keeps the current shared event canvas"
    );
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
    let mut ids = SequenceIdGenerator::new(750_000);
    let asset = db::AssetId::from_raw(host.owner);
    let context = ProjectDomainPrepareContext::new(
        ids.generate(),
        asset,
        ids.generate(),
        ProjectEditCursor {
            session: ids.generate(),
            seq: 1,
        },
    );
    body = author_identity::with_confirmed_behavior_ids(asset, 1, &create, &context, || {
        apply_behavior_request(host.owner, 1, Some(&body), &create, &host)
    })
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
fn current_program_property_replay_matches_complete_diff_for_all_field_edits() {
    let mut ids = SequenceIdGenerator::new(700_000);
    let asset = ids.generate();
    let adapter = format_environment::prepared_adapter();
    let mut document = adapter
        .fixture_decode(&adapter.create_document(asset).unwrap())
        .unwrap();
    let graph = document.main_graph;
    let target = GraphTarget::Definition {
        definition: document.behavior.definition.id,
        graph,
    };
    let mut editor = BlueprintEditor::new();
    let node = editor.add_node(NodeTemplate::Text, math::Vec2::ZERO);
    editor.selected_node = None;
    document.behavior.definition.handlers.clear();
    document.behavior.definition.events.clear();
    document.behavior.definition.graphs[0].data = editor.to_graph_data().unwrap();
    let mut bytes = adapter.fixture_encode(&document).unwrap();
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
    let adapter = format_environment::prepared_adapter();
    let bytes = adapter.create_document(asset).unwrap();
    for path in ["root", "definition", "graph", "slot"] {
        let mut value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        match path {
            "root" => value["future"] = true.into(),
            "definition" => value["attachment"]["source"]["definition"]["future"] = true.into(),
            "graph" => {
                value["attachment"]["source"]["definition"]["graphs"][0]["future"] = true.into()
            }
            _ => value["attachment"]["slot"]["future"] = true.into(),
        };
        assert!(
            adapter
                .fixture_decode(&serde_json::to_vec(&value).unwrap())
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
    assert_eq!(
        next.definition.graphs[0]
            .data
            .node_presentation(node)
            .position,
        [40., 80.]
    );
    assert_eq!(node.property, NodeProperty::Binding(Some(binding)));
    assert_eq!(node.pin(0).unwrap().data_type, PinType::Handle);
    assert!(!result.diff.changes.is_empty());
    assert!(body.definition.bindings.is_empty());
    let mut repeat = request.clone();
    repeat.request_id = ids.generate();
    repeat.expected_revision = Some(1);
    repeat
        .arguments
        .insert(name("behavior.name"), SemanticValue::Text("Renamed".into()));
    let result = apply_behavior_request(host.owner, 1, Some(next), &repeat, &host).unwrap();
    let repeated = result.behavior.unwrap();
    assert_eq!(repeated.definition.bindings, next.definition.bindings);
    assert_eq!(repeated.slot.targets, next.slot.targets);
    let nodes = &repeated.definition.graphs[0].data.nodes;
    assert_eq!(nodes.len(), 2);
    assert_ne!(nodes[0].id, nodes[1].id);
    assert_eq!(nodes[0].property, nodes[1].property);
    assert_eq!(nodes[1].title, "Renamed");
    let asset = db::AssetId::from_raw(host.owner);
    let context = ProjectDomainPrepareContext::new(
        ids.generate(),
        asset,
        ids.generate(),
        ProjectEditCursor {
            session: ids.generate(),
            seq: 2,
        },
    );
    let editor = BlueprintEditor::from_graph_data(&next.definition.graphs[0].data).unwrap();
    let plan = author_commands::BlueprintAuthorPlan::from_kind_for_graph(
        asset,
        GraphTarget::Definition {
            definition: next.definition.id,
            graph,
        },
        &editor,
        author_commands::BlueprintEditKind::CreateConnected {
            template: NodeTemplate::HostCommand,
            node: node.id,
            pin: node.pins[0],
            position: math::Vec2::new(500., 80.),
            binding: author_commands::ConnectedBinding::HostTarget(
                blueprint::HostOperation::EffectSetEmitterRate,
            ),
        },
    )
    .unwrap()
    .unwrap();
    assert_eq!(plan.operation, "behavior.graph_actions");
    let action = SemanticActionRequest {
        request_id: ids.generate(),
        target: plan.target,
        operation: name(plan.operation),
        arguments: plan.arguments,
        expected_revision: Some(1),
        dry_run: false,
    };
    let applied = author_identity::with_confirmed_behavior_ids(asset, 1, &action, &context, || {
        apply_behavior_request(host.owner, 1, Some(next), &action, &host)
    })
    .unwrap();
    let after = applied.behavior.unwrap();
    let data = &after.definition.graphs[0].data;
    assert_eq!(data.nodes.len(), 2);
    assert_eq!(data.connections.len(), 1);
    let command = &data.nodes[1];
    let edge = &data.connections[0];
    assert_eq!(edge.from_node, node.id);
    assert_eq!(edge.from_pin, node.pins[0]);
    assert_eq!(edge.to_node, command.id);
    let input = command
        .pins
        .iter()
        .position(|pin| *pin == edge.to_pin)
        .unwrap();
    assert_eq!(command.pin(input).unwrap().id, "target");
    assert_eq!(next.definition.graphs[0].data.nodes.len(), 1);

    let mut bad = request.clone();
    bad.arguments.insert(
        name("behavior.target"),
        SemanticValue::Reference(Box::new(local(ids.next_raw(), 7))),
    );
    assert!(apply_behavior_request(host.owner, 0, Some(&body), &bad, &host).is_err());
    assert!(body.slot.targets.is_empty());
}

#[test]
fn library_first_event_creates_one_main_and_later_events_share_it() {
    let mut ids = SequenceIdGenerator::new(99555000);
    let asset = ids.generate();
    let adapter = BlueprintLibraryProjectAdapter::new();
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
}
