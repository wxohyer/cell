#[path = "support/current.rs"]
mod current;
use blueprint_editor::*;
use cell_id::{CellId, IdGeneratorExt, SequenceIdGenerator};
use cell_project::ProjectDomainAdapter;
use cell_semantics::{
    ActionStatus, SemanticActionRequest, SemanticName, SemanticProvider, SemanticQuery,
    SemanticValue,
};
use current::*;
use math::Vec2;
use std::collections::BTreeMap;

fn name(value: &str) -> SemanticName {
    value.parse().unwrap()
}
fn request(
    target: cell_semantics::SemanticRef,
    operation: &str,
    arguments: BTreeMap<SemanticName, SemanticValue>,
    revision: u64,
) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: SequenceIdGenerator::new(97000).generate(),
        target,
        operation: name(operation),
        arguments,
        expected_revision: Some(revision),
        dry_run: false,
    }
}
fn graph(ids: &mut SequenceIdGenerator, definition: DefinitionId) -> GraphTarget {
    GraphTarget::Definition {
        definition,
        graph: ids.generate(),
    }
}

#[test]
fn two_scoped_sessions_with_same_local_uuid_never_match_each_others_targets() {
    let mut ids = SequenceIdGenerator::new(90000);
    let owner: CellId = ids.generate::<db::AssetId>().into_raw();
    let definition = ids.generate();
    let a = graph(&mut ids, definition);
    let b = graph(&mut ids, definition);
    let mut editor = BlueprintEditor::new();
    let node = editor.add_node(NodeTemplate::Float, Vec2::ZERO);
    // Independent scopes intentionally model a hostile reused ID. A single persistent Definition rejects it.
    let mut first = BlueprintEditSession::new_for_graph(owner, a, 0, editor.clone());
    let mut second = BlueprintEditSession::new_for_graph(owner, b, 0, editor);
    let args = BTreeMap::from([
        (
            name("blueprint.property_name"),
            SemanticValue::Text("blueprint.value".into()),
        ),
        (name("blueprint.property_value"), SemanticValue::Number(42.)),
    ]);
    let edit = request(
        node_semantic_ref(owner, a, node),
        "blueprint.property_set",
        args,
        0,
    );
    assert!(second.apply_action(&edit).is_err());
    assert_eq!(second.revision(), 0);
    assert_eq!(
        second.editor().node(node).unwrap().property,
        NodeProperty::Float(1.)
    );
    let applied = first.apply_action(&edit).unwrap();
    assert_eq!(applied.status, ActionStatus::Applied);
    assert_eq!(
        first.editor().node(node).unwrap().property,
        NodeProperty::Float(42.)
    );
    let wrong_scope = SemanticQuery {
        scope: Some(graph_semantic_ref(owner, b)),
        include_descendants: true,
        ..Default::default()
    };
    assert!(first.snapshot(&wrong_scope).is_err());
    let snapshot = first.snapshot(&SemanticQuery::default()).unwrap();
    assert!(
        snapshot
            .nodes
            .iter()
            .all(|node| match &node.reference.identity {
                cell_semantics::SemanticIdentity::DocumentPath { path, .. } =>
                    path.as_str().starts_with(&a.graph_path()),
                _ => false,
            })
    );
}

