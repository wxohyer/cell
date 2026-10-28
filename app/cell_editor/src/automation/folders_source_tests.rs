//! R4B1 real Native folders-only Host reads. Core edits seed the test; no GUI claims.
#![cfg(feature = "memory-authoring-test")]
use super::*;
use cell_project::*;
const ROOT: &str = "/Volumes/App/codex/cell-large-document-p2-p3-20261025/p3-r4-normal-project/p3-r4b-folders/tests";
fn fixture() -> (
    DesktopProjectStoreProvider,
    ProjectSessionHandle,
    Automation,
) {
    let root = std::path::Path::new(ROOT).join(format!("host-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let provider = DesktopProjectStoreProvider::with_user_state_root(root.join("state"));
    crate::session_api::configure_product_provider(&provider).unwrap();
    let created = pollster::block_on(ProjectLifecycleCommands::trusted_local(&provider).execute(
        ProjectLifecycleRequest::create(ProjectCreateRequest {
            name: "Folders".into(),
            locator: Some(ProjectLocator::DesktopPath(root.join("folders.cell"))),
        }),
    ));
    let ProjectLifecycleOutcome::Created(session) = created.outcome else {
        panic!("formal empty create required")
    };
    (
        provider,
        session,
        Automation::start(Arc::new(|| {})).unwrap(),
    )
}
fn create_folder(session: &ProjectSessionHandle, name: &str) {
    let plan = pollster::block_on(session.prepare_session_edit(
        cell_id::SystemIdGenerator.generate(),
        ProjectCommand::CreateFolder {
            parent: ProjectEntryRef::Project {
                id: session.manifest().project_id,
            },
            name: name.into(),
        },
        "Host folders fixture".into(),
        session.current_project_revision().unwrap(),
        session.edit_cursor().unwrap(),
    ))
    .unwrap();
    let result = pollster::block_on(session.apply_prepared_session_edit(plan)).unwrap();
    assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
}
fn context(
    session: &ProjectSessionHandle,
    deny_read: bool,
    generation: u64,
) -> HostContext<'static> {
    HostContext {
        session: Some(session.clone()),
        session_generation: generation,
        state: json!({}),
        busy: false,
        admission: HostAdmission::default(),
        runtime_access: None,
        authorize: if deny_read {
            &|operation, _| operation != "project.folders_source"
        } else {
            &|operation, _| {
                !operation.starts_with("command.prepare") && operation != "command.apply"
            }
        },
    }
}
fn query(
    session: &ProjectSessionHandle,
    source: ProjectFoldersSource,
) -> ProjectFoldersSourceQuery {
    ProjectFoldersSourceQuery {
        project: session.manifest().project_id,
        expected_revision: session.current_project_revision().unwrap(),
        expected_cursor: session.edit_cursor().unwrap(),
        source,
    }
}
fn dispatch(app: &mut Automation, request: Request, ctx: &HostContext<'_>) -> Reply {
    let envelope = Envelope {
        schema_id: REQUEST_SCHEMA_ID.into(),
        version: PROTOCOL_VERSION,
        instance: app.instance().instance.clone(),
        request_id: uuid::Uuid::new_v4().to_string(),
        grant: Some(app.grant.clone()),
        request,
    };
    app.dispatch(envelope, ctx, &mut |_| Ok(json!({})))
}
fn completion(app: &mut Automation, id: &str) -> Completion {
    let done = app.rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(done.id, id);
    assert!(matches!(
        &done.result,
        Finished::ContextValue { result: Ok(_), .. }
    ));
    done
}
fn strict_host_view(
    result: &Value,
    expected: &ProjectFoldersSourceView,
    app: &Automation,
    generation: u64,
) -> ProjectFoldersSourceView {
    let expected_context = json!({
        "host_startup": app.instance().instance,
        "session_generation": generation,
        "project": expected.project,
        "published_revision": expected.revision,
        "author_cursor": expected.cursor,
    });
    assert_eq!(
        result["context"], expected_context,
        "exact original Host context, including key set"
    );
    let expected_core = serde_json::to_value(expected).unwrap();
    let mut expected_keys: std::collections::BTreeSet<_> =
        expected_core.as_object().unwrap().keys().cloned().collect();
    assert!(expected_keys.insert("context".into()));
    let actual_keys: std::collections::BTreeSet<_> =
        result.as_object().unwrap().keys().cloned().collect();
    assert_eq!(
        actual_keys, expected_keys,
        "only declared Core fields plus the one verified Host context"
    );
    let mut core = result.clone();
    assert_eq!(
        core.as_object_mut().unwrap().remove("context"),
        Some(expected_context)
    );
    serde_json::from_value(core).unwrap()
}
#[test]
fn real_created_folder_read_preserves_three_sources_and_readonly_host_grant() {
    let (_provider, session, mut app) = fixture();
    create_folder(&session, "HostLeaf");
    let capabilities = host_capabilities(&context(&session, false, 0));
    let folder_capability = capabilities["effective_authoring"]["commands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["tag"] == "create_folder")
        .unwrap();
    assert_eq!(folder_capability["implemented"], true);
    assert_eq!(folder_capability["supported"], false);
    assert_eq!(folder_capability["reason"], "host_grant_denied");
    let cursor = session.edit_cursor().unwrap();
    let history = session.history_state().unwrap();
    for source in [
        ProjectFoldersSource::Author,
        ProjectFoldersSource::SelectedSaved,
        ProjectFoldersSource::Published,
    ] {
        let query = query(&session, source);
        let expected =
            pollster::block_on(session.query_project_folders_source(query.clone())).unwrap();
        let started = dispatch(
            &mut app,
            Request::ProjectFoldersSource { query },
            &context(&session, false, 0),
        )
        .unwrap();
        let id = started["operation"].as_str().unwrap();
        let done = completion(&mut app, id);
        app.tx.send(done).unwrap();
        app.pump(context(&session, false, 0), &mut |_| Ok(json!({})));
        let OperationState::Completed { result } = &app.receipts[id].state else {
            panic!("read must complete")
        };
        let actual = strict_host_view(result, &expected, &app, 0);
        assert_eq!(actual, expected);
        assert_eq!(actual.coverage, ProjectFoldersCoverage::FoldersOnly);
        assert_eq!(actual.project, session.manifest().project_id);
        assert_eq!(actual.cursor, cursor);
        assert_eq!(actual.source, source);
        assert_eq!(
            actual
                .folders
                .iter()
                .any(|path| path.as_str() == "HostLeaf"),
            source == ProjectFoldersSource::Author
        );
        assert!(result.get("assets").is_none());
        assert!(result.get("document").is_none());
    }
    let checked = checked_test_request(
        &app,
        &session,
        0,
        Request::Prepare {
            command: ProjectCommand::CreateFolder {
                parent: ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                name: "Denied".into(),
            },
            label: "denied".into(),
            expected_revision: session.current_project_revision().unwrap(),
        },
    );
    assert_eq!(
        dispatch(&mut app, checked, &context(&session, false, 0))
            .unwrap_err()
            .code,
        "permission_denied"
    );
    assert_eq!(session.edit_cursor().unwrap(), cursor);
    assert_eq!(session.history_state().unwrap(), history);
}
#[test]
fn folders_source_delivery_rechecks_current_read_grant_and_original_source() {
    let (_provider, session, mut app) = fixture();
    for mode in ["grant", "generation", "cursor"] {
        let expected = pollster::block_on(
            session.query_project_folders_source(query(&session, ProjectFoldersSource::Author)),
        )
        .unwrap();
        let started = dispatch(
            &mut app,
            Request::ProjectFoldersSource {
                query: query(&session, ProjectFoldersSource::Author),
            },
            &context(&session, false, 0),
        )
        .unwrap();
        let id = started["operation"].as_str().unwrap();
        let done = completion(&mut app, id);
        let Finished::ContextValue {
            result: Ok(worker), ..
        } = &done.result
        else {
            unreachable!()
        };
        assert_eq!(strict_host_view(worker, &expected, &app, 0), expected);
        if mode == "cursor" {
            create_folder(&session, "ChangedWhileHeld");
        }
        app.tx.send(done).unwrap();
        app.pump(
            context(
                &session,
                mode == "grant",
                if mode == "generation" { 1 } else { 0 },
            ),
            &mut |_| Ok(json!({})),
        );
        let OperationState::Failed { error } = &app.receipts[id].state else {
            panic!("stale/revoked read must fail")
        };
        assert_eq!(
            error.code,
            if mode == "grant" {
                "permission_denied"
            } else if mode == "generation" {
                "instance_changed"
            } else {
                "revision_conflict"
            }
        );
    }
}
#[test]
fn folders_source_decode_requires_exact_source_and_full_context() {
    let (_provider, session, _app) = fixture();
    for source in [
        ProjectFoldersSource::Author,
        ProjectFoldersSource::SelectedSaved,
        ProjectFoldersSource::Published,
    ] {
        let encoded = serde_json::to_value(Request::ProjectFoldersSource {
            query: query(&session, source),
        })
        .unwrap();
        assert!(serde_json::from_value::<Request>(encoded.clone()).is_ok());
        for field in ["source", "expected_revision", "expected_cursor", "project"] {
            let mut missing = encoded.clone();
            missing["query"].as_object_mut().unwrap().remove(field);
            assert!(serde_json::from_value::<Request>(missing).is_err());
        }
        let mut extra = encoded.clone();
        extra["query"]["unknown"] = json!(true);
        assert!(serde_json::from_value::<Request>(extra).is_err());
        let mut unknown_source = encoded;
        unknown_source["query"]["source"] = json!("cached_manifest");
        assert!(serde_json::from_value::<Request>(unknown_source).is_err());
    }
}

#[cfg(unix)]
#[test]
fn production_folder_delegation_accepts_exact_project_view_and_prepare_cancel_is_pure() {
    use crate::automation::authorization::{authorize_delegation, authorize_host_operation};
    let (_provider, session, mut app) = fixture();
    let catalog = session.current_catalog().unwrap();
    let scope = db::project_scope(&catalog).unwrap();
    let before_cursor = session.edit_cursor().unwrap();
    let before_history = session.history_state().unwrap();
    let folder = ProjectCommand::CreateFolder {
        parent: ProjectEntryRef::Project {
            id: session.manifest().project_id,
        },
        name: "ReviewedOnly".into(),
    };
    let plan = pollster::block_on(session.prepare_session_edit(
        cell_id::SystemIdGenerator.generate(),
        folder.clone(),
        "real requirements".into(),
        session.current_project_revision().unwrap(),
        before_cursor,
    ))
    .unwrap();
    let requirements = plan.authorization_requirements();
    assert!(
        requirements
            .iter()
            .any(|r| r.capability.as_str() == "project.view" && r.scope == scope)
    );
    for operation in ["command.prepare.create", "command.apply"] {
        assert!(authorize_host_operation(
            operation,
            requirements,
            Some(&scope),
            true,
            true
        ));
        assert!(authorize_delegation(
            operation,
            requirements,
            Some(&scope),
            true
        ));
        assert!(!authorize_host_operation(
            operation,
            requirements,
            Some(&scope),
            false,
            true
        ));
        assert!(!authorize_host_operation(
            operation,
            requirements,
            Some(&scope),
            true,
            false
        ));
        let foreign: cell_permission::ScopePath = "project/foreign-project".parse().unwrap();
        assert!(!authorize_host_operation(
            operation,
            requirements,
            Some(&foreign),
            true,
            true
        ));
        let child_view = AuthorizationRequirement {
            capability: "project.view".parse().unwrap(),
            scope: scope.child("child").unwrap(),
        };
        assert!(!authorize_host_operation(
            operation,
            &[child_view],
            Some(&scope),
            true,
            true
        ));
        let unknown = AuthorizationRequirement {
            capability: "project.unknown_capability".parse().unwrap(),
            scope: scope.clone(),
        };
        assert!(!authorize_host_operation(
            operation,
            &[unknown],
            Some(&scope),
            true,
            true
        ));
    }
    assert!(!authorize_host_operation(
        "command.unknown_operation",
        requirements,
        Some(&scope),
        true,
        true
    ));
    drop(plan);
    let authorize = |operation: &str, requirements: &[AuthorizationRequirement]| {
        authorize_host_operation(operation, requirements, Some(&scope), true, true)
    };
    let current = || HostContext {
        session: Some(session.clone()),
        session_generation: 0,
        state: json!({}),
        busy: false,
        admission: HostAdmission::default(),
        runtime_access: None,
        authorize: &authorize,
    };
    let checked = checked_test_request(
        &app,
        &session,
        0,
        Request::Prepare {
            command: folder,
            label: "production grant review".into(),
            expected_revision: session.current_project_revision().unwrap(),
        },
    );
    let started = dispatch(&mut app, checked, &current()).unwrap();
    let id = started["operation"].as_str().unwrap();
    let done = app.rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(done.id, id);
    assert!(matches!(
        &done.result,
        Finished::Prepared { plan: Ok(_), .. }
    ));
    app.tx.send(done).unwrap();
    app.pump(current(), &mut |_| Ok(json!({})));
    let OperationState::Completed { result } = &app.receipts[id].state else {
        panic!("production delegation must admit actual plan requirements")
    };
    let prepared = result["prepared"].as_str().unwrap().to_owned();
    assert!(app.prepared.contains_key(&prepared));
    assert_eq!(
        dispatch(
            &mut app,
            Request::CancelPrepared {
                prepared: prepared.clone()
            },
            &current()
        )
        .unwrap()["cancelled"],
        true
    );
    assert!(!app.prepared.contains_key(&prepared));
    assert_eq!(session.edit_cursor().unwrap(), before_cursor);
    assert_eq!(session.history_state().unwrap(), before_history);
    assert_eq!(session.current_catalog().unwrap(), catalog);
    let folders = pollster::block_on(
        session.query_project_folders_source(query(&session, ProjectFoldersSource::Author)),
    )
    .unwrap();
    assert!(!folders.folders.iter().any(|p| p.as_str() == "ReviewedOnly"));
}

#[cfg(unix)]
#[test]
fn production_restore_grant_prepares_opaque_plan_and_cancel_preserves_full_trash_bundle() {
    use crate::automation::authorization::{authorize_delegation, authorize_host_operation};
    let (_provider, session, mut app) = fixture();
    create_folder(&session, "HostTrash");
    let target = ProjectEntryRef::Folder {
        path: db::AssetPath::new("HostTrash").unwrap(),
    };
    for command in [
        ProjectCommand::CreateFolder {
            parent: target.clone(),
            name: "Empty".into(),
        },
        ProjectCommand::DeleteEntries {
            targets: vec![target.clone()],
        },
    ] {
        let plan = pollster::block_on(session.prepare_session_edit(
            cell_id::SystemIdGenerator.generate(),
            command,
            "formal Host restore fixture".into(),
            session.current_project_revision().unwrap(),
            session.edit_cursor().unwrap(),
        ))
        .unwrap();
        assert_eq!(
            pollster::block_on(session.apply_prepared_session_edit(plan))
                .unwrap()
                .status,
            ProjectSessionEditStatus::AcceptedInSession
        );
    }
    let expected: Vec<_> = [
        ProjectFoldersSource::Author,
        ProjectFoldersSource::SelectedSaved,
        ProjectFoldersSource::Published,
    ]
    .into_iter()
    .map(|source| {
        pollster::block_on(session.query_project_folders_source(query(&session, source))).unwrap()
    })
    .collect();
    assert_eq!(
        expected[0].deleted_subtrees,
        vec![ProjectFolderTombstone {
            root: db::AssetPath::new("HostTrash").unwrap(),
            folders: vec![
                db::AssetPath::new("HostTrash").unwrap(),
                db::AssetPath::new("HostTrash/Empty").unwrap()
            ],
        }]
    );
    assert!(expected[1..].iter().all(|v| v.deleted_subtrees.is_empty()));
    let cursor = session.edit_cursor().unwrap();
    let history = session.history_state().unwrap();
    let catalog = session.current_catalog().unwrap();
    let scope = db::project_scope(&catalog).unwrap();
    let command = ProjectCommand::RestoreEntries {
        targets: vec![target],
    };
    assert_eq!(command_operation(&command), "command.prepare.restore");
    let plan = pollster::block_on(session.prepare_session_edit(
        cell_id::SystemIdGenerator.generate(),
        command.clone(),
        "real restore requirements".into(),
        session.current_project_revision().unwrap(),
        cursor,
    ))
    .unwrap();
    let requirements = plan.authorization_requirements();
    assert!(
        requirements
            .iter()
            .any(|r| r.capability.as_str() == "project.resource.restore")
    );
    assert!(
        !requirements
            .iter()
            .any(|r| r.capability.as_str() == "project.resource.delete")
    );
    assert!(authorize_delegation(
        "command.prepare.restore",
        requirements,
        Some(&scope),
        true
    ));
    assert!(!authorize_delegation(
        "command.prepare.restore",
        requirements,
        Some(&scope),
        false
    ));
    let foreign: cell_permission::ScopePath = "project/foreign-restore-project".parse().unwrap();
    assert!(!authorize_host_operation(
        "command.prepare.restore",
        requirements,
        Some(&foreign),
        true,
        true
    ));
    drop(plan);
    let authorize = |operation: &str, requirements: &[AuthorizationRequirement]| {
        authorize_host_operation(operation, requirements, Some(&scope), true, true)
    };
    let readonly = |operation: &str, requirements: &[AuthorizationRequirement]| {
        authorize_host_operation(operation, requirements, Some(&scope), false, true)
    };
    let deny_restore = |operation: &str, requirements: &[AuthorizationRequirement]| {
        operation != "command.prepare.restore"
            && authorize_host_operation(operation, requirements, Some(&scope), true, true)
    };
    assert!(
        deny_restore("command.prepare.delete", &[]),
        "the negative grant still permits Delete and must specifically deny Restore"
    );
    let current = || HostContext {
        session: Some(session.clone()),
        session_generation: 0,
        state: json!({}),
        busy: false,
        admission: HostAdmission::default(),
        runtime_access: None,
        authorize: &authorize,
    };
    let profile = super::super::schema::project_folder_authoring_profile();
    assert_eq!(profile["pure_folder_tombstones_supported"], true);
    assert_eq!(profile["asset_tombstones_supported"], false);
    assert_eq!(profile["producer_scope"], "asset_free_folder_subtrees");
    for check in [
        HostContext {
            authorize: &readonly,
            ..current()
        },
        HostContext {
            authorize: &deny_restore,
            ..current()
        },
    ] {
        let checked = checked_test_request(
            &app,
            &session,
            0,
            Request::Prepare {
                command: command.clone(),
                label: "restore denied by current Host grant".into(),
                expected_revision: session.current_project_revision().unwrap(),
            },
        );
        assert_eq!(
            dispatch(&mut app, checked, &check).unwrap_err().code,
            "permission_denied"
        );
    }
    let caps = host_capabilities(&current());
    let restore_cap = caps["effective_authoring"]["commands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["tag"] == "restore_entries")
        .unwrap();
    assert_eq!(restore_cap["implemented"], true);
    assert_eq!(restore_cap["supported"], true);
    let checked = checked_test_request(
        &app,
        &session,
        0,
        Request::Prepare {
            command,
            label: "production restore review".into(),
            expected_revision: session.current_project_revision().unwrap(),
        },
    );
    let started = dispatch(&mut app, checked, &current()).unwrap();
    let id = started["operation"].as_str().unwrap();
    let done = app.rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(done.id, id);
    assert!(matches!(
        &done.result,
        Finished::Prepared { plan: Ok(_), .. }
    ));
    app.tx.send(done).unwrap();
    app.pump(current(), &mut |_| Ok(json!({})));
    let OperationState::Completed { result } = &app.receipts[id].state else {
        panic!("real Restore delegation must deliver original opaque plan")
    };
    let prepared = result["prepared"].as_str().unwrap().to_owned();
    assert!(app.prepared.contains_key(&prepared));
    assert_eq!(
        dispatch(
            &mut app,
            Request::CancelPrepared {
                prepared: prepared.clone()
            },
            &current()
        )
        .unwrap()["cancelled"],
        true
    );
    assert!(!app.prepared.contains_key(&prepared));
    assert_eq!(session.edit_cursor().unwrap(), cursor);
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(session.current_catalog().unwrap(), catalog);
    for before in expected {
        let after = pollster::block_on(
            session.query_project_folders_source(query(&session, before.source)),
        )
        .unwrap();
        assert_eq!(
            after, before,
            "prepare/cancel preserves the independent complete Core bundle"
        );
    }
}
