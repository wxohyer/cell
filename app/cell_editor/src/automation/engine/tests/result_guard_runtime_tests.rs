//! Real typed Core/Host guard acceptance; receipt insertion bypasses queue scheduling.
use super::*;
use blueprint_editor::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_semantics::*;
use cell_storage::OperationContext;
use std::collections::BTreeMap;
const LIMIT: usize = 32 << 20;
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
fn bytes(document: &ProjectAuthorDocument) -> Vec<u8> {
    document.document.bytes.materialize(LIMIT).unwrap().to_vec()
}

async fn prepare_move(
    session: &ProjectSessionHandle,
    asset: db::AssetId,
    position: [f64; 2],
) -> ProjectPreparedSessionEdit {
    let snapshot = session
        .query_domain(ProjectDomainQuery::new(asset))
        .await
        .unwrap();
    let doc = decode_program(&bytes(&author(session, asset).await)).unwrap();
    let definition = doc.attachment.inline_definition().unwrap();
    let graph = GraphTarget::Definition {
        definition: definition.id,
        graph: doc.main_graph,
    };
    let node = definition.graph(doc.main_graph).unwrap().nodes[0].id;
    let request =
        SemanticActionRequest {
            request_id: SystemIdGenerator.generate(),
            target: graph_semantic_ref(asset.into_raw(), graph),
            operation: "blueprint.nodes_move".parse().unwrap(),
            arguments: BTreeMap::from([
                (
                    "blueprint.nodes".parse().unwrap(),
                    SemanticValue::List(vec![SemanticValue::Reference(Box::new(
                        node_semantic_ref(asset.into_raw(), graph, node),
                    ))]),
                ),
                (
                    "blueprint.positions".parse().unwrap(),
                    SemanticValue::List(vec![SemanticValue::List(
                        position.into_iter().map(SemanticValue::Number).collect(),
                    )]),
                ),
            ]),
            expected_revision: Some(snapshot.document_revision),
            dry_run: false,
        };
    session
        .prepare_session_edit(
            SystemIdGenerator.generate(),
            ProjectCommand::ApplySemanticAction { asset, request },
            "R3-C actual Blueprint move".into(),
            session.current_project_revision().unwrap(),
            session.edit_cursor().unwrap(),
        )
        .await
        .unwrap()
}

