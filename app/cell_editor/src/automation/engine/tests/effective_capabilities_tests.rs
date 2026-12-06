//! Independent real Native Session capability delivery checks; no GUI claims.
use super::*;
use cell_project::*;

const ROOT: &str = "/Volumes/App/codex/cell-large-document-p2-p3-20261025/p3-r4-normal-project/p3-r4a-settings/tests";
fn fixture() -> (
    DesktopProjectStoreProvider,
    ProjectLocator,
    ProjectSessionHandle,
) {
    let root = std::path::Path::new(ROOT).join(format!("host-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let provider = DesktopProjectStoreProvider::with_user_state_root(root.join("state"));
    crate::session_api::configure_product_provider(&provider).unwrap();
    let locator = ProjectLocator::DesktopPath(root.join("caps.cell"));
    let created = pollster::block_on(ProjectLifecycleCommands::trusted_local(&provider).execute(
        ProjectLifecycleRequest::create_with_profile(
            ProjectCreateRequest {
                name: "Capabilities".into(),
                locator: Some(locator.clone()),
            },
            crate::session_api::BLUEPRINT_SCALAR_PAIR_PROFILE.into(),
        ),
    ));
    let ProjectLifecycleOutcome::Created(session) = created.outcome else {
        panic!("formal reference creation failed")
    };
    (provider, locator, session)
}
fn context(session: &ProjectSessionHandle, writable_grant: bool) -> HostContext<'static> {
    HostContext {
        session: Some(session.clone()),
        session_generation: 0,
        state: json!({}),
        busy: false,
        admission: HostAdmission::default(),
        runtime_access: None,
        authorize: if writable_grant {
            &|_, _| true
        } else {
            &|operation, _| {
                !operation.starts_with("command.prepare")
                    && !matches!(
                        operation,
                        "command.prepare"
                            | "command.apply"
                            | "history.undo"
                            | "history.redo"
                            | "project.save_all"
                            | "document.save"
                            | "project.save_settings"
                    )
            }
        },
    }
}
fn request(app: &mut Automation, ctx: &HostContext<'_>, request: Request) -> Value {
    let request_diagnostic = serde_json::to_value(&request).unwrap();
    let envelope = Envelope {
        schema_id: REQUEST_SCHEMA_ID.into(),
        version: PROTOCOL_VERSION,
        instance: app.instance().instance.clone(),
        request_id: uuid::Uuid::new_v4().to_string(),
        grant: Some(app.grant.clone()),
        request,
    };
    let start = app.dispatch(envelope, ctx, &mut |_| Ok(json!({}))).unwrap();
    let Some(id) = start["operation"].as_str() else {
        return start;
    };
    let id = id.to_owned();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        app.pump(
            HostContext {
                session: ctx.session.clone(),
                session_generation: ctx.session_generation,
                state: ctx.state.clone(),
                busy: ctx.busy,
                admission: ctx.admission,
                runtime_access: None,
                authorize: ctx.authorize,
            },
            &mut |_| Ok(json!({})),
        );
        let state = &app.receipts[&id].state;
        match state {
            OperationState::Completed { result } => return result.clone(),
            OperationState::Failed { error } => panic!("request={request_diagnostic}; {error:?}"),
            _ => {}
        }
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
}
fn command<'a>(effective: &'a Value, tag: &str) -> &'a Value {
    effective["commands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["tag"] == tag)
        .unwrap()
}
#[test]
fn current_readonly_host_grant_consistently_narrows_real_writable_session() {
    let (_provider, _locator, session) = fixture();
    let mut app = Automation::start(Arc::new(|| {})).unwrap();
    let asset = *session
        .current_catalog()
        .unwrap()
        .assets
        .keys()
        .next()
        .unwrap();
    let ctx = context(&session, false);
    let global = request(&mut app, &ctx, Request::Capabilities);
    let settings = command(&global["effective_authoring"], "update_project_settings");
    assert_eq!(settings["implemented"], true);
    assert_eq!(settings["supported"], false);
    assert_eq!(settings["reason"], "host_grant_denied");
    assert_eq!(global["normal_project_ready"], false);
    assert_eq!(
        command(&global["effective_authoring"], "create_folder")["implemented"],
        false
    );
    let prepare = checked_test_request(
        &app,
        &session,
        0,
        Request::Prepare {
            command: ProjectCommand::Undo,
            label: "denied review".into(),
            expected_revision: session.current_project_revision().unwrap(),
        },
    );
    let envelope = Envelope {
        schema_id: REQUEST_SCHEMA_ID.into(),
        version: PROTOCOL_VERSION,
        instance: app.instance().instance.clone(),
        request_id: uuid::Uuid::new_v4().to_string(),
        grant: Some(app.grant.clone()),
        request: prepare,
    };
    assert_eq!(
        app.dispatch(envelope, &ctx, &mut |_| Ok(json!({})))
            .unwrap_err()
            .code,
        "permission_denied"
    );
    let canonical =
        pollster::block_on(session.query_domain(ProjectDomainQuery::new(asset))).unwrap();
    let canonical_bytes = serde_json::to_vec(&canonical.schema).unwrap();
    eprintln!(
        "full canonical schema bytes={}, explicit projection budget=1048576",
        canonical_bytes.len()
    );
    assert!(canonical_bytes.len() < 1024 * 1024);
    let canonical_ref = serde_json::to_value(db::BlobId::for_bytes(&canonical_bytes)).unwrap();
    let original = serde_json::to_value(canonical).unwrap();
    for req in [
        Request::Query {
            query: ProjectDomainQuery::new(asset),
        },
        Request::Discover {
            query: ProjectDomainQuery::new(asset),
        },
        Request::AgentQuery {
            query: ProjectDomainQuery::new(asset),
            projection: ProjectDomainProjection {
                include_schema: true,
                max_bytes: 1024 * 1024,
                ..ProjectDomainProjection::default()
            },
        },
    ] {
        let value = request(&mut app, &ctx, req);
        let effective = &value["effective_authoring"];
        assert_eq!(
            command(effective, "update_project_settings")["supported"],
            false
        );
        let operation = effective["domain_operations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["operation"] == "blueprint.nodes_move")
            .unwrap();
        assert_eq!(operation["implemented"], true);
        assert_eq!(operation["supported"], false);
        assert_eq!(operation["reason"], "host_grant_denied");
        assert_eq!(
            value["schema"], original["schema"],
            "producer metadata must preserve complete canonical Blueprint schema"
        );
        if value.get("schema_content_hash").is_some() {
            assert_eq!(value["schema_content_hash"], canonical_ref);
        }
        if value.get("schema_ref").is_some() {
            assert_eq!(value["schema_ref"], canonical_ref);
        }
    }
    let agent = request(&mut app, &ctx, Request::AgentCapabilities);
    assert!(agent.to_string().contains("host_grant_denied"));
    assert_eq!(
        global["schemas"]["supported_prepare_commands"],
        global["supported_prepare_commands"]
    );
}
#[test]
fn actual_readonly_session_keeps_producer_metadata_without_static_write_fallback() {
    let (provider, locator, session) = fixture();
    drop(session);
    let session =
        pollster::block_on(provider.open_project(locator, ProjectAccessMode::ReadOnly)).unwrap();
    let mut app = Automation::start(Arc::new(|| {})).unwrap();
    let value = request(&mut app, &context(&session, true), Request::Capabilities);
    let row = command(&value["effective_authoring"], "update_project_settings");
    assert_eq!(row["implemented"], true);
    assert_eq!(row["supported"], false);
    assert_eq!(row["reason"], "read_only");
    assert_eq!(value["write_enabled"], false);
    assert_eq!(value["normal_project_ready"], false);
}

#[test]
fn source_query_decode_is_explicit_and_unavailable_projection_never_claims_support() {
    let (_provider, _locator, session) = fixture();
    let source = SourceLease::capture(session.clone(), 0).unwrap();
    for selected in [
        ProjectSettingsSource::Author,
        ProjectSettingsSource::SelectedSaved,
        ProjectSettingsSource::Published,
    ] {
        let request = Request::ProjectSettingsSource {
            query: ProjectSettingsSourceQuery {
                project: source.project,
                expected_revision: source.published_revision,
                expected_cursor: source.author_cursor.unwrap(),
                source: selected,
            },
        };
        let mut encoded = serde_json::to_value(&request).unwrap();
        assert!(matches!(
            serde_json::from_value::<Request>(encoded.clone()).unwrap(),
            Request::ProjectSettingsSource { .. }
        ));
        encoded["query"]["untrusted_extra"] = json!(true);
        assert!(serde_json::from_value::<Request>(encoded).is_err());
        let mut omitted = serde_json::to_value(&request).unwrap();
        omitted["query"].as_object_mut().unwrap().remove("source");
        assert!(serde_json::from_value::<Request>(omitted).is_err());
    }
    // Converter-only error fixtures; these do not claim an actual Busy Session.
    for code in ["busy", "unsupported", "unknown"] {
        let projected = with_host_domain_capabilities(json!({
            "core_effective_authoring": {"availability":"unavailable", "normal_project_ready":false, "error":{"code":code}}
        }), &context(&session, true)).unwrap();
        assert_eq!(
            projected["effective_authoring"]["availability"],
            "unavailable"
        );
        assert!(projected["effective_authoring"].get("commands").is_none());
        assert!(
            crate::automation::agent_discovery::supported_prepare_commands(
                &projected["effective_authoring"]
            )
            .is_empty()
        );
    }
}

#[test]
fn grant_revoked_after_real_worker_read_is_applied_at_original_delivery() {
    let (_provider, _locator, session) = fixture();
    let asset = *session
        .current_catalog()
        .unwrap()
        .assets
        .keys()
        .next()
        .unwrap();
    let before_cursor = session.edit_cursor().unwrap();
    let mut app = Automation::start(Arc::new(|| {})).unwrap();
    let canonical =
        pollster::block_on(session.query_domain(ProjectDomainQuery::new(asset))).unwrap();
    let canonical_bytes = serde_json::to_vec(&canonical.schema).unwrap();
    eprintln!(
        "barrier full canonical schema bytes={}, explicit projection budget=1048576",
        canonical_bytes.len()
    );
    assert!(canonical_bytes.len() < 1024 * 1024);
    let canonical_ref = serde_json::to_value(db::BlobId::for_bytes(&canonical_bytes)).unwrap();
    let envelope = Envelope {
        schema_id: REQUEST_SCHEMA_ID.into(),
        version: PROTOCOL_VERSION,
        instance: app.instance().instance.clone(),
        request_id: uuid::Uuid::new_v4().to_string(),
        grant: Some(app.grant.clone()),
        request: Request::AgentQuery {
            query: ProjectDomainQuery::new(asset),
            projection: ProjectDomainProjection {
                include_schema: true,
                max_bytes: 1024 * 1024,
                ..ProjectDomainProjection::default()
            },
        },
    };
    let started = app
        .dispatch(envelope, &context(&session, true), &mut |_| Ok(json!({})))
        .unwrap();
    let id = started["operation"].as_str().unwrap().to_owned();
    // Exact read-completed barrier: hold and return the same real worker result.
    let completion = app.rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(completion.id, id);
    let Finished::ContextValue {
        result: Ok(worker), ..
    } = &completion.result
    else {
        panic!("real contextual worker completion required")
    };
    let core = &worker["core_effective_authoring"]["capabilities"];
    assert_eq!(command(core, "update_project_settings")["supported"], true);
    let moved = core["domain_operations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["operation"] == "blueprint.nodes_move")
        .unwrap();
    assert_eq!(moved["supported"], true);
    let worker_schema = worker["schema"].clone();
    assert_eq!(worker["schema_ref"], canonical_ref);
    assert_eq!(
        worker_schema,
        serde_json::to_value(&canonical.schema).unwrap()
    );
    assert!(matches!(&app.receipts[&id].state, OperationState::Pending));
    assert!(
        app.rx.try_recv().is_err(),
        "only the original operation may be in this barrier"
    );
    app.tx.send(completion).unwrap();
    app.pump(context(&session, false), &mut |_| Ok(json!({})));
    let OperationState::Completed { result } = &app.receipts[&id].state else {
        panic!("original read must complete")
    };
    assert!(result.get("core_effective_authoring").is_none());
    assert_eq!(result["schema_ref"], canonical_ref);
    assert_eq!(result["schema"], worker_schema);
    let effective = &result["effective_authoring"];
    let row = command(effective, "update_project_settings");
    assert_eq!(row["implemented"], true);
    assert_eq!(row["supported"], false);
    assert_eq!(row["reason"], "host_grant_denied");
    let moved = effective["domain_operations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["operation"] == "blueprint.nodes_move")
        .unwrap();
    assert_eq!(moved["implemented"], true);
    assert_eq!(moved["supported"], false);
    assert_eq!(moved["reason"], "host_grant_denied");
    let prepare = checked_test_request(
        &app,
        &session,
        0,
        Request::Prepare {
            command: ProjectCommand::Undo,
            label: "revoked review".into(),
            expected_revision: session.current_project_revision().unwrap(),
        },
    );
    let envelope = Envelope {
        schema_id: REQUEST_SCHEMA_ID.into(),
        version: PROTOCOL_VERSION,
        instance: app.instance().instance.clone(),
        request_id: uuid::Uuid::new_v4().to_string(),
        grant: Some(app.grant.clone()),
        request: prepare,
    };
    assert_eq!(
        app.dispatch(envelope, &context(&session, false), &mut |_| Ok(json!({})))
            .unwrap_err()
            .code,
        "permission_denied"
    );
    assert_eq!(session.edit_cursor().unwrap(), before_cursor);
}
