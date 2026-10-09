use super::*;
use cell_id::IdGeneratorExt;
use cell_project::{ProjectCommand, ProjectStoreProvider};
use cell_semantics::{SemanticRef, SemanticValue};
pub(super) fn context(session: &ProjectSessionHandle) -> HostContext<'_> {
    HostContext {
        session: Some(session.clone()),
        session_generation: 0,
        state: json!({}),
        busy: false,
        runtime_access: None,
        authorize: &|_, _| true,
    }
}
fn dispatch(app: &mut Automation, session: &ProjectSessionHandle, request: Request) -> Reply {
    app.dispatch(
        Envelope {
            format_generation: db::CELL_FORMAT_GENERATION.into(),
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request,
        },
        &context(session),
        &mut |_| Ok(json!({})),
    )
}
pub(super) fn run(app: &mut Automation, session: &ProjectSessionHandle, request: Request) -> Value {
    let start = dispatch(app, session, request).unwrap();
    let id = start["operation"].as_str().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        app.pump(context(session), &mut |_| Ok(json!({})));
        let receipt = dispatch(
            app,
            session,
            Request::Operation {
                operation: id.into(),
            },
        )
        .unwrap();
        if receipt["receipt"]["state"] != "pending" {
            assert_eq!(receipt["receipt"]["state"], "completed", "{receipt}");
            let result = receipt["receipt"]["result"].clone();
            dispatch(
                app,
                session,
                Request::OperationAck {
                    operation: id.into(),
                },
            )
            .unwrap();
            return result;
        }
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
}
pub(super) fn query(
    app: &mut Automation,
    session: &ProjectSessionHandle,
    asset: db::AssetId,
) -> cell_project::ProjectDomainView {
    serde_json::from_value(run(
        app,
        session,
        Request::Query {
            query: cell_project::ProjectDomainQuery::new(asset),
        },
    ))
    .unwrap()
}
#[cfg(feature = "memory-authoring-test")]
pub(super) type AuthorBaseline = (
    cell_project::ProjectEditCursor,
    cell_project::ProjectHistoryState,
);
#[cfg(not(feature = "memory-authoring-test"))]
pub(super) type AuthorBaseline = ();

pub(super) fn author_baseline(session: &ProjectSessionHandle) -> AuthorBaseline {
    #[cfg(feature = "memory-authoring-test")]
    {
        (
            session.author_cursor().unwrap().unwrap(),
            session.history_state().unwrap(),
        )
    }
    #[cfg(not(feature = "memory-authoring-test"))]
    {
        let _ = session;
    }
}

pub(super) fn assert_author_apply(
    session: &ProjectSessionHandle,
    published: cell_project::ProjectRevision,
    before: AuthorBaseline,
    result: &Value,
) {
    #[cfg(feature = "memory-authoring-test")]
    {
        assert_eq!(result["status"], "accepted_in_session", "{result}");
        assert_eq!(result["diagnostics"], json!([]), "{result}");
        let cursor = session.author_cursor().unwrap().unwrap();
        assert_eq!(cursor.session, before.0.session);
        assert_eq!(cursor.seq, before.0.seq + 1);
        assert_eq!(result["from"], serde_json::to_value(before.0).unwrap());
        assert_eq!(result["to"], serde_json::to_value(cursor).unwrap());
        let history = session.history_state().unwrap();
        assert_eq!(history.undo_len, before.1.undo_len + 1);
        assert_eq!(history.redo_len, 0);
        assert!(history.can_undo);
        assert_eq!(result["history"], serde_json::to_value(history).unwrap());
        assert_eq!(result["published_revision"], json!(published.value()));
        assert_eq!(
            session.current_explorer_snapshot().unwrap().generation,
            published.value(),
            "author acceptance must not publish"
        );
    }
    #[cfg(not(feature = "memory-authoring-test"))]
    {
        let _ = (session, published, before);
        assert_eq!(result["status"], "applied", "{result}");
    }
}

