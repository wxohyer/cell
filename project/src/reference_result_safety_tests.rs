//! R3-C negative Core acceptance, reusing the owning formal Native Fs fixture.
use super::*;
use crate::reference_format as refs;
use cell_permission::PolicyRule;

const EVIDENCE: &str =
    "/Volumes/App/codex/cell-large-document-p2-p3-20261025/p3-r3c-result-lifecycle/core-safety";

fn preserve(f: &mut Fixture, case: &str) {
    // Unique QA process supplies TMPDIR/TMP/TEMP below the task artifact root.
    // Retain on panic, including the exact damaged HEAD or missing live object.
    f._temp.disable_cleanup(true);
    assert!(
        f.root.starts_with("/Volumes/App/codex"),
        "QA must set task-owned TMPDIR/TMP/TEMP"
    );
    evidence(f, case, serde_json::json!({"phase": "fixture-created"}));
}
fn evidence(f: &Fixture, case: &str, context: serde_json::Value) {
    let destination = PathBuf::from(EVIDENCE)
        .join(f.session.state.catalog.project_id.to_string())
        .join(case);
    std::fs::create_dir_all(&destination).unwrap();
    let mut pending = vec![f.root.clone()];
    let mut tree = BTreeMap::new();
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(directory).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                pending.push(path);
            } else {
                // The running lease may rename a listed temporary between list
                // and read. Record that observation without hiding the path.
                let value = match std::fs::read(&path) {
                    Ok(bytes) => {
                        serde_json::json!({"length": bytes.len(), "digest": BlobId::for_bytes(&bytes)})
                    }
                    Err(error) => serde_json::json!({"read_error": error.to_string()}),
                };
                tree.insert(
                    path.strip_prefix(&f.root).unwrap().display().to_string(),
                    value,
                );
            }
        }
    }
    std::fs::write(
        destination.join("context-and-tree.json"),
        serde_json::to_vec_pretty(
            &serde_json::json!({"root": f.root, "context": context, "tree": tree}),
        )
        .unwrap(),
    )
    .unwrap();
    for (source, target) in [
        (".cell/HEAD.json", "HEAD.json"),
        (".cell/session.lock", "session.lock"),
    ] {
        if let Ok(bytes) = std::fs::read(f.root.join(source)) {
            std::fs::write(destination.join(target), bytes).unwrap();
        }
    }
}

async fn query_fixture(f: &mut Fixture) -> ProjectCommandResultQuery {
    let request = f.request(f.a, 1).await;
    let plan = f.session.prepare_session_edit(&request).await.unwrap();
    let query = plan.result_query(1 << 20).unwrap();
    assert_eq!(
        f.session.apply_prepared_session_edit(plan).await.status,
        ProjectSessionEditStatus::AcceptedInSession
    );
    query
}
fn observe(f: &Fixture, q: &ProjectCommandResultQuery) -> ProjectCommandResultState {
    f.session
        .query_command_result(&f.principal, q, &OperationContext::default())
        .unwrap()
}
async fn save(f: &mut Fixture) {
    let request = source_save_request(f);
    let cursor = f.session.edit_cursor();
    assert_eq!(
        f.session
            .save_all_in_session(&request, cursor)
            .await
            .command
            .status,
        ProjectCommandStatus::Applied
    );
}
async fn cold(f: &Fixture) -> std::result::Result<refs::ReferenceLoaded, ProjectCommandError> {
    refs::load(
        &f.session.storage,
        ProjectAccessMode::ReadOnly,
        &[Arc::new(Adapter)],
        db::HistoryLimits::default(),
        None,
    )
    .await
}
fn fact_and_details(
    value: ProjectCommandResultState,
) -> (ProjectSettledCommandFact, ProjectCommandResultDetails) {
    match value {
        ProjectCommandResultState::Settled { fact, details } => (fact, details),
        other => panic!("lost original fact: {other:?}"),
    }
}