fn context(
    session: Option<ProjectSessionHandle>,
    generation: u64,
    allow: bool,
) -> HostContext<'static> {
    HostContext {
        session,
        session_generation: generation,
        state: json!({}),
        busy: false,
        admission: HostAdmission::default(),
        runtime_access: None,
        authorize: if allow {
            &|_, _| true
        } else {
            &|operation, _| operation != "session.result"
        },
    }
}
fn get(app: &mut Automation, id: &str, ctx: &HostContext<'_>) -> Reply {
    let envelope = Envelope {
        schema_id: REQUEST_SCHEMA_ID.into(),
        version: PROTOCOL_VERSION,
        instance: app.instance().instance.clone(),
        request_id: uuid::Uuid::new_v4().to_string(),
        grant: Some(app.grant.clone()),
        request: Request::Operation {
            operation: id.into(),
        },
    };
    app.dispatch(envelope, ctx, &mut |_| Ok(json!({})))
}
#[test]
fn real_typed_guard_rechecks_permissions_retires_body_and_releases_writer() {
    pollster::block_on(async {
        let root = std::path::Path::new(
            "/Volumes/App/codex/cell-large-document-p2-p3-20261025/p3-r3c-result-lifecycle",
        )
        .join(format!("guard-runtime-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let provider = DesktopProjectStoreProvider::with_user_state_root(root.join("state"));
        crate::session_api::configure_product_provider(&provider).unwrap();
        let locator = ProjectLocator::DesktopPath(root.join("guard.cell"));
        let created = ProjectLifecycleCommands::trusted_local(&provider)
            .execute(ProjectLifecycleRequest::create_with_profile(
                ProjectCreateRequest {
                    name: "Guard".into(),
                    locator: Some(locator.clone()),
                },
                crate::session_api::BLUEPRINT_SCALAR_PAIR_PROFILE.into(),
            ))
            .await;
        let ProjectLifecycleOutcome::Created(session) = created.outcome else {
            panic!("formal creation failed")
        };
        let asset = *session
            .current_catalog()
            .unwrap()
            .assets
            .keys()
            .next()
            .unwrap();
        let plan = prepare_move(&session, asset, [123.0, 456.0]).await;
        let accepted = session.apply_prepared_session_edit(plan).await.unwrap();
        assert_eq!(accepted.status, ProjectSessionEditStatus::AcceptedInSession);
        let cid = accepted.command_id;
        let source = SourceLease::capture(session.clone(), 0).unwrap();
        let outcome = CompletedProjectOutcome::SessionEdit(accepted);
        let mut app = Automation::start(Arc::new(|| {})).unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        app.retain_result_read_guard(&id, &source, &outcome);
        app.receipts.insert(
            id.clone(),
            Receipt {
                bytes: 0,
                generation: 0,
                state: OperationState::Completed {
                    result: outcome.wire_value().unwrap(),
                },
                changed: Instant::now(),
            },
        );
        let other = provider
            .create_project(ProjectCreateRequest {
                name: "Other".into(),
                locator: Some(ProjectLocator::DesktopPath(root.join("other.cell"))),
            })
            .await
            .unwrap();
        assert_eq!(
            get(&mut app, &id, &context(Some(other.clone()), 0, true))
                .unwrap_err()
                .code,
            "instance_changed"
        );
        drop(other);
        let before_cursor = session.edit_cursor().unwrap();
        let before_history = session.history_state().unwrap();
        assert_eq!(
            session
                .command_result_availability(cid, &OperationContext::default())
                .unwrap(),
            ProjectCommandResultAvailability::Available
        );
        assert_eq!(
            get(&mut app, &id, &context(Some(session.clone()), 0, true)).unwrap()["receipt"]["state"],
            "completed"
        );
        assert_eq!(
            get(&mut app, &id, &context(Some(session.clone()), 0, false))
                .unwrap_err()
                .code,
            "permission_denied"
        );
        assert_eq!(
            get(&mut app, &id, &context(Some(session.clone()), 1, true))
                .unwrap_err()
                .code,
            "instance_changed"
        );
        assert_eq!(session.edit_cursor().unwrap(), before_cursor);
        assert_eq!(session.history_state().unwrap(), before_history);
        assert_eq!(
            get(&mut app, &id, &context(Some(session.clone()), 0, true)).unwrap()["receipt"]["state"],
            "completed",
            "restored Host grant reads original complete result"
        );
        let save = session
            .save_all_session_edits_with_history(
                SystemIdGenerator.generate(),
                "retire old details".into(),
                session.current_project_revision().unwrap(),
                before_cursor,
                ProjectSessionSaveHistory::Preserve,
            )
            .await
            .unwrap();
        assert_eq!(save.command.status, ProjectCommandStatus::Applied);
        let after_cursor = session.edit_cursor().unwrap();
        let after_history = session.history_state().unwrap();
        assert_eq!(
            session
                .command_result_availability(cid, &OperationContext::default())
                .unwrap(),
            ProjectCommandResultAvailability::Expired
        );
        let expired = get(&mut app, &id, &context(Some(session.clone()), 0, true)).unwrap();
        assert_eq!(expired["receipt"]["state"], "payload_expired");
        assert_eq!(expired["retry_safe"], false);
        assert_eq!(session.edit_cursor().unwrap(), after_cursor);
        assert_eq!(session.history_state().unwrap(), after_history);
        let weak = Arc::downgrade(&session);
        drop(source);
        drop(outcome);
        drop(save);
        drop(session);
        assert!(app.take_completed_results().is_empty());
        assert!(
            weak.upgrade().is_none(),
            "Host guard must not retain original writer"
        );
        assert_eq!(
            get(&mut app, &id, &context(None, 0, true))
                .unwrap_err()
                .code,
            "instance_changed"
        );
        let reopened = provider
            .open_project(locator, ProjectAccessMode::Writable)
            .await
            .unwrap();
        assert_eq!(
            get(&mut app, &id, &context(Some(reopened.clone()), 0, true))
                .unwrap_err()
                .code,
            "instance_changed"
        );
        std::fs::write(root.join("receipt.json"), serde_json::to_vec_pretty(&json!({"typed_guard_registered":true,"available":true,"host_permission_denied":true,"generation_rejected":true,"expired":expired,"read_cursor_history_unchanged":true,"weak_session_released":true,"writable_reopen":true,"queue_scheduling_tested":false})).unwrap()).unwrap();
    });
}