pub(super) fn author(
    app: &mut Automation,
    session: &ProjectSessionHandle,
    view: &cell_project::ProjectDomainView,
    target: SemanticRef,
    operation: &str,
    arguments: std::collections::BTreeMap<cell_semantics::SemanticName, SemanticValue>,
) {
    let request = cell_semantics::SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target,
        operation: operation.parse().unwrap(),
        arguments,
        expected_revision: Some(view.document_revision),
        dry_run: false,
    };
    let review = run(
        app,
        session,
        Request::Prepare {
            command: ProjectCommand::ApplySemanticAction {
                asset: view.asset,
                request,
            },
            label: format!("公开宿主行为{operation}"),
            expected_revision: view.project_revision,
        },
    );
    let before = author_baseline(session);
    let result = run(
        app,
        session,
        Request::Apply {
            prepared: review["prepared"].as_str().unwrap().into(),
        },
    );
    assert_author_apply(session, view.project_revision, before, &result);
    #[cfg(feature = "memory-authoring-test")]
    {
        let after = query(app, session, view.asset);
        assert_eq!(after.document_revision, view.document_revision + 1);
        assert_eq!(after.project_revision, view.project_revision);
        assert!(after.dirty, "accepted document must remain unsaved");
    }
}
fn text(v: &str) -> SemanticValue {
    SemanticValue::Text(v.into())
}
#[test]
fn ui_and_scene_owners_discover_and_edit_embedded_graphs_through_formal_commands() {
    let temp = tempfile::tempdir().unwrap();
    let session = pollster::block_on(
        cell_project::DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"))
            .create_project(cell_project::ProjectCreateRequest {
                name: "HostedBehavior".into(),
                locator: Some(cell_project::ProjectLocator::DesktopPath(
                    temp.path().join("HostedBehavior.cell"),
                )),
            }),
    )
    .unwrap();
    session
        .register_domain_adapter(Arc::new(ui_editor::UiProjectAdapter::new()))
        .unwrap();
    session
        .register_domain_adapter(Arc::new(scene_editor::SceneProjectAdapter::new()))
        .unwrap();
    let mut app = Automation::start(Arc::new(|| {})).unwrap();
    for kind in [db::AssetKind::Custom("ui".into()), db::AssetKind::Scene] {
        let revision = pollster::block_on(session.query_assets(
            cell_project::ProjectAssetQuery::new(session.manifest().project_id),
        ))
        .unwrap()
        .project_revision;
        let created = pollster::block_on(
            session.execute_command_at_revision(
                ProjectCommand::CreateAsset {
                    parent: cell_project::ProjectEntryRef::Project {
                        id: session.manifest().project_id,
                    },
                    name: if kind == db::AssetKind::Scene {
                        "MCPHostScene"
                    } else {
                        "MCPHostUI"
                    }
                    .into(),
                    kind: kind.clone(),
                },
                "创建宿主".into(),
                revision,
            ),
        )
        .unwrap();
        assert_eq!(
            created.status,
            cell_project::ProjectCommandStatus::Applied,
            "{created:?}"
        );
        let asset = pollster::block_on(session.query_assets(cell_project::ProjectAssetQuery::new(
            session.manifest().project_id,
        )))
        .unwrap()
        .assets
        .into_iter()
        .find(|entry| entry.kind == kind)
        .unwrap()
        .asset;
        let view = query(&mut app, &session, asset);
        assert!(
            view.schema
                .operations
                .iter()
                .any(|op| op.action.operation.as_str() == "behavior.ensure")
        );
        let owner = view
            .snapshot
            .nodes
            .iter()
            .find(|node| node.reference.kind.as_str() == "behavior.owner")
            .unwrap()
            .reference
            .clone();
        author(
            &mut app,
            &session,
            &view,
            owner.clone(),
            "behavior.ensure",
            Default::default(),
        );
        let view = query(&mut app, &session, asset);
        let definition = view
            .snapshot
            .nodes
            .iter()
            .find(|node| node.reference.kind.as_str() == "blueprint.definition")
            .unwrap()
            .reference
            .clone();
        let graph = view
            .snapshot
            .nodes
            .iter()
            .find(|node| node.reference.kind.as_str() == "blueprint.graph")
            .unwrap()
            .reference
            .clone();
        assert!(
            !graph
                .identity
                .eq(&cell_semantics::SemanticIdentity::DocumentPath {
                    document: asset.into_raw(),
                    path: cell_semantics::SemanticPath::new("graph/main").unwrap()
                })
        );
        author(
            &mut app,
            &session,
            &view,
            graph,
            "blueprint.node_create",
            std::collections::BTreeMap::from([
                (
                    "blueprint.node_kind".parse().unwrap(),
                    view.schema
                        .operations
                        .iter()
                        .find(|operation| {
                            operation.action.operation.as_str() == "blueprint.node_create"
                        })
                        .unwrap()
                        .action
                        .parameters
                        .iter()
                        .find(|parameter| parameter.name.as_str() == "blueprint.node_kind")
                        .unwrap()
                        .schema
                        .allowed
                        .first()
                        .unwrap()
                        .clone(),
                ),
                (
                    "blueprint.position_x".parse().unwrap(),
                    SemanticValue::Number(10.),
                ),
                (
                    "blueprint.position_y".parse().unwrap(),
                    SemanticValue::Number(20.),
                ),
            ]),
        );
        let view = query(&mut app, &session, asset);
        assert!(
            view.snapshot
                .nodes
                .iter()
                .any(|node| node.reference.kind.as_str() == "blueprint.node")
        );
        let value = SemanticValue::Object(std::collections::BTreeMap::from([
            ("behavior.kind".parse().unwrap(), text("integer")),
            ("behavior.value".parse().unwrap(), SemanticValue::Integer(0)),
        ]));
        author(
            &mut app,
            &session,
            &view,
            definition.clone(),
            "behavior.variable_create",
            std::collections::BTreeMap::from([
                ("behavior.name".parse().unwrap(), text("count")),
                ("behavior.type".parse().unwrap(), text("integer")),
                ("behavior.value".parse().unwrap(), value),
            ]),
        );
        let view = query(&mut app, &session, asset);
        let variable = view
            .snapshot
            .nodes
            .iter()
            .find(|node| {
                node.reference.kind.as_str() == "blueprint.variable" && node.label == "count"
            })
            .unwrap()
            .reference
            .clone();
        author(
            &mut app,
            &session,
            &view,
            definition,
            "behavior.interface_create",
            std::collections::BTreeMap::from([
                ("behavior.name".parse().unwrap(), text("Count")),
                ("behavior.kind".parse().unwrap(), text("property")),
                (
                    "behavior.variable".parse().unwrap(),
                    SemanticValue::Reference(Box::new(variable)),
                ),
            ]),
        );
        let view = query(&mut app, &session, asset);
        let inventory = view
            .snapshot
            .nodes
            .iter()
            .find_map(|source| {
                source
                    .properties
                    .get(&"ui.behavior_owner_events".parse().unwrap())
                    .or_else(|| {
                        source
                            .properties
                            .get(&"behavior.host_events".parse().unwrap())
                    })
            })
            .expect("formal current owner events must be publicly discoverable");
        let SemanticValue::List(events) = &inventory.value else {
            panic!("host events are a list")
        };
        let SemanticValue::Object(event) = &events[0] else {
            panic!("event descriptor is an object")
        };
        let selected = event
            .get(&"behavior.host_event".parse().unwrap())
            .or_else(|| event.get(&"behavior.event".parse().unwrap()))
            .unwrap()
            .clone();
        author(
            &mut app,
            &session,
            &view,
            owner,
            "behavior.event_handler_ensure",
            std::collections::BTreeMap::from([("behavior.host_event".parse().unwrap(), selected)]),
        );
        let view = query(&mut app, &session, asset);
        assert!(
            view.snapshot
                .nodes
                .iter()
                .any(|node| node.reference.kind.as_str() == "blueprint.handler")
        );
        let saved = run(
            &mut app,
            &session,
            Request::SaveAll {
                expected_revision: view.project_revision,
            },
        );
        assert_eq!(saved["command"]["status"], "applied");
        assert!(!query(&mut app, &session, asset).dirty);
        app.take_completed_results();
    }
}
