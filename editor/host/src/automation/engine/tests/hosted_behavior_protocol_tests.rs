use super::*;
use cell_id::IdGeneratorExt;
use cell_project::{ProjectCommand, ProjectStoreProvider};
use cell_semantics::{SemanticName, SemanticRef, SemanticValue};
pub(super) fn context(session: &ProjectSessionHandle) -> HostContext<'_> {
    HostContext {
        session: Some(session.clone()),
        session_generation: 0,
        state: json!({}),
        busy: false,
        admission: Default::default(),
        runtime_access: None,
        authorize: &|_, _| true,
    }
}
fn dispatch(app: &mut Automation, session: &ProjectSessionHandle, request: Request) -> Reply {
    app.dispatch(
        Envelope {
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
pub(super) fn run_terminal(
    app: &mut Automation,
    session: &ProjectSessionHandle,
    request: Request,
) -> Value {
    let request = if requires_author_context(&request) {
        let source = run(
            app,
            session,
            Request::Catalog {
                query: cell_project::ProjectAssetQuery::new(session.manifest().project_id),
            },
        );
        Request::Checked {
            expected_context: serde_json::from_value(source["context"].clone()).unwrap(),
            request: Box::new(request),
        }
    } else {
        request
    };
    let operation = match &request {
        Request::Checked { request, .. } => format!("{request:?}"),
        _ => format!("{request:?}"),
    };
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
            let _ = &operation;
            dispatch(
                app,
                session,
                Request::OperationAck {
                    operation: id.into(),
                },
            )
            .unwrap();
            return receipt;
        }
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
}
pub(super) fn run(app: &mut Automation, session: &ProjectSessionHandle, request: Request) -> Value {
    let operation = format!("{request:?}");
    let receipt = run_terminal(app, session, request);
    assert_eq!(
        receipt["receipt"]["state"], "completed",
        "operation={operation}: {receipt}"
    );
    receipt["receipt"]["result"].clone()
}
pub(super) fn producer_supported(
    session: &ProjectSessionHandle,
    asset: db::AssetId,
    tag: &str,
    domain: bool,
) -> bool {
    let c = pollster::block_on(session.query_effective_capabilities(
        cell_project::ProjectEffectiveCapabilitiesQuery {
            project: session.manifest().project_id,
            expected_revision: session.current_project_revision().unwrap(),
            expected_cursor: session.author_cursor().unwrap().expect("author cursor"),
            asset: Some(asset),
            create_kinds: vec![],
        },
    ))
    .unwrap();
    if domain {
        c.domain_operations
            .iter()
            .find(|v| v.operation == tag)
            .is_some_and(|v| v.supported)
    } else {
        c.commands
            .iter()
            .find(|v| v.tag == tag)
            .is_some_and(|v| v.supported)
    }
}
pub(super) fn assert_unsupported_prepare_unchanged(
    app: &mut Automation,
    session: &ProjectSessionHandle,
    asset: db::AssetId,
    command: ProjectCommand,
    expected_code: &str,
    message: &str,
) {
    fn state(s: &ProjectSessionHandle, a: db::AssetId) -> Value {
        let revision = s.current_project_revision().unwrap();
        let catalog = s.current_catalog().unwrap();
        let source = pollster::block_on(s.read_author_document(
            cell_project::ProjectAuthorDocumentRequest {
                project: s.manifest().project_id,
                asset: a,
                expected_project_revision: revision,
                max_bytes: 8 << 20,
            },
            cell_storage::OperationContext::default(),
        ))
        .unwrap();
        let saved = if let Some(id) = catalog.assets[&a].current_revision {
            Some(
                pollster::block_on(s.read_saved_author_document(
                    cell_project::ProjectSavedAuthorDocumentRequest {
                        project: s.manifest().project_id,
                        asset: a,
                        revision: id,
                        expected_project_revision: revision,
                        max_bytes: 8 << 20,
                    },
                    cell_storage::OperationContext::default(),
                ))
                .unwrap()
                .bytes,
            )
        } else {
            None
        };
        json!({"author":source.document.bytes.materialize(8<<20).unwrap(),"author_revision":source.document.revision,"dirty":source.document.dirty,"cursor":s.author_cursor().unwrap(),"history":s.history_state().unwrap(),"catalog":catalog,"saved":saved,"project_revision":revision})
    }
    let before = state(session, asset);
    let receipt = run_terminal(
        app,
        session,
        Request::Prepare {
            command,
            label: "Expected unsupported current producer".into(),
            expected_revision: session.current_project_revision().unwrap(),
        },
    );
    assert_eq!(receipt["receipt"]["state"], "failed", "{receipt}");
    assert_eq!(receipt["receipt"]["error"]["code"], expected_code);
    assert!(
        receipt["receipt"]["error"]["message"]
            .as_str()
            .unwrap()
            .contains(message),
        "{receipt}"
    );
    assert_eq!(
        state(session, asset),
        before,
        "unsupported producer must not change author/cursor/history/catalog/Saved"
    );
    println!("verified_current_producer_unsupported={message}");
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
    let provider =
        cell_project::DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));
    provider
        .register_domain_adapters(vec![
            Arc::new(ui_editor::UiProjectAdapter::new()),
            Arc::new(scene_editor::SceneProjectAdapter::new()),
        ])
        .unwrap();
    let session = pollster::block_on(provider.create_project(cell_project::ProjectCreateRequest {
        name: "HostedBehavior".into(),
        locator: Some(cell_project::ProjectLocator::DesktopPath(
            temp.path().join("HostedBehavior.cell"),
        )),
    }))
    .unwrap();
    let mut app = Automation::start(Arc::new(|| {})).unwrap();
    for kind in [db::AssetKind::Custom("ui".into()), db::AssetKind::Scene] {
        let revision = pollster::block_on(session.query_assets(
            cell_project::ProjectAssetQuery::new(session.manifest().project_id),
        ))
        .unwrap()
        .project_revision;
        let ticket = run(
            &mut app,
            &session,
            Request::Prepare {
                command: ProjectCommand::CreateAsset {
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
                label: "创建宿主".into(),
                expected_revision: revision,
            },
        );
        let before = author_baseline(&session);
        let created = run(
            &mut app,
            &session,
            Request::Apply {
                prepared: ticket["prepared"].as_str().unwrap().into(),
            },
        );
        assert_author_apply(&session, revision, before, &created);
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
        if !producer_supported(&session, asset, "behavior.ensure", true) {
            let request = cell_semantics::SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: owner.clone(),
                operation: "behavior.ensure".parse().unwrap(),
                arguments: Default::default(),
                expected_revision: Some(view.document_revision),
                dry_run: false,
            };
            assert_unsupported_prepare_unchanged(
                &mut app,
                &session,
                asset,
                ProjectCommand::ApplySemanticAction { asset, request },
                "invalid_request",
                "Full action outside registered operations",
            );
            continue;
        }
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
                    .get(&"ui.behavior_owner_events".parse::<SemanticName>().unwrap())
                    .or_else(|| {
                        source
                            .properties
                            .get(&"behavior.host_events".parse::<SemanticName>().unwrap())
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
            .get(&"behavior.host_event".parse::<SemanticName>().unwrap())
            .or_else(|| event.get(&"behavior.event".parse::<SemanticName>().unwrap()))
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

#[test]
fn inprocess_transport_reuses_engine_plans_receipts_and_authorization() {
    use crate::automation::transport::{InProcessClient, InProcessTransport};
    fn send(
        app: &mut Automation,
        client: &InProcessClient,
        session: &ProjectSessionHandle,
        request: Request,
        grant: Option<String>,
    ) -> Reply {
        let pending = client
            .enqueue(Envelope {
                schema_id: REQUEST_SCHEMA_ID.into(),
                version: PROTOCOL_VERSION,
                request_id: uuid::Uuid::new_v4().to_string(),
                instance: app.instance().instance.clone(),
                grant,
                request,
            })
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            app.pump(context(session), &mut |_| Ok(json!({})));
            match pending.try_recv() {
                Ok(reply) => return reply,
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(error) => panic!("response disconnected: {error}"),
            }
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
    }
    fn complete(
        app: &mut Automation,
        client: &InProcessClient,
        session: &ProjectSessionHandle,
        request: Request,
    ) -> (String, Value) {
        let grant = Some(app.grant.clone());
        let started = send(app, client, session, request, grant.clone()).unwrap();
        let id = started["operation"].as_str().unwrap().to_string();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let value = send(
                app,
                client,
                session,
                Request::Operation {
                    operation: id.clone(),
                },
                grant.clone(),
            )
            .unwrap();
            if value["receipt"]["state"] != "pending" {
                assert_eq!(value["receipt"]["state"], "completed", "{value}");
                return (id, value["receipt"]["result"].clone());
            }
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
    }
    let temp = tempfile::tempdir().unwrap();
    let session = pollster::block_on(
        cell_project::DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"))
            .create_project(cell_project::ProjectCreateRequest {
                name: "InProcess".into(),
                locator: Some(cell_project::ProjectLocator::DesktopPath(
                    temp.path().join("InProcess.cell"),
                )),
            }),
    )
    .unwrap();
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    let (transport, client) = InProcessTransport::new(wake.clone());
    let mut app = Automation::with_transport(transport, wake).unwrap();
    let (_, page) = complete(
        &mut app,
        &client,
        &session,
        Request::Catalog {
            query: cell_project::ProjectAssetQuery::new(session.manifest().project_id),
        },
    );
    let source: AuthorContext = serde_json::from_value(page["context"].clone()).unwrap();
    let wrap = |request| Request::Checked {
        expected_context: source.clone(),
        request: Box::new(request),
    };
    let denied = send(
        &mut app,
        &client,
        &session,
        wrap(Request::Apply {
            prepared: "unknown".into(),
        }),
        None,
    )
    .unwrap_err();
    assert_eq!(denied.code, "authentication_required");
    let (_, plan) = complete(
        &mut app,
        &client,
        &session,
        wrap(Request::Prepare {
            command: ProjectCommand::CreateFolder {
                parent: cell_project::ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                name: "Shared plan".into(),
            },
            label: "Inprocess same engine".into(),
            expected_revision: serde_json::from_value(page["project_revision"].clone()).unwrap(),
        }),
    );
    let handle = plan["prepared"].as_str().unwrap().to_string();
    let (operation, result) = complete(
        &mut app,
        &client,
        &session,
        wrap(Request::Apply {
            prepared: handle.clone(),
        }),
    );
    assert!(
        matches!(
            result["status"].as_str(),
            Some("accepted_in_session" | "applied")
        ),
        "{result}"
    );
    assert!(
        !app.prepared.contains_key(&handle),
        "original opaque plan is consumed once"
    );
    let grant = Some(app.grant.clone());
    let ack = send(
        &mut app,
        &client,
        &session,
        Request::OperationAck {
            operation: operation.clone(),
        },
        grant.clone(),
    )
    .unwrap();
    assert_eq!(ack["acknowledged"], true);
    let tomb = send(
        &mut app,
        &client,
        &session,
        Request::Operation {
            operation: operation.clone(),
        },
        grant,
    )
    .unwrap();
    assert_eq!(tomb["operation"], operation);
    assert_eq!(tomb["receipt"]["state"], "acknowledged");
    let (_, latest) = complete(
        &mut app,
        &client,
        &session,
        Request::Catalog {
            query: cell_project::ProjectAssetQuery::new(session.manifest().project_id),
        },
    );
    let abandoned_id = uuid::Uuid::new_v4().to_string();
    let abandoned = client
        .enqueue(Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: abandoned_id.clone(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request: Request::Checked {
                expected_context: serde_json::from_value(latest["context"].clone()).unwrap(),
                request: Box::new(Request::SaveAll {
                    expected_revision: serde_json::from_value(latest["project_revision"].clone())
                        .unwrap(),
                }),
            },
        })
        .unwrap();
    drop(abandoned);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        app.pump(context(&session), &mut |_| Ok(json!({})));
        let grant = Some(app.grant.clone());
        let observed = send(
            &mut app,
            &client,
            &session,
            Request::Operation {
                operation: abandoned_id.clone(),
            },
            grant,
        )
        .unwrap();
        if observed["receipt"]["state"] == "completed" {
            assert!(observed["receipt"]["result"].is_object());
            break;
        }
        assert!(
            Instant::now() < deadline,
            "write receipt must survive dropped delivery: {observed}"
        );
        std::thread::yield_now();
    }
}