#[test]
fn result_query_current_authorization_and_complete_principal_binding() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        preserve(&mut f, "initial");
        let query = query_fixture(&mut f).await;
        let (original_fact, details) = fact_and_details(observe(&f, &query));
        assert!(matches!(
            details,
            ProjectCommandResultDetails::Available { .. }
        ));
        let cid = original_fact.command_id;
        let altered = [
            PrincipalContext::new(SystemIdGenerator.generate()),
            f.principal.clone().with_role(SystemIdGenerator.generate()),
            f.principal.clone().with_group(SystemIdGenerator.generate()),
            f.principal.clone().with_claim("r3c-test", "different"),
        ];
        for (index, principal) in altered.into_iter().enumerate() {
            let mut wrong = query.clone();
            let ProjectCommandResultBinding::Author { request } = &mut wrong.original else {
                unreachable!()
            };
            request.command.principal = principal;
            evidence(
                &f,
                &format!("principal-{index}"),
                serde_json::to_value(&wrong).unwrap(),
            );
            assert_eq!(
                f.session
                    .query_command_result(&f.principal, &wrong, &OperationContext::default())
                    .unwrap_err()
                    .code,
                ProjectErrorCode::PermissionDenied
            );
        }
        for retired in [false, true] {
            if retired {
                save(&mut f).await;
            }
            let (fact, details) = fact_and_details(observe(&f, &query));
            assert_eq!(fact, original_fact);
            assert_eq!(
                matches!(details, ProjectCommandResultDetails::Expired),
                retired
            );
            for capability in ["project.view", "asset.view"] {
                let scope = if capability == "project.view" {
                    db::project_scope(&f.session.state.catalog).unwrap()
                } else {
                    db::asset_scope(&f.session.state.catalog, f.a).unwrap()
                };
                let policy_id = SystemIdGenerator.generate();
                // Current policy injection matches existing authority-level tests;
                // this is not a claim that policy authoring used a public Command.
                f.session
                    .state
                    .catalog
                    .policies
                    .insert(PolicyRule::new(
                        policy_id,
                        SubjectSelector::Principal(f.principal.principal()),
                        capability.parse().unwrap(),
                        scope,
                        Effect::Deny,
                    ))
                    .unwrap();
                evidence(
                    &f,
                    &format!("deny-{retired}-{capability}"),
                    serde_json::json!({"query": query, "capability": capability, "retired": retired, "policies": f.session.state.catalog.policies}),
                );
                assert_eq!(
                    f.session
                        .query_command_result(&f.principal, &query, &OperationContext::default())
                        .unwrap_err()
                        .code,
                    ProjectErrorCode::PermissionDenied
                );
                let guard = f.session.command_result_availability(
                    &f.principal,
                    cid,
                    &OperationContext::default(),
                );
                if retired && capability == "asset.view" {
                    // Expired guard exposes only this project-visible small state.
                    assert_eq!(guard.unwrap(), ProjectCommandResultAvailability::Expired);
                } else {
                    assert_eq!(guard.unwrap_err().code, ProjectErrorCode::PermissionDenied);
                }
                f.session.state.catalog.policies.remove(policy_id).unwrap();
                assert_eq!(fact_and_details(observe(&f, &query)).0, original_fact);
            }
        }
        let ProjectCommandResultBinding::Author { request } = &query.original else {
            unreachable!()
        };
        let head = f
            .session
            .storage
            .read(
                &VirtualPath::new(
                    StorageScheme::Project,
                    crate::publication::PROJECT_HEAD_PATH,
                )
                .unwrap(),
                &OperationContext::default(),
            )
            .unwrap();
        let history = f.session.history.clone();
        let cursor = f.session.edit_cursor();
        let result = f.session.accept_in_session(request).await;
        assert_eq!(
            result.status,
            ProjectSessionEditStatus::ResultDetailsExpired
        );
        assert_eq!(
            (result.from, result.to, result.published_revision),
            (
                original_fact.from,
                original_fact.to,
                original_fact.published_revision
            )
        );
        assert_eq!(f.session.edit_cursor(), cursor);
        assert_same_history(&history, &f.session.history);
        assert_eq!(
            f.session
                .storage
                .read(
                    &VirtualPath::new(
                        StorageScheme::Project,
                        crate::publication::PROJECT_HEAD_PATH
                    )
                    .unwrap(),
                    &OperationContext::default()
                )
                .unwrap(),
            head
        );
    });
}