#[test]
fn foreign_graph_batch_and_connection_are_rejected_atomically() {
    let mut ids = SequenceIdGenerator::new(91000);
    let owner = ids.generate::<db::AssetId>().into_raw();
    let definition = ids.generate();
    let a = graph(&mut ids, definition);
    let b = graph(&mut ids, definition);
    let mut editor = BlueprintEditor::new();
    let source = editor.add_node(NodeTemplate::Float, Vec2::ZERO);
    let target = editor.add_node(NodeTemplate::Add, Vec2::ZERO);
    let before = editor.to_graph_data().unwrap();
    let registry = BlueprintNodeRegistry::new();
    let batch = request(
        graph_semantic_ref(owner, a),
        "blueprint.nodes_delete",
        BTreeMap::from([(
            name("blueprint.nodes"),
            SemanticValue::List(vec![
                SemanticValue::Reference(Box::new(node_semantic_ref(owner, a, source))),
                SemanticValue::Reference(Box::new(node_semantic_ref(owner, b, target))),
            ]),
        )]),
        0,
    );
    assert!(apply_semantic_request_for_graph(&mut editor, &registry, owner, a, &batch).is_err());
    assert_eq!(editor.to_graph_data().unwrap(), before);
    let connect = request(
        pin_semantic_ref(
            owner,
            a,
            source,
            editor.node(source).unwrap().pin_id(0).unwrap(),
        ),
        "blueprint.pin_connect",
        BTreeMap::from([(
            name("blueprint.target_pin"),
            SemanticValue::Reference(Box::new(pin_semantic_ref(
                owner,
                b,
                target,
                editor.node(target).unwrap().pin_id(0).unwrap(),
            ))),
        )]),
        0,
    );
    assert!(apply_semantic_request_for_graph(&mut editor, &registry, owner, a, &connect).is_err());
    assert_eq!(editor.to_graph_data().unwrap(), before);
}

#[test]
fn current_program_roundtrip_and_compile_facade_keep_identity() {
    let adapter = BlueprintProjectAdapter::new();
    let editor = BlueprintEditor::default();
    let bytes = adapter.encode(&editor).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(json["schema_version"], 1);
    assert!(json.get("graphs").is_none());
    assert!(json.get("view_origin").is_none());
    assert_eq!(
        adapter.encode(&adapter.decode(&bytes).unwrap()).unwrap(),
        bytes
    );
    let data = editor.to_graph_data().unwrap();
    let projected = BlueprintEditor::from_graph_data(&data).unwrap();
    assert_eq!(projected.to_graph_data().unwrap(), data);
    let direct = compile_graph_data(&data).unwrap();
    let old = editor.compile_runtime_graph().unwrap();
    assert_eq!(direct.graph, old.graph);
    assert_eq!(direct.entry, old.entry);
    let mut ids = SequenceIdGenerator::new(92000);
    let graph = ids.generate();
    let definition = BlueprintDefinition {
        main_event_graph: None,
        types: vec![],
        variables: vec![],
        events: vec![],
        interfaces: vec![],
        handlers: vec![],
        bindings: vec![],
        imports: vec![],
        library_imports: vec![],
        id: ids.generate(),
        graphs: vec![GraphDefinition {
            locals: Vec::new(),
            id: graph,
            name: "main".into(),
            data,
        }],
    };
    assert_eq!(
        compile_definition_graph(&definition, graph).unwrap().graph,
        old.graph
    );
    assert!(compile_definition_graph(&definition, ids.generate()).is_err());
}

#[test]
fn current_graph_operations_reject_foreign_addresses_and_fragment_remains_strict() {
    let mut ids = SequenceIdGenerator::new(93000);
    let asset: db::AssetId = ids.generate();
    let definition = ids.generate();
    let graph = graph(&mut ids, definition);
    let adapter = BlueprintProjectAdapter::new();
    let mut editor = BlueprintEditor::new();
    let node = editor.add_node(NodeTemplate::Float, Vec2::ZERO);
    let bytes = adapter.encode(&editor).unwrap();
    let edit = request(
        node_semantic_ref(asset.into_raw(), graph, node),
        "blueprint.node_move",
        BTreeMap::from([
            (name("blueprint.position_x"), SemanticValue::Number(3.)),
            (name("blueprint.position_y"), SemanticValue::Number(4.)),
        ]),
        0,
    );
    assert!(adapter.apply_action(asset, &bytes, 0, &edit).is_err());
    let mut payload: serde_json::Value =
        serde_json::from_str(&copy_blueprint_fragment(&editor, &[node]).unwrap()).unwrap();
    payload["nodes"][0]["unknown_field"] = true.into();
    let paste = request(
        graph_semantic_ref(asset.into_raw(), fixture_graph()),
        "blueprint.fragment_paste",
        BTreeMap::from([
            (
                name("blueprint.payload"),
                SemanticValue::Text(payload.to_string()),
            ),
            (name("blueprint.offset_x"), SemanticValue::Number(0.)),
            (name("blueprint.offset_y"), SemanticValue::Number(0.)),
        ]),
        0,
    );
    assert!(adapter.apply_action(asset, &bytes, 0, &paste).is_err());
    assert_eq!(adapter.encode(&editor).unwrap(), bytes);
}

