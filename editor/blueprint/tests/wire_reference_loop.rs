//! Current 1.0 wire lifecycle through the real Native Provider and Commands.
//! Fresh Provider reopen is process-local; this is not GUI/browser acceptance.
#![cfg(all(feature = "memory-first-authoring", not(target_arch = "wasm32")))]
use blueprint_editor::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_semantics::*;
use cell_storage::OperationContext;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::Arc,
};
const ROOT: &str =
    "/Volumes/App/codex/cell-blueprint-storage-700-20261030/s1b/2026-10-31/provider-wire";
const PROFILE: &str = "qa.s1b.wire-current.v1";
const LIMIT: usize = 32 * 1024 * 1024;
fn provider(directory: &std::path::Path) -> ProjectStoreProviderHandle {
    let provider: ProjectStoreProviderHandle = Arc::new(
        DesktopProjectStoreProvider::with_user_state_root(directory.join("user-state")),
    );
    provider
        .register_domain_adapters(vec![Arc::new(BlueprintProjectAdapter::new())])
        .unwrap();
    provider
        .register_creation_template(Arc::new(
            BlueprintCreationTemplate::new(
                PROFILE,
                vec![ProjectTemplateAsset {
                    kind: db::AssetKind::Blueprint,
                    path: db::AssetPath::new("Graphs/Wire.bp").unwrap(),
                    display_name: "Wire".into(),
                }],
            )
            .unwrap(),
        ))
        .unwrap();
    provider
}
async fn author(session: &ProjectSessionHandle, asset: db::AssetId) -> ProjectAuthorDocument {
    session
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project: session.manifest().project_id,
                asset,
                expected_project_revision: session.current_project_revision().unwrap(),
                max_bytes: LIMIT as u64,
            },
            OperationContext::default(),
        )
        .await
        .unwrap()
}
fn raw(author: &ProjectAuthorDocument) -> Vec<u8> {
    author.document.bytes.materialize(LIMIT).unwrap().to_vec()
}
async fn execute(
    session: &ProjectSessionHandle,
    command: ProjectCommand,
    label: &str,
) -> Result<ProjectSessionEditResult, ProjectSessionPortError> {
    let id = SystemIdGenerator.generate();
    let result = session
        .accept_session_edit(
            id,
            command,
            label.into(),
            session.current_project_revision().unwrap(),
            session.edit_cursor().unwrap(),
        )
        .await;
    println!("WIRE_COMMAND label={label} cid={id} result={result:?}");
    result
}
async fn create_node(
    session: &ProjectSessionHandle,
    asset: db::AssetId,
    template: NodeTemplate,
) -> NodeData {
    let before = author(session, asset).await;
    let doc = decode_program(&raw(&before)).unwrap();
    let definition = doc.attachment.inline_definition().unwrap();
    let graph = doc.main_graph;
    let known: BTreeSet<_> = definition
        .graph(graph)
        .unwrap()
        .nodes
        .iter()
        .map(|n| n.id)
        .collect();
    let request = SemanticActionRequest {
        request_id: SystemIdGenerator.generate(),
        target: graph_semantic_ref(
            asset.into_raw(),
            GraphTarget::Definition {
                definition: definition.id,
                graph,
            },
        ),
        operation: "blueprint.node_create".parse().unwrap(),
        arguments: BTreeMap::from([(
            "blueprint.node_kind".parse().unwrap(),
            SemanticValue::Text(
                BlueprintNodeRegistry::new()
                    .definition(template)
                    .kind
                    .to_string(),
            ),
        )]),
        expected_revision: Some(before.document.revision),
        dry_run: false,
    };
    let result = execute(
        session,
        ProjectCommand::ApplySemanticAction { asset, request },
        "create current node",
    )
    .await
    .unwrap();
    assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
    let current = decode_program(&raw(&author(session, asset).await)).unwrap();
    let made: Vec<_> = current
        .attachment
        .inline_definition()
        .unwrap()
        .graph(graph)
        .unwrap()
        .nodes
        .iter()
        .filter(|n| !known.contains(&n.id))
        .cloned()
        .collect();
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].template, template);
    made.into_iter().next().unwrap()
}
fn oracle(
    model: &BlueprintProgramDocument,
    from: (NodeId, BlueprintPinId),
    to: Option<(NodeId, BlueprintPinId)>,
) -> BlueprintProgramDocument {
    let mut expected = model.clone();
    let graph = expected.main_graph;
    let data = &mut expected
        .attachment
        .inline_definition_mut()
        .unwrap()
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data;
    let node = data.nodes.iter().find(|n| n.id == from.0).unwrap();
    let pin = node.pin(node.pin_index(from.1).unwrap()).unwrap();
    let direction = pin.direction;
    let flow = pin.data_type == PinType::Flow;
    if let Some(to) = to {
        let edge = ConnectionData {
            from_node: from.0,
            from_pin: from.1,
            to_node: to.0,
            to_pin: to.1,
        };
        if !data.connections.contains(&edge) {
            data.connections.retain(|old| {
                if flow {
                    old.from_node != from.0 || old.from_pin != from.1
                } else {
                    old.to_node != to.0 || old.to_pin != to.1
                }
            });
            data.connections.push(edge);
        }
    } else {
        data.connections.retain(|edge| match direction {
            PinDirection::Output => edge.from_node != from.0 || edge.from_pin != from.1,
            PinDirection::Input => edge.to_node != from.0 || edge.to_pin != from.1,
        });
    }
    data.presentation
        .routes
        .retain(|_, route| data.connections.contains(&route.connection));
    expected
}
async fn assert_query(
    session: &ProjectSessionHandle,
    asset: db::AssetId,
    expected: &BlueprintProgramDocument,
) {
    let current = author(session, asset).await;
    assert_eq!(raw(&current), encode_program(expected).unwrap());
    let definition = expected.attachment.inline_definition().unwrap();
    let graph = GraphTarget::Definition {
        definition: definition.id,
        graph: expected.main_graph,
    };
    let data = definition.graph(expected.main_graph).unwrap();
    let view = session
        .query_domain(ProjectDomainQuery::new(asset))
        .await
        .unwrap();
    let node = view
        .snapshot
        .nodes
        .iter()
        .find(|n| n.reference == graph_semantic_ref(asset.into_raw(), graph))
        .unwrap();
    assert_eq!(
        node.properties
            .get(
                &"blueprint.connection_count"
                    .parse::<cell_semantics::SemanticName>()
                    .unwrap()
            )
            .unwrap()
            .value,
        SemanticValue::Integer(data.connections.len() as i64)
    );
    let actual: BTreeSet<_> = view
        .snapshot
        .nodes
        .iter()
        .flat_map(|n| &n.relations)
        .filter(|r| r.kind.as_str() == "blueprint.connected_to")
        .map(|r| (r.source.clone(), r.target.clone()))
        .collect();
    let wanted: BTreeSet<_> = data
        .connections
        .iter()
        .map(|e| {
            (
                pin_semantic_ref(asset.into_raw(), graph, e.from_node, e.from_pin),
                pin_semantic_ref(asset.into_raw(), graph, e.to_node, e.to_pin),
            )
        })
        .collect();
    assert_eq!(actual, wanted);
}
async fn wire(
    session: &ProjectSessionHandle,
    asset: db::AssetId,
    model: &mut BlueprintProgramDocument,
    from: (NodeId, BlueprintPinId),
    to: Option<(NodeId, BlueprintPinId)>,
) {
    let before = author(session, asset).await;
    let expected = oracle(model, from, to);
    let unchanged = encode_program(model).unwrap() == encode_program(&expected).unwrap();
    let cursor = session.edit_cursor().unwrap();
    let history = session.history_state().unwrap();
    let definition = model.attachment.inline_definition().unwrap();
    let target = GraphTarget::Definition {
        definition: definition.id,
        graph: model.main_graph,
    };
    let request = SemanticActionRequest {
        request_id: SystemIdGenerator.generate(),
        target: pin_semantic_ref(asset.into_raw(), target, from.0, from.1),
        operation: if to.is_some() {
            "blueprint.pin_connect"
        } else {
            "blueprint.pin_disconnect"
        }
        .parse()
        .unwrap(),
        arguments: to
            .map(|(node, pin)| {
                BTreeMap::from([(
                    "blueprint.target_pin".parse().unwrap(),
                    SemanticValue::Reference(Box::new(pin_semantic_ref(
                        asset.into_raw(),
                        target,
                        node,
                        pin,
                    ))),
                )])
            })
            .unwrap_or_default(),
        expected_revision: Some(before.document.revision),
        dry_run: false,
    };
    let result = execute(
        session,
        ProjectCommand::ApplySemanticAction { asset, request },
        "current wire",
    )
    .await
    .unwrap();
    assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
    if unchanged {
        assert_eq!(session.edit_cursor().unwrap(), cursor);
        assert_eq!(session.history_state().unwrap(), history);
        assert!(result.changes.is_empty());
        assert_eq!(result.from, result.to);
    }
    *model = expected;
    assert_query(session, asset, model).await;
}
async fn preserve(
    session: &ProjectSessionHandle,
    asset: db::AssetId,
    expected: &BlueprintProgramDocument,
) {
    let id = SystemIdGenerator.generate();
    let plan = session
        .prepare_session_save_scoped_with_history(
            id,
            ProjectSessionSaveScope::Project,
            ProjectSessionSaveHistory::Preserve,
            "current wire Preserve".into(),
            session.current_project_revision().unwrap(),
            session.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    let result = session.apply_prepared_session_save(plan).await.unwrap();
    assert_eq!(result.command.status, ProjectCommandStatus::Applied);
    let revision = session
        .current_catalog()
        .unwrap()
        .assets
        .get(&asset)
        .unwrap()
        .current_revision
        .unwrap();
    let saved = session
        .read_saved_author_document(
            ProjectSavedAuthorDocumentRequest {
                project: session.manifest().project_id,
                asset,
                revision,
                expected_project_revision: session.current_project_revision().unwrap(),
                max_bytes: LIMIT as u64,
            },
            OperationContext::default(),
        )
        .await
        .unwrap();
    assert_eq!(saved.bytes, encode_program(expected).unwrap());
    let cursor = session.edit_cursor().unwrap();
    assert_eq!(session.flush_session_recovery().await.unwrap(), cursor.seq);
}
async fn lifecycle() {
    let adapter = BlueprintProjectAdapter::new();
    assert_eq!(adapter.persistence_descriptor().unwrap().delta_version, 1);
    let root = std::env::var_os("CELL_WIRE_QA_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(ROOT));
    std::fs::create_dir_all(&root).unwrap();
    let id: ProjectCommandId = SystemIdGenerator.generate();
    let directory = root.join(id.to_string());
    std::fs::create_dir(&directory).unwrap();
    println!("WIRE_PROVIDER_ARTIFACT {}", directory.display());
    let store = provider(&directory);
    let locator = ProjectLocator::DesktopPath(directory.join("wire.cell"));
    let request = ProjectLifecycleRequest::create_with_profile(
        ProjectCreateRequest {
            name: "Current wire lifecycle".into(),
            locator: Some(locator.clone()),
        },
        PROFILE.into(),
    );
    let created = ProjectLifecycleCommands::trusted_local(store.as_ref())
        .execute(request)
        .await;
    let session = match created.outcome {
        ProjectLifecycleOutcome::Created(session) => session,
        ProjectLifecycleOutcome::Rejected(error)
        | ProjectLifecycleOutcome::Unknown(error)
        | ProjectLifecycleOutcome::CreatedNeedsOpen { error, .. } => {
            panic!("real Provider create failed: {error:?}")
        }
    };
    let asset = *session
        .current_catalog()
        .unwrap()
        .assets
        .keys()
        .next()
        .unwrap();
    let a = create_node(&session, asset, NodeTemplate::Float).await;
    let b = create_node(&session, asset, NodeTemplate::Float).await;
    let add = create_node(&session, asset, NodeTemplate::Add).await;
    let p = create_node(&session, asset, NodeTemplate::PrintString).await;
    let q = create_node(&session, asset, NodeTemplate::PrintString).await;
    let mut model = decode_program(&raw(&author(&session, asset).await)).unwrap();
    let ready = model
        .attachment
        .inline_definition()
        .unwrap()
        .graph(model.main_graph)
        .unwrap()
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::BeginPlay)
        .unwrap()
        .clone();
    wire(
        &session,
        asset,
        &mut model,
        (a.id, a.pins[0]),
        Some((add.id, add.pins[0])),
    )
    .await;
    let first = model.clone();
    wire(
        &session,
        asset,
        &mut model,
        (a.id, a.pins[0]),
        Some((add.id, add.pins[0])),
    )
    .await;
    wire(
        &session,
        asset,
        &mut model,
        (b.id, b.pins[0]),
        Some((add.id, add.pins[0])),
    )
    .await;
    let replacement = model.clone();
    assert_eq!(
        execute(&session, ProjectCommand::Undo, "Undo wire replacement")
            .await
            .unwrap()
            .status,
        ProjectSessionEditStatus::AcceptedInSession
    );
    assert_query(&session, asset, &first).await;
    assert_eq!(
        execute(&session, ProjectCommand::Redo, "Redo wire replacement")
            .await
            .unwrap()
            .status,
        ProjectSessionEditStatus::AcceptedInSession
    );
    assert_query(&session, asset, &replacement).await;
    wire(
        &session,
        asset,
        &mut model,
        (a.id, a.pins[0]),
        Some((add.id, add.pins[1])),
    )
    .await;
    wire(
        &session,
        asset,
        &mut model,
        (ready.id, ready.pins[0]),
        Some((p.id, p.pins[0])),
    )
    .await;
    wire(
        &session,
        asset,
        &mut model,
        (ready.id, ready.pins[0]),
        Some((q.id, q.pins[0])),
    )
    .await;
    let before_disconnect = model.clone();
    wire(&session, asset, &mut model, (b.id, b.pins[0]), None).await;
    wire(&session, asset, &mut model, (b.id, b.pins[0]), None).await;
    preserve(&session, asset, &model).await;
    let expected_history = session.history_state().unwrap();
    let expected_cursor = session.edit_cursor().unwrap();
    drop(session);
    drop(store);
    let store = provider(&directory);
    let session = store
        .open_project(locator.clone(), ProjectAccessMode::Writable)
        .await
        .unwrap();
    assert_eq!(session.edit_cursor().unwrap(), expected_cursor);
    assert_eq!(session.history_state().unwrap(), expected_history);
    assert_query(&session, asset, &model).await;
    assert_eq!(
        execute(&session, ProjectCommand::Undo, "cold Undo disconnect")
            .await
            .unwrap()
            .status,
        ProjectSessionEditStatus::AcceptedInSession
    );
    assert_query(&session, asset, &before_disconnect).await;
    preserve(&session, asset, &before_disconnect).await;
    drop(session);
    drop(store);
    let store = provider(&directory);
    let session = store
        .open_project(locator, ProjectAccessMode::Writable)
        .await
        .unwrap();
    assert_query(&session, asset, &before_disconnect).await;
    assert_eq!(
        execute(
            &session,
            ProjectCommand::Redo,
            "cold Redo after Undo Preserve"
        )
        .await
        .unwrap()
        .status,
        ProjectSessionEditStatus::AcceptedInSession
    );
    assert_query(&session, asset, &model).await;
}
#[test]
#[ignore = "opt-in real Native filesystem Provider current wire lifecycle"]
fn current_wire_provider_undo_save_reopen_and_redo() {
    pollster::block_on(lifecycle());
}