#[test]
fn production_expiry_cold_rejects_forged_watermarks_and_live_detail_loss() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        preserve(&mut f, "initial");
        let query = query_fixture(&mut f).await;
        save(&mut f).await;
        assert!(
            cold(&f).await.is_ok(),
            "real production Save cold positive control"
        );
        let project = f.session.state.catalog.project_id;
        let path = VirtualPath::new(
            StorageScheme::Project,
            crate::publication::PROJECT_HEAD_PATH,
        )
        .unwrap();
        let original_head = f
            .session
            .storage
            .read(&path, &OperationContext::default())
            .unwrap();
        let head: refs::Head = serde_json::from_slice(&original_head).unwrap();
        let batch = refs::ObjectBatch::default();
        let checkpoint: refs::Checkpoint = refs::read_mixed(
            &f.session.storage,
            &batch,
            &head.root_view.checkpoint,
            project,
            refs::Role::Checkpoint,
            &mut refs::Budget::cold(),
        )
        .await
        .unwrap();
        let root: refs::StateRoot = refs::read_mixed(
            &f.session.storage,
            &batch,
            &checkpoint.state,
            project,
            refs::Role::StateRoot,
            &mut refs::Budget::cold(),
        )
        .await
        .unwrap();
        assert!(root.expired_result_snapshots_through > 0);
        for watermark in [0, root.expired_result_snapshots_through + 1, u64::MAX] {
            let mut root = root.clone();
            root.expired_result_snapshots_through = watermark;
            let mut objects = refs::ObjectBatch::default();
            let mut checkpoint = checkpoint.clone();
            checkpoint.state = objects
                .put(
                    project,
                    refs::Role::StateRoot,
                    &root,
                    &mut refs::Budget::cold(),
                )
                .unwrap();
            let mut changed_head = head.clone();
            changed_head.root_view.checkpoint = objects
                .put(
                    project,
                    refs::Role::Checkpoint,
                    &checkpoint,
                    &mut refs::Budget::cold(),
                )
                .unwrap();
            objects
                .persist(&f.session.storage, &mut refs::Budget::cold())
                .await
                .unwrap();
            f.session
                .storage
                .write_atomic(
                    &path,
                    &serde_json::to_vec(&changed_head).unwrap(),
                    &OperationContext::default(),
                )
                .unwrap();
            let outcome = cold(&f).await;
            evidence(
                &f,
                &format!("watermark-{watermark}"),
                serde_json::json!({"watermark": watermark, "error": outcome.as_ref().err().map(|error| format!("{error:?}"))}),
            );
            assert!(
                outcome.is_err(),
                "typed negative watermark {watermark} must not open"
            );
            f.session
                .storage
                .write_atomic(&path, &original_head, &OperationContext::default())
                .unwrap();
            assert!(
                cold(&f).await.is_ok(),
                "restored production HEAD must reopen"
            );
        }
        // Latest Save's own request and diff are still required by its proof.
        // This is destructive negative input with exact restoration, never GC.
        let latest = f
            .session
            .reference
            .as_ref()
            .unwrap()
            .result_facts
            .values()
            .max_by_key(|fact| fact.wal_sequence)
            .unwrap()
            .clone();
        for reference in [&latest.request, &latest.actual_diff] {
            let object_path = crate::publication::resource_object_path(reference.digest).unwrap();
            let bytes = f
                .session
                .storage
                .read(&object_path, &OperationContext::default())
                .unwrap();
            f.session.storage.remove(&object_path).unwrap();
            let outcome = cold(&f).await;
            evidence(
                &f,
                &format!("missing-live-{:?}", reference.role),
                serde_json::json!({"reference": reference, "backup": bytes, "error": outcome.as_ref().err().map(|error| format!("{error:?}"))}),
            );
            assert!(
                outcome.is_err(),
                "missing live {:?} must not open",
                reference.role
            );
            f.session
                .storage
                .write_atomic(&object_path, &bytes, &OperationContext::default())
                .unwrap();
            assert!(cold(&f).await.is_ok());
        }
        // An accepted author's Request also remains a history-origin dependency.
        let ProjectCommandResultBinding::Author { request } = &query.original else {
            unreachable!()
        };
        let fact =
            f.session.reference.as_ref().unwrap().result_facts[&request.command.command_id].clone();
        let object_path = crate::publication::resource_object_path(fact.request.digest).unwrap();
        let bytes = f
            .session
            .storage
            .read(&object_path, &OperationContext::default())
            .unwrap();
        f.session.storage.remove(&object_path).unwrap();
        let outcome = cold(&f).await;
        evidence(
            &f,
            "missing-history-request",
            serde_json::json!({"reference": fact.request, "backup": bytes, "error": outcome.as_ref().err().map(|error| format!("{error:?}"))}),
        );
        assert!(
            outcome.is_err(),
            "retired receipt cannot excuse a missing history-origin Request"
        );
        f.session
            .storage
            .write_atomic(&object_path, &bytes, &OperationContext::default())
            .unwrap();
        assert!(cold(&f).await.is_ok());
        assert!(matches!(
            fact_and_details(observe(&f, &query)).1,
            ProjectCommandResultDetails::Expired
        ));
    });
}
