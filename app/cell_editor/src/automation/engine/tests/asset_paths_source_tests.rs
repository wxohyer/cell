//! R4C1 real Native asset-path-only Host reads. Core edits seed the test; no GUI claims.
#![cfg(feature = "memory-authoring-test")]
use super::*;
use crate::automation::authorization;
use cell_project::*;
const ROOT: &str = "/Volumes/App/codex/cell-large-document-p2-p3-20261025/p3-r4-normal-project/p3-r4c-asset-lifecycle/r4c1-asset-paths/tests";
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
        ProjectLifecycleRequest::create_with_profile(
            ProjectCreateRequest {
                name: "Asset paths".into(),
                locator: Some(ProjectLocator::DesktopPath(root.join("asset-paths.cell"))),
            },
            crate::session_api::BLUEPRINT_SCALAR_PAIR_PROFILE.into(),
        ),
    ));
    let ProjectLifecycleOutcome::Created(session) = created.outcome else {
        panic!("formal Blueprint scalar-pair create required")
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
            &|operation, _| operation != "project.asset_paths_source"
        } else {
            &|operation, _| {
                !operation.starts_with("command.prepare") && operation != "command.apply"
            }
        },
    }
}
fn query(
    session: &ProjectSessionHandle,
    source: ProjectAssetPathsSource,
) -> ProjectAssetPathsSourceQuery {
    ProjectAssetPathsSourceQuery {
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
    expected: &ProjectAssetPathsSourceView,
    app: &Automation,
    generation: u64,
) -> ProjectAssetPathsSourceView {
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
fn asset_paths_source_delivery_rechecks_current_read_grant_and_original_source() {
    let (_provider, session, mut app) = fixture();
    for mode in ["grant", "generation", "cursor"] {
        let expected = pollster::block_on(
            session
                .query_project_asset_paths_source(query(&session, ProjectAssetPathsSource::Author)),
        )
        .unwrap();
        let started = dispatch(
            &mut app,
            Request::ProjectAssetPathsSource {
                query: query(&session, ProjectAssetPathsSource::Author),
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
fn asset_paths_source_decode_requires_exact_source_and_full_context() {
    let (_provider, session, _app) = fixture();
    for source in [
        ProjectAssetPathsSource::Author,
        ProjectAssetPathsSource::SelectedSaved,
        ProjectAssetPathsSource::Published,
    ] {
        let encoded = serde_json::to_value(Request::ProjectAssetPathsSource {
            query: query(&session, source),
        })
        .unwrap();
        assert!(serde_json::from_value::<Request>(encoded.clone()).is_ok());
        assert!(
            serde_json::from_value::<ProjectAssetPathsSourceQuery>(encoded["query"].clone())
                .is_ok()
        );
        for field in ["source", "expected_revision", "expected_cursor", "project"] {
            let mut missing = encoded.clone();
            missing["query"].as_object_mut().unwrap().remove(field);
            assert!(
                serde_json::from_value::<ProjectAssetPathsSourceQuery>(missing["query"].clone())
                    .is_err()
            );
            assert!(serde_json::from_value::<Request>(missing).is_err());
        }
        let mut extra = encoded.clone();
        extra["query"]["unknown"] = json!(true);
        assert!(
            serde_json::from_value::<ProjectAssetPathsSourceQuery>(extra["query"].clone()).is_err()
        );
        assert!(serde_json::from_value::<Request>(extra).is_err());
        let mut unknown_source = encoded;
        unknown_source["query"]["source"] = json!("cached_manifest");
        assert!(serde_json::from_value::<Request>(unknown_source).is_err());
    }
}
#[test]
fn real_pair_asset_paths_host_read_grant_and_projection_tokens() {
    let (_provider, session, mut app) = fixture();
    assert_eq!(session.current_catalog().unwrap().assets.len(), 2);
    let cursor = session.edit_cursor().unwrap();
    let history = session.history_state().unwrap();
    let initial = pollster::block_on(
        session.query_project_asset_paths_source(query(&session, ProjectAssetPathsSource::Author)),
    )
    .unwrap();
    // Catalog can change through an earlier ordinary Folder entry while path projection stays exact.
    create_folder(&session, "UnrelatedFolder");
    let a = *session
        .current_catalog()
        .unwrap()
        .assets
        .keys()
        .next()
        .unwrap();
    let result = pollster::block_on(session.accept_session_edit(
        cell_id::SystemIdGenerator.generate(),
        ProjectCommand::RenameEntry {
            target: ProjectEntryRef::Asset { id: a },
            name: "HostRenamed.bp".into(),
        },
        "Host path seed".into(),
        session.current_project_revision().unwrap(),
        session.edit_cursor().unwrap(),
    ))
    .unwrap();
    assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
    let before = session.current_catalog().unwrap();
    let current_cursor = session.edit_cursor().unwrap();
    let current_history = session.history_state().unwrap();
    let author = pollster::block_on(
        session.query_project_asset_paths_source(query(&session, ProjectAssetPathsSource::Author)),
    )
    .unwrap();
    assert_ne!(author.source_token, initial.source_token);
    assert_ne!(author.catalog_token, initial.catalog_token);
    assert_eq!(author.coverage, ProjectAssetPathsCoverage::AssetPathsOnly);
    // A Settings edit changes exact Catalog identity, never the path projection token.
    let settings = pollster::block_on(session.query_project_settings_source(
        ProjectSettingsSourceQuery {
            project: session.manifest().project_id,
            expected_revision: session.current_project_revision().unwrap(),
            expected_cursor: session.edit_cursor().unwrap(),
            source: ProjectSettingsSource::Author,
        },
    ))
    .unwrap();
    let mut changed = settings.settings;
    changed.description = "catalog versus path token".into();
    pollster::block_on(session.accept_session_edit(
        cell_id::SystemIdGenerator.generate(),
        ProjectCommand::UpdateProjectSettings {
            settings: changed,
            expected_manifest: settings.source_token,
        },
        "settings seed".into(),
        session.current_project_revision().unwrap(),
        session.edit_cursor().unwrap(),
    ))
    .unwrap();
    let after_settings = pollster::block_on(
        session.query_project_asset_paths_source(query(&session, ProjectAssetPathsSource::Author)),
    )
    .unwrap();
    assert_eq!(after_settings.source_token, author.source_token);
    assert_ne!(after_settings.catalog_token, author.catalog_token);
    let cursor_after_seed = session.edit_cursor().unwrap();
    let history_after_seed = session.history_state().unwrap();
    for source in [
        ProjectAssetPathsSource::Author,
        ProjectAssetPathsSource::SelectedSaved,
        ProjectAssetPathsSource::Published,
    ] {
        let expected =
            pollster::block_on(session.query_project_asset_paths_source(query(&session, source)))
                .unwrap();
        let started = dispatch(
            &mut app,
            Request::ProjectAssetPathsSource {
                query: query(&session, source),
            },
            &context(&session, false, 0),
        )
        .unwrap();
        let id = started["operation"].as_str().unwrap();
        let done = completion(&mut app, id);
        app.tx.send(done).unwrap();
        app.pump(context(&session, false, 0), &mut |_| Ok(json!({})));
        let OperationState::Completed { result } = &app.receipts[id].state else {
            panic!("read-only grant completes real query")
        };
        let actual = strict_host_view(result, &expected, &app, 0);
        assert_eq!(actual, expected);
        assert_eq!(actual.coverage, ProjectAssetPathsCoverage::AssetPathsOnly);
        assert_eq!(actual.records.len(), 2);
        assert!(result.get("document").is_none());
        assert!(result.get("folders").is_none());
        assert!(result.get("assets").is_none());
    }
    // A grant that allows writes still cannot supply a denied read grant.
    assert_eq!(
        dispatch(
            &mut app,
            Request::ProjectAssetPathsSource {
                query: query(&session, ProjectAssetPathsSource::Author)
            },
            &context(&session, true, 0)
        )
        .unwrap_err()
        .code,
        "permission_denied"
    );
    let checked = checked_test_request(
        &app,
        &session,
        0,
        Request::Prepare {
            command: ProjectCommand::RenameEntry {
                target: ProjectEntryRef::Asset { id: a },
                name: "Denied.bp".into(),
            },
            label: "denied write".into(),
            expected_revision: session.current_project_revision().unwrap(),
        },
    );
    assert_eq!(
        dispatch(&mut app, checked, &context(&session, false, 0))
            .unwrap_err()
            .code,
        "permission_denied"
    );
    assert_eq!(session.edit_cursor().unwrap(), cursor_after_seed);
    assert_eq!(session.history_state().unwrap(), history_after_seed);
    assert!(current_cursor.seq > cursor.seq);
    assert_ne!(current_history, history);
    assert_eq!(session.current_catalog().unwrap().assets, before.assets);
    #[cfg(unix)]
    {
        let scope = db::project_scope(&session.current_catalog().unwrap()).unwrap();
        for writes in [false, true] {
            assert!(authorization::authorize_host_operation(
                "project.asset_paths_source",
                &[],
                Some(&scope),
                writes,
                true
            ));
        }
    }
}