#[test]
fn scoped_revision_overflow_and_property_replay_cannot_mutate_or_retarget() {
    let mut ids = SequenceIdGenerator::new(94000);
    let asset: db::AssetId = ids.generate();
    let definition = ids.generate();
    let a = graph(&mut ids, definition);
    let b = graph(&mut ids, definition);
    let mut editor = BlueprintEditor::new();
    let node = editor.add_node(NodeTemplate::Float, Vec2::ZERO);
    // Authorized persisted snapshots have no transient editor selection.
    editor.selected_node = None;
    let arguments = BTreeMap::from([
        (
            name("blueprint.property_name"),
            SemanticValue::Text("blueprint.value".into()),
        ),
        (name("blueprint.property_value"), SemanticValue::Number(42.)),
    ]);
    let mut overflow =
        BlueprintEditSession::new_for_graph(asset.into_raw(), a, u64::MAX, editor.clone());
    let edit = request(
        node_semantic_ref(asset.into_raw(), a, node),
        "blueprint.property_set",
        arguments.clone(),
        u64::MAX,
    );
    assert!(overflow.apply_action(&edit).is_err());
    assert_eq!(overflow.revision(), u64::MAX);
    assert_eq!(
        overflow.editor().to_graph_data().unwrap(),
        editor.to_graph_data().unwrap()
    );
    let mut session = BlueprintEditSession::new_for_graph(asset.into_raw(), a, 0, editor.clone());
    let edit = request(
        node_semantic_ref(asset.into_raw(), a, node),
        "blueprint.property_set",
        arguments,
        0,
    );
    session.apply_action(&edit).unwrap();
    let adapter = BlueprintProjectAdapter::new();
    let GraphTarget::Definition { definition, graph } = a;
    let mut body = BlueprintDefinition::new(definition);
    body.graphs.push(GraphDefinition {
        locals: Vec::new(),
        id: graph,
        name: "main".into(),
        data: editor.to_graph_data().unwrap(),
    });
    let mut document = AuthorProgramFixture {
        slot_id: cell_id::SystemIdGenerator.generate(),
        schema_version: program_document::BLUEPRINT_PROGRAM_SCHEMA_VERSION,
        behavior: EmbeddedBehavior {
            definition: body,
            slot: BehaviorSlot::default(),
        },
        main_graph: graph,
    };
    let published = adapter
        .apply_action(asset, &adapter.fixture_encode(&document).unwrap(), 0, &edit)
        .unwrap();
    document = adapter.fixture_decode(&published.bytes).unwrap();
    assert_eq!(
        document.behavior.definition.graph(graph).unwrap(),
        &session.editor().to_graph_data().unwrap()
    );
    let projected = adapter
        .replay_confirmed_property_for_graph(asset, a, 0, &editor, &edit, &published.diff)
        .unwrap();
    assert_eq!(
        projected.to_graph_data().unwrap(),
        session.editor().to_graph_data().unwrap()
    );
    assert!(
        adapter
            .replay_confirmed_property_for_graph(asset, b, 0, &editor, &edit, &published.diff)
            .is_none()
    );
    let plan = blueprint_editor::author_commands::BlueprintAuthorPlan::from_kind_for_graph(
        asset,
        a,
        &editor,
        BlueprintEditKind::Delete { node },
    )
    .unwrap()
    .unwrap();
    assert_eq!(plan.graph, a);
    assert_eq!(plan.target, node_semantic_ref(asset.into_raw(), a, node));
}
