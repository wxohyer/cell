//! Independent persistence-boundary fault matrix; production code is never changed here.
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_storage::{
    ByteRange, MemoryStorage, Storage, StorageCapabilities, StorageMetadata, StorageMutation,
};
use std::sync::{Arc, Mutex};
#[derive(Default)]
struct Trace {
    events: Vec<String>,
    fail: Option<(usize, bool)>,
}
#[derive(Clone)]
struct FaultStorage {
    inner: Arc<dyn Storage>,
    trace: Arc<Mutex<Trace>>,
}
impl FaultStorage {
    fn boundary(&self, name: String, after: bool) -> Result<(), StorageError> {
        let mut t = self.trace.lock().unwrap();
        if !after {
            t.events.push(name);
        }
        if t.fail == Some((t.events.len(), after)) {
            t.fail = None;
            return Err(StorageError::InjectedFailure(
                "P1 independent migration boundary",
            ));
        }
        if let (Ok(index), Ok(phase), Ok(signal)) = (
            std::env::var("CELL_P1_KILL_INDEX"),
            std::env::var("CELL_P1_KILL_AFTER"),
            std::env::var("CELL_P1_KILL_SIGNAL"),
        ) {
            if index.parse::<usize>().ok() == Some(t.events.len()) && (phase == "true") == after {
                std::fs::write(signal, b"at persistence boundary").unwrap();
                loop {
                    std::thread::park();
                }
            }
        }
        Ok(())
    }
}
impl Storage for FaultStorage {
    fn capabilities(&self, s: StorageScheme) -> Result<StorageCapabilities, StorageError> {
        let mut c = self.inner.capabilities(s)?;
        c.atomic_batch = false;
        Ok(c)
    }
    fn read(&self, p: &VirtualPath, c: &OperationContext) -> Result<Vec<u8>, StorageError> {
        self.inner.read(p, c)
    }
    fn read_range(
        &self,
        p: &VirtualPath,
        r: ByteRange,
        c: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        self.inner.read_range(p, r, c)
    }
    fn write_atomic(
        &self,
        p: &VirtualPath,
        b: &[u8],
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.boundary(format!("write {}", p.path()), false)?;
        self.inner.write_atomic(p, b, c)?;
        self.boundary(String::new(), true)
    }
    fn apply_batch_atomic(
        &self,
        _: &[StorageMutation],
        _: &OperationContext,
    ) -> Result<(), StorageError> {
        Err(StorageError::Unsupported(
            "P1 fault storage does not permit batch",
        ))
    }
    fn metadata(&self, p: &VirtualPath) -> Result<StorageMetadata, StorageError> {
        self.inner.metadata(p)
    }
    fn list(&self, p: &VirtualPath) -> Result<Vec<StorageMetadata>, StorageError> {
        self.inner.list(p)
    }
    fn copy(
        &self,
        a: &VirtualPath,
        b: &VirtualPath,
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.inner.copy(a, b, c)
    }
    fn move_path(
        &self,
        a: &VirtualPath,
        b: &VirtualPath,
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.inner.move_path(a, b, c)
    }
    fn remove(&self, p: &VirtualPath) -> Result<(), StorageError> {
        self.boundary(format!("remove {}", p.path()), false)?;
        self.inner.remove(p)?;
        self.boundary(String::new(), true)
    }
    fn flush(&self, s: StorageScheme) -> Result<(), StorageError> {
        self.boundary("flush".into(), false)?;
        self.inner.flush(s)?;
        self.boundary(String::new(), true)
    }

    fn flush_parent(&self, path: &VirtualPath) -> Result<(), StorageError> {
        self.boundary(format!("flush_parent {}", path.path()), false)?;
        self.inner.flush_parent(path)?;
        self.boundary(String::new(), true)
    }
}
async fn fixture() -> (FaultStorage, ProjectFormatMigrationPlan, Vec<u8>, Vec<u8>) {
    fixture_on(Arc::new(MemoryStorage::default())).await
}
async fn fixture_on(
    inner: Arc<dyn Storage>,
) -> (FaultStorage, ProjectFormatMigrationPlan, Vec<u8>, Vec<u8>) {
    let mut ids = SequenceIdGenerator::new(982_500_000);
    let project = ids.generate();
    let cid = ids.generate();
    let store = FaultStorage {
        inner,
        trace: Arc::new(Mutex::new(Trace::default())),
    };
    let manifest = db::ProjectManifest::new(project, "Independent fault matrix");
    store
        .write_atomic(
            &path("project.json").unwrap(),
            &serde_json::to_vec(&manifest).unwrap(),
            &OperationContext::default(),
        )
        .unwrap();
    let state = crate::ProjectResourceState::new(
        db::ResourceCatalog::new(project, "Independent fault matrix"),
        Default::default(),
    )
    .unwrap();
    let session = crate::ProjectResourceSession::create_with_system_ids(
        store.clone(),
        state,
        crate::ProjectAccessMode::Writable,
    )
    .await
    .unwrap();
    drop(session);
    let proposal = plan(&store, cid).await.unwrap();
    let manifest = read(&store, "project.json").await.unwrap();
    let head = read(&store, PROJECT_HEAD_PATH).await.unwrap();
    *store.trace.lock().unwrap() = Trace::default();
    (store, proposal, manifest, head)
}
#[test]
fn every_migration_write_and_flush_before_after_failure_is_recoverable_or_keeps_old_envelopes() {
    pollster::block_on(async {
        let (store, proposal, _, _) = fixture().await;
        execute(&store, &proposal, || Ok(())).await.unwrap();
        let events = store.trace.lock().unwrap().events.clone();
        assert!(events.iter().any(|e| e == "write project.json"));
        assert!(
            events
                .iter()
                .any(|e| e == &format!("write {PROJECT_HEAD_PATH}"))
        );
        assert!(events.iter().any(|e| e == "flush"));
        for index in 1..=events.len() {
            for after in [false, true] {
                for direction in [
                    ProjectFormatMigrationDirection::Complete,
                    ProjectFormatMigrationDirection::RollBack,
                ] {
                    let (store, proposal, old_manifest, old_head) = fixture().await;
                    store.trace.lock().unwrap().fail = Some((index, after));
                    assert!(
                        execute(&store, &proposal, || Ok(())).await.is_err(),
                        "boundary={index}/{after}, {:?}",
                        events[index - 1]
                    );
                    if lookup_intent(&store, proposal.command_id())
                        .await
                        .unwrap()
                        .is_none()
                    {
                        assert_eq!(read(&store, "project.json").await.unwrap(), old_manifest);
                        assert_eq!(read(&store, PROJECT_HEAD_PATH).await.unwrap(), old_head);
                    } else {
                        let state = query(&store, proposal.command_id()).await.unwrap();
                        match state {
                            ProjectFormatMigrationState::Settled(proof) => {
                                assert_eq!(
                                    proof.direction,
                                    ProjectFormatMigrationDirection::Complete
                                );
                            }
                            ProjectFormatMigrationState::Pending => {
                                assert!(
                                    ordinary_open_gate(&store).await.is_err(),
                                    "ordinary open must not admit pending migration"
                                );
                                let chosen = optional(&store, &proof_path(proposal.command_id()))
                                    .await
                                    .unwrap()
                                    .map(|raw| {
                                        serde_json::from_slice::<ProjectFormatMigrationProof>(&raw)
                                            .unwrap()
                                            .direction
                                    })
                                    .unwrap_or(direction);
                                let proof = recover(&store, proposal.command_id(), chosen, || {
                                    Ok(())
                                })
                                .await
                                .unwrap_or_else(|e| {
                                    panic!(
                                        "boundary={index}/{after}, direction={direction:?}: {e:?}"
                                    )
                                });
                                assert_eq!(proof.direction, chosen);
                                if chosen == ProjectFormatMigrationDirection::RollBack {
                                    assert_eq!(
                                        read(&store, "project.json").await.unwrap(),
                                        old_manifest
                                    );
                                    assert_eq!(
                                        read(&store, PROJECT_HEAD_PATH).await.unwrap(),
                                        old_head
                                    );
                                }
                            }
                            ProjectFormatMigrationState::NotStarted => {
                                panic!("intent exists but query says not started")
                            }
                        }
                    }
                }
            }
        }
    });
}

#[test]
fn visible_proof_requires_successful_flush_confirmation_before_success_is_returned() {
    pollster::block_on(async {
        let (store, proposal, _, _) = fixture().await;
        let proof = execute(&store, &proposal, || Ok(())).await.unwrap();
        *store.trace.lock().unwrap() = Trace {
            events: vec![],
            fail: Some((1, false)),
        };
        assert!(
            confirm_result(&store, proposal.command_id(), &proof, &mut || Ok(()))
                .await
                .is_err()
        );
        assert_eq!(
            query(&store, proposal.command_id()).await.unwrap(),
            ProjectFormatMigrationState::Settled(proof.clone()),
            "observable proof remains available when durability reply fails"
        );
        assert_eq!(
            confirm_result(&store, proposal.command_id(), &proof, &mut || Ok(()))
                .await
                .unwrap(),
            proof
        );
    });
}
#[test]
fn lease_fencing_error_stops_migration_and_can_only_recover_with_original_intent() {
    pollster::block_on(async {
        let (store, proposal, _, _) = fixture().await;
        let mut calls = 0;
        execute(&store, &proposal, || {
            calls += 1;
            Ok(())
        })
        .await
        .unwrap();
        for failed in 1..=calls {
            let (store, proposal, old_manifest, old_head) = fixture().await;
            let mut count = 0;
            assert!(
                execute(&store, &proposal, || {
                    count += 1;
                    if count == failed {
                        Err(invalid("injected stale writer epoch"))
                    } else {
                        Ok(())
                    }
                })
                .await
                .is_err()
            );
            if lookup_intent(&store, proposal.command_id())
                .await
                .unwrap()
                .is_none()
            {
                assert_eq!(read(&store, "project.json").await.unwrap(), old_manifest);
                assert_eq!(read(&store, PROJECT_HEAD_PATH).await.unwrap(), old_head);
            } else {
                recover(
                    &store,
                    proposal.command_id(),
                    ProjectFormatMigrationDirection::Complete,
                    || Ok(()),
                )
                .await
                .unwrap();
            }
        }
    });
}

async fn rollback_fixture() -> (FaultStorage, ProjectFormatMigrationProof) {
    let (store, proposal, _, _) = fixture().await;
    let mut checks = 0;
    // Stop only after the durable intent is visible, before settling succeeds.
    let error = execute(&store, &proposal, || {
        checks += 1;
        if store
            .inner
            .metadata(&path(&migration_journal_path(proposal.command_id())).unwrap())
            .is_ok()
        {
            Err(invalid("stop after intent"))
        } else {
            Ok(())
        }
    })
    .await;
    assert!(error.is_err());
    let proof = recover(
        &store,
        proposal.command_id(),
        ProjectFormatMigrationDirection::RollBack,
        || Ok(()),
    )
    .await
    .unwrap();
    *store.trace.lock().unwrap() = Trace::default();
    (store, proof)
}
#[test]
fn rolled_back_migration_allows_new_command_and_retains_old_exact_proof_at_every_retry_boundary() {
    pollster::block_on(async {
        let (store, old) = rollback_fixture().await;
        let cid = SequenceIdGenerator::new(983_000_000).generate();
        let proposal = plan(&store, cid).await.unwrap();
        execute(&store, &proposal, || Ok(())).await.unwrap();
        let events = store.trace.lock().unwrap().events.clone();
        assert_eq!(
            query(&store, old.command_id).await.unwrap(),
            ProjectFormatMigrationState::Settled(old)
        );
        for index in 1..=events.len() {
            for after in [false, true] {
                let (store, old) = rollback_fixture().await;
                let proposal = plan(&store, cid).await.unwrap();
                store.trace.lock().unwrap().fail = Some((index, after));
                assert!(execute(&store, &proposal, || Ok(())).await.is_err());
                // Failure must never erase the previous command's exact terminal proof.
                assert_eq!(
                    query(&store, old.command_id).await.unwrap(),
                    ProjectFormatMigrationState::Settled(old.clone()),
                    "retry boundary={index}/{after}"
                );
                match query(&store, cid).await.unwrap() {
                    ProjectFormatMigrationState::Pending => {
                        recover(
                            &store,
                            cid,
                            ProjectFormatMigrationDirection::Complete,
                            || Ok(()),
                        )
                        .await
                        .unwrap();
                    }
                    ProjectFormatMigrationState::NotStarted => {}
                    ProjectFormatMigrationState::Settled(proof) => {
                        assert_eq!(proof.command_id, cid)
                    }
                }
            }
        }
    });
}

#[test]
#[ignore = "controlled child for Native persistence kill matrix"]
fn native_migration_kill_child() {
    let Some(root) = std::env::var_os("CELL_P1_KILL_ROOT") else {
        return;
    };
    let root = std::path::PathBuf::from(root);
    let proposal: ProjectFormatMigrationPlan =
        serde_json::from_slice(&std::fs::read(root.parent().unwrap().join("plan.json")).unwrap())
            .unwrap();
    let storage = cell_storage::DesktopFsStorage::builder()
        .mount(StorageScheme::Project, &root)
        .build()
        .unwrap();
    let store = FaultStorage {
        inner: Arc::new(storage),
        trace: Arc::new(Mutex::new(Trace::default())),
    };
    if std::env::var("CELL_P1_KILL_DIRECTION").as_deref() == Ok("roll_back") {
        pollster::block_on(recover(
            &store,
            proposal.command_id(),
            ProjectFormatMigrationDirection::RollBack,
            || Ok(()),
        ))
        .unwrap();
    } else {
        pollster::block_on(execute(&store, &proposal, || Ok(()))).unwrap();
    }
    panic!("kill child unexpectedly reached migration completion");
}
#[test]
fn native_sigkill_on_both_envelope_writes_and_flushes_keeps_original_or_explicitly_recovers() {
    pollster::block_on(async {
        for direction in [
            ProjectFormatMigrationDirection::Complete,
            ProjectFormatMigrationDirection::RollBack,
        ] {
            let (store, proposal, _, _) = if direction == ProjectFormatMigrationDirection::RollBack
            {
                pending_fixture().await
            } else {
                fixture().await
            };
            if direction == ProjectFormatMigrationDirection::RollBack {
                recover(&store, proposal.command_id(), direction, || Ok(()))
                    .await
                    .unwrap();
            } else {
                execute(&store, &proposal, || Ok(())).await.unwrap();
            }
            let events = store.trace.lock().unwrap().events.clone();
            let selected = events
                .iter()
                .enumerate()
                .filter(|(_, name)| {
                    name.as_str() == "write project.json"
                        || name.as_str() == format!("write {PROJECT_HEAD_PATH}")
                        || name.as_str() == "flush"
                        || name.as_str().starts_with("flush_parent ")
                        || name
                            .as_str()
                            .starts_with("write .cell/publication/journal/")
                        || name.as_str().ends_with("/proof.json")
                        || name.as_str() == format!("write {TERMINAL}")
                        || name
                            .as_str()
                            .starts_with("remove .cell/publication/journal/")
                })
                .map(|(i, _)| i + 1)
                .collect::<Vec<_>>();
            let output = std::path::Path::new(
                "/Volumes/App/codex/cell-large-document-p1/native-kill-matrix",
            );
            std::fs::create_dir_all(output).unwrap();
            for index in selected {
                for after in [false, true] {
                    let case = output.join(format!(
                        "{direction:?}-{index}-{after}-{}",
                        std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap()
                            .as_nanos()
                    ));
                    std::fs::create_dir_all(&case).unwrap();
                    let root = case.join("Native.cell");
                    std::fs::create_dir(&root).unwrap();
                    let storage = cell_storage::DesktopFsStorage::builder()
                        .mount(StorageScheme::Project, &root)
                        .build()
                        .unwrap();
                    let (store, proposal, manifest, head) = fixture_on(Arc::new(storage)).await;
                    if direction == ProjectFormatMigrationDirection::RollBack {
                        assert!(
                            execute(&store, &proposal, || {
                                if store
                                    .inner
                                    .metadata(
                                        &path(&migration_journal_path(proposal.command_id()))
                                            .unwrap(),
                                    )
                                    .is_ok()
                                {
                                    Err(invalid("stop before rollback kill matrix"))
                                } else {
                                    Ok(())
                                }
                            })
                            .await
                            .is_err()
                        );
                        *store.trace.lock().unwrap() = Trace::default();
                    }
                    std::fs::write(
                        case.join("plan.json"),
                        serde_json::to_vec(&proposal).unwrap(),
                    )
                    .unwrap();
                    let signal = case.join("boundary.signal");
                    let log = std::fs::File::create(case.join("child.log")).unwrap();
                    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
                        .args([
                            "--exact",
                            "format_migration::qa::native_migration_kill_child",
                            "--ignored",
                            "--nocapture",
                        ])
                        .env(
                            "CELL_P1_KILL_DIRECTION",
                            if direction == ProjectFormatMigrationDirection::RollBack {
                                "roll_back"
                            } else {
                                "complete"
                            },
                        )
                        .env("CELL_P1_KILL_ROOT", &root)
                        .env("CELL_P1_KILL_INDEX", index.to_string())
                        .env("CELL_P1_KILL_AFTER", after.to_string())
                        .env("CELL_P1_KILL_SIGNAL", &signal)
                        .stdout(log.try_clone().unwrap())
                        .stderr(log)
                        .spawn()
                        .unwrap();
                    let started = std::time::Instant::now();
                    while !signal.exists() {
                        if let Some(status) = child.try_wait().unwrap() {
                            panic!(
                                "child exited before target boundary={index}/{after}: {status}, {}",
                                case.display()
                            );
                        }
                        if started.elapsed() > std::time::Duration::from_secs(20) {
                            let _ = child.kill();
                            let _ = child.wait();
                            panic!("child did not reach boundary={index}/{after}");
                        }
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    child.kill().unwrap();
                    assert!(!child.wait().unwrap().success());
                    if lookup_intent(&store, proposal.command_id())
                        .await
                        .unwrap()
                        .is_none()
                    {
                        assert_eq!(read(&store, "project.json").await.unwrap(), manifest);
                        assert_eq!(read(&store, PROJECT_HEAD_PATH).await.unwrap(), head);
                    } else {
                        let state = query(&store, proposal.command_id()).await.unwrap();
                        if matches!(state, ProjectFormatMigrationState::Pending) {
                            assert!(ordinary_open_gate(&store).await.is_err());
                        }
                        let proof = recover(&store, proposal.command_id(), direction, || Ok(()))
                            .await
                            .unwrap();
                        assert_eq!(proof.command_id, proposal.command_id());
                    }
                }
            }
        }
    });
}

#[test]
fn active_terminal_direction_rejects_opposite_supported_envelopes_without_writes_but_old_query_stays_exact()
 {
    pollster::block_on(async {
        for completed in [false, true] {
            let (store, proof) = if completed {
                let (store, plan, _, _) = fixture().await;
                let proof = execute(&store, &plan, || Ok(())).await.unwrap();
                (store, proof)
            } else {
                rollback_fixture().await
            };
            let mut manifest: ProjectManifest =
                serde_json::from_slice(&read(&store, "project.json").await.unwrap()).unwrap();
            let mut head: ProjectHead =
                serde_json::from_slice(&read(&store, PROJECT_HEAD_PATH).await.unwrap()).unwrap();
            let (version, capabilities) = if completed {
                (1, None)
            } else {
                (
                    2,
                    Some(vec![
                        db::project_layout::UI_AUTHOR_DELTA_CAPABILITY.to_string(),
                    ]),
                )
            };
            manifest.format_version = version;
            manifest.required_capabilities = capabilities.clone();
            head.schema_version = version;
            head.required_capabilities = capabilities;
            store
                .inner
                .write_atomic(
                    &path("project.json").unwrap(),
                    &serde_json::to_vec(&manifest).unwrap(),
                    &OperationContext::default(),
                )
                .unwrap();
            store
                .inner
                .write_atomic(
                    &path(PROJECT_HEAD_PATH).unwrap(),
                    &serde_json::to_vec(&head).unwrap(),
                    &OperationContext::default(),
                )
                .unwrap();
            *store.trace.lock().unwrap() = Trace::default();
            assert!(
                ordinary_open_gate(&store).await.is_err(),
                "active terminal direction must gate ordinary reader/writer open"
            );
            assert!(
                confirm_ordinary_open(&store, &mut || Ok(())).await.is_err(),
                "same direction gate is repeated after writer lease"
            );
            assert!(
                store.trace.lock().unwrap().events.is_empty(),
                "rejection must not repair or flush contrary envelopes"
            );
            assert_eq!(
                query(&store, proof.command_id).await.unwrap(),
                ProjectFormatMigrationState::Settled(proof),
                "historical result identity is independent of later current-file validity"
            );
        }
    });
}

#[test]
#[cfg(feature = "memory-first-authoring")]
fn rollback_allows_normal_v1_edit_save_then_new_migration_preserves_old_terminal_proof() {
    use crate::{
        ProjectAccessMode, ProjectCommand, ProjectCommandRequest, ProjectCommandStatus,
        ProjectEntryRef, ProjectResourceSession, ProjectResourceState, ProjectSessionEditRequest,
        ProjectSessionEditStatus,
    };
    use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
    pollster::block_on(async {
        let mut ids = SequenceIdGenerator::new(984_200_000);
        let project = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let first = ids.generate();
        let second = ids.generate();
        let store = FaultStorage {
            inner: Arc::new(MemoryStorage::default()),
            trace: Arc::new(Mutex::new(Trace::default())),
        };
        store
            .inner
            .write_atomic(
                &path("project.json").unwrap(),
                &serde_json::to_vec(&ProjectManifest::new(project, "Rollback normal save"))
                    .unwrap(),
                &OperationContext::default(),
            )
            .unwrap();
        let mut catalog = db::ResourceCatalog::new(project, "Rollback normal save");
        let scope = db::project_scope(&catalog).unwrap();
        for cap in [
            "project.view",
            "asset.view",
            "project.resource.create",
            "project.domain.commit",
            "project.checkpoint",
        ] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    cap.parse().unwrap(),
                    scope.clone(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        drop(
            ProjectResourceSession::create(
                store.clone(),
                ProjectResourceState::new(catalog, Default::default()).unwrap(),
                ProjectAccessMode::Writable,
                ids.clone(),
                Default::default(),
            )
            .await
            .unwrap(),
        );
        let proposal = plan(&store, first).await.unwrap();
        assert!(
            execute(&store, &proposal, || {
                if store
                    .inner
                    .metadata(&path(&migration_journal_path(proposal.command_id())).unwrap())
                    .is_ok()
                {
                    Err(invalid("stop at visible intent"))
                } else {
                    Ok(())
                }
            })
            .await
            .is_err()
        );
        let old = recover(
            &store,
            first,
            ProjectFormatMigrationDirection::RollBack,
            || Ok(()),
        )
        .await
        .unwrap();
        let mut session = ProjectResourceSession::open(
            store.clone(),
            ProjectAccessMode::Writable,
            ids.clone(),
            Default::default(),
        )
        .await
        .unwrap();
        let request = ProjectCommandRequest {
            command_id: ids.generate(),
            expected_revision: session.revision(),
            principal: principal.clone(),
            label: "normal v1 after rollback".into(),
            merge_key: None,
            dry_run: false,
            command: ProjectCommand::CreateFolder {
                parent: ProjectEntryRef::Project { id: project },
                name: "after-rollback".into(),
            },
        };
        let cursor = session.edit_cursor();
        assert_eq!(
            session
                .accept_in_session(&ProjectSessionEditRequest {
                    command: request,
                    expected: cursor
                })
                .await
                .status,
            ProjectSessionEditStatus::AcceptedInSession
        );
        let saved = session
            .save_all_in_session(
                &ProjectCommandRequest {
                    command_id: ids.generate(),
                    expected_revision: session.revision(),
                    principal: principal.clone(),
                    label: "save v1 after rollback".into(),
                    merge_key: None,
                    dry_run: false,
                    command: ProjectCommand::SaveAll,
                },
                session.edit_cursor(),
            )
            .await;
        assert_eq!(
            saved.command.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            saved.command.diagnostics
        );
        drop(session);
        ordinary_open_gate(&store).await.unwrap();
        let reopened = ProjectResourceSession::open(
            store.clone(),
            ProjectAccessMode::ReadOnly,
            ids.clone(),
            Default::default(),
        )
        .await
        .unwrap();
        assert!(
            reopened
                .state()
                .folders
                .iter()
                .any(|p| p.as_str() == "after-rollback")
        );
        drop(reopened);
        let next = plan(&store, second).await.unwrap();
        let latest = execute(&store, &next, || Ok(())).await.unwrap();
        assert_eq!(latest.direction, ProjectFormatMigrationDirection::Complete);
        assert_eq!(
            query(&store, first).await.unwrap(),
            ProjectFormatMigrationState::Settled(old)
        );
        ordinary_open_gate(&store).await.unwrap();
    });
}

async fn pending_fixture() -> (FaultStorage, ProjectFormatMigrationPlan, Vec<u8>, Vec<u8>) {
    let (store, proposal, manifest, head) = fixture().await;
    assert!(
        execute(&store, &proposal, || {
            if store
                .inner
                .metadata(&path(&migration_journal_path(proposal.command_id())).unwrap())
                .is_ok()
            {
                Err(invalid("stop at the first authoritative migration journal"))
            } else {
                Ok(())
            }
        })
        .await
        .is_err()
    );
    *store.trace.lock().unwrap() = Trace::default();
    (store, proposal, manifest, head)
}

#[test]
fn pending_v1_envelopes_have_one_atomic_migration_guard_and_cannot_enter_publication_recovery() {
    pollster::block_on(async {
        let (store, proposal, manifest, head) = pending_fixture().await;
        assert_eq!(read(&store, "project.json").await.unwrap(), manifest);
        assert_eq!(read(&store, PROJECT_HEAD_PATH).await.unwrap(), head);
        assert!(optional(&store, LEGACY_INTENT).await.unwrap().is_none());
        let (intent, raw) = required_active_intent(&store, proposal.command_id())
            .await
            .unwrap();
        assert_eq!(intent.schema_version, MIGRATION_JOURNAL_SCHEMA_VERSION);
        assert_eq!(intent.plan, proposal);
        assert!(
            is_migration_journal(&migration_journal_path(proposal.command_id()), &raw).unwrap()
        );
        assert_eq!(
            query(&store, proposal.command_id()).await.unwrap(),
            ProjectFormatMigrationState::Pending
        );
        assert_eq!(
            inspect(&store).await.unwrap(),
            Some((proposal.project_id(), proposal.command_id()))
        );
        assert!(ordinary_open_gate(&store).await.is_err());
        let publisher = ProjectPublisher::new(BorrowedStorage(&store));
        assert!(publisher.preflight().await.is_err());
        assert!(publisher.recover().await.is_err());
        assert!(
            publisher
                .preflight_for_migration(&MigrationJournalAdmission {
                    command_id: proposal.command_id(),
                    intent_hash: BlobId::for_bytes(b"another migration journal"),
                })
                .await
                .is_err()
        );
        assert!(
            store.trace.lock().unwrap().events.is_empty(),
            "ordinary recovery must not abort, archive, repair or flush a migration record"
        );
    });
}

#[test]
fn unshipped_unguarded_intent_and_unknown_migration_roles_fail_closed_without_writes() {
    pollster::block_on(async {
        let (store, proposal, _, _) = fixture().await;
        store
            .inner
            .write_atomic(
                &path(LEGACY_INTENT).unwrap(),
                b"{\"schema_version\":1}",
                &OperationContext::default(),
            )
            .unwrap();
        assert!(ordinary_open_gate(&store).await.is_err());
        assert!(inspect(&store).await.is_err());
        assert!(query(&store, proposal.command_id()).await.is_err());
        assert!(plan(&store, proposal.command_id()).await.is_err());
        assert!(store.trace.lock().unwrap().events.is_empty());
        for corruption in ["kind", "schema_version", "filename", "multiple"] {
            let (store, proposal, _, _) = pending_fixture().await;
            let (intent, raw) = required_active_intent(&store, proposal.command_id())
                .await
                .unwrap();
            let guard = migration_journal_path(proposal.command_id());
            let mut value: serde_json::Value = serde_json::from_slice(&raw).unwrap();
            match corruption {
                "kind" => value["kind"] = "ordinary_publication".into(),
                "schema_version" => value["schema_version"] = 99.into(),
                "filename" => {
                    store.inner.remove(&path(&guard).unwrap()).unwrap();
                    store
                        .inner
                        .write_atomic(
                            &path(&format!("{MIGRATION_JOURNAL_ROOT}/wrong.json")).unwrap(),
                            &raw,
                            &OperationContext::default(),
                        )
                        .unwrap();
                }
                "multiple" => {
                    let mut second = intent;
                    second.plan.command_id = SequenceIdGenerator::new(987_000_000).generate();
                    store
                        .inner
                        .write_atomic(
                            &path(&migration_journal_path(second.plan.command_id)).unwrap(),
                            &bytes(&second).unwrap(),
                            &OperationContext::default(),
                        )
                        .unwrap();
                }
                _ => unreachable!(),
            }
            if matches!(corruption, "kind" | "schema_version") {
                store
                    .inner
                    .write_atomic(
                        &path(&guard).unwrap(),
                        &serde_json::to_vec(&value).unwrap(),
                        &OperationContext::default(),
                    )
                    .unwrap();
            }
            assert!(ordinary_open_gate(&store).await.is_err(), "{corruption}");
            assert!(inspect(&store).await.is_err(), "{corruption}");
            assert!(
                store.trace.lock().unwrap().events.is_empty(),
                "{corruption}"
            );
        }
    });
}

#[test]
fn proof_with_guard_is_cleanup_pending_and_never_reinstalls_roots_or_changes_direction() {
    pollster::block_on(async {
        let (store, proposal, _, _) = fixture().await;
        execute(&store, &proposal, || Ok(())).await.unwrap();
        let events = store.trace.lock().unwrap().events.clone();
        for boundary in [
            format!("write {TERMINAL}"),
            format!("remove {}", migration_journal_path(proposal.command_id())),
        ] {
            let index = events.iter().position(|event| event == &boundary).unwrap() + 1;
            let (store, proposal, _, _) = fixture().await;
            store.trace.lock().unwrap().fail = Some((index, false));
            assert!(execute(&store, &proposal, || Ok(())).await.is_err());
            assert!(
                optional(&store, &proof_path(proposal.command_id()))
                    .await
                    .unwrap()
                    .is_some()
            );
            assert_eq!(
                query(&store, proposal.command_id()).await.unwrap(),
                ProjectFormatMigrationState::Pending
            );
            assert!(ordinary_open_gate(&store).await.is_err());
            *store.trace.lock().unwrap() = Trace::default();
            assert!(
                recover(
                    &store,
                    proposal.command_id(),
                    ProjectFormatMigrationDirection::RollBack,
                    || Ok(())
                )
                .await
                .is_err()
            );
            assert!(store.trace.lock().unwrap().events.is_empty());
            let proof = recover(
                &store,
                proposal.command_id(),
                ProjectFormatMigrationDirection::Complete,
                || Ok(()),
            )
            .await
            .unwrap();
            assert_eq!(
                query(&store, proposal.command_id()).await.unwrap(),
                ProjectFormatMigrationState::Settled(proof)
            );
            assert!(ordinary_open_gate(&store).await.is_ok());
            assert!(
                store.trace.lock().unwrap().events.iter().all(|event| {
                    event == "flush"
                        || event.starts_with("flush_parent ")
                        || event == &format!("write {TERMINAL}")
                        || event
                            == &format!("remove {}", migration_journal_path(proposal.command_id()))
                }),
                "cleanup must never replay protected roots"
            );
        }
    });
}

#[test]
fn rollback_guards_v1_roots_through_every_proof_terminal_and_remove_boundary() {
    pollster::block_on(async {
        let (store, proposal, _, _) = pending_fixture().await;
        recover(
            &store,
            proposal.command_id(),
            ProjectFormatMigrationDirection::RollBack,
            || Ok(()),
        )
        .await
        .unwrap();
        let events = store.trace.lock().unwrap().events.clone();
        for index in 1..=events.len() {
            for after in [false, true] {
                let (store, proposal, manifest, head) = pending_fixture().await;
                store.trace.lock().unwrap().fail = Some((index, after));
                assert!(
                    recover(
                        &store,
                        proposal.command_id(),
                        ProjectFormatMigrationDirection::RollBack,
                        || Ok(())
                    )
                    .await
                    .is_err(),
                    "rollback boundary={index}/{after}"
                );
                assert_eq!(read(&store, "project.json").await.unwrap(), manifest);
                assert_eq!(read(&store, PROJECT_HEAD_PATH).await.unwrap(), head);
                if active_intent(&store).await.unwrap().is_some() {
                    assert!(ordinary_open_gate(&store).await.is_err());
                    assert!(
                        ProjectPublisher::new(BorrowedStorage(&store))
                            .preflight()
                            .await
                            .is_err()
                    );
                    assert_eq!(
                        query(&store, proposal.command_id()).await.unwrap(),
                        ProjectFormatMigrationState::Pending
                    );
                }
                let proof = recover(
                    &store,
                    proposal.command_id(),
                    ProjectFormatMigrationDirection::RollBack,
                    || Ok(()),
                )
                .await
                .unwrap_or_else(|error| panic!("rollback boundary={index}/{after}: {error:?}"));
                assert_eq!(proof.direction, ProjectFormatMigrationDirection::RollBack);
                assert!(ordinary_open_gate(&store).await.is_ok());
            }
        }
    });
}

#[test]
fn historical_result_confirmation_does_not_clean_new_guard_or_replace_current_terminal() {
    pollster::block_on(async {
        let (store, old) = rollback_fixture().await;
        let original_terminal = read(&store, TERMINAL).await.unwrap();
        let next = plan(&store, SequenceIdGenerator::new(987_100_000).generate())
            .await
            .unwrap();
        assert!(
            execute(&store, &next, || {
                if store
                    .inner
                    .metadata(&path(&migration_journal_path(next.command_id())).unwrap())
                    .is_ok()
                {
                    Err(invalid("stop new attempt"))
                } else {
                    Ok(())
                }
            })
            .await
            .is_err()
        );
        let next_guard = required_active_intent(&store, next.command_id())
            .await
            .unwrap()
            .1;
        *store.trace.lock().unwrap() = Trace::default();
        assert_eq!(
            query(&store, old.command_id).await.unwrap(),
            ProjectFormatMigrationState::Settled(old.clone())
        );
        assert_eq!(
            confirm_result(&store, old.command_id, &old, &mut || Ok(()))
                .await
                .unwrap(),
            old
        );
        assert_eq!(read(&store, TERMINAL).await.unwrap(), original_terminal);
        assert_eq!(
            required_active_intent(&store, next.command_id())
                .await
                .unwrap()
                .1,
            next_guard
        );
        assert!(
            store
                .trace
                .lock()
                .unwrap()
                .events
                .iter()
                .all(|event| event == "flush" || event.starts_with("flush_parent "))
        );
        let new = recover(
            &store,
            next.command_id(),
            ProjectFormatMigrationDirection::Complete,
            || Ok(()),
        )
        .await
        .unwrap();
        let new_terminal = read(&store, TERMINAL).await.unwrap();
        let new_head = read(&store, PROJECT_HEAD_PATH).await.unwrap();
        let old = match query(&store, old.command_id).await.unwrap() {
            ProjectFormatMigrationState::Settled(proof) => proof,
            other => panic!("old result lost after the later attempt: {other:?}"),
        };
        confirm_result(&store, old.command_id, &old, &mut || Ok(()))
            .await
            .unwrap();
        assert_eq!(read(&store, TERMINAL).await.unwrap(), new_terminal);
        assert_eq!(read(&store, PROJECT_HEAD_PATH).await.unwrap(), new_head);
        assert_eq!(
            query(&store, new.command_id).await.unwrap(),
            ProjectFormatMigrationState::Settled(new)
        );
    });
}

#[test]
fn terminal_proof_with_changed_roots_refuses_cleanup_without_replaying_them() {
    pollster::block_on(async {
        let (store, proposal, _, _) = fixture().await;
        execute(&store, &proposal, || Ok(())).await.unwrap();
        let index = store
            .trace
            .lock()
            .unwrap()
            .events
            .iter()
            .position(|event| event == &format!("write {TERMINAL}"))
            .unwrap()
            + 1;
        let (store, proposal, old_manifest, _) = fixture().await;
        store.trace.lock().unwrap().fail = Some((index, false));
        assert!(execute(&store, &proposal, || Ok(())).await.is_err());
        store
            .inner
            .write_atomic(
                &path("project.json").unwrap(),
                &old_manifest,
                &OperationContext::default(),
            )
            .unwrap();
        *store.trace.lock().unwrap() = Trace::default();
        assert!(
            recover(
                &store,
                proposal.command_id(),
                ProjectFormatMigrationDirection::Complete,
                || Ok(())
            )
            .await
            .is_err()
        );
        assert_eq!(read(&store, "project.json").await.unwrap(), old_manifest);
        assert!(active_intent(&store).await.unwrap().is_some());
        assert!(
            store
                .trace
                .lock()
                .unwrap()
                .events
                .iter()
                .all(|event| event == "flush" || event.starts_with("flush_parent ")),
            "an existing terminal proof must never authorize root replay"
        );
    });
}

#[test]
fn visible_guard_absence_stays_uncertain_until_original_parent_confirmation_succeeds() {
    pollster::block_on(async {
        let (store, proposal, _, _) = fixture().await;
        execute(&store, &proposal, || Ok(())).await.unwrap();
        let remove_index = store
            .trace
            .lock()
            .unwrap()
            .events
            .iter()
            .position(|event| event.starts_with("remove .cell/publication/journal/"))
            .unwrap()
            + 1;
        let proof = match query(&store, proposal.command_id()).await.unwrap() {
            ProjectFormatMigrationState::Settled(proof) => proof,
            other => panic!("unexpected completed state: {other:?}"),
        };
        *store.trace.lock().unwrap() = Trace::default();
        confirm_result(&store, proposal.command_id(), &proof, &mut || Ok(()))
            .await
            .unwrap();
        let confirmation_index = store
            .trace
            .lock()
            .unwrap()
            .events
            .iter()
            .position(|event| event.starts_with("flush_parent "))
            .unwrap()
            + 1;

        let (store, proposal, _, _) = fixture().await;
        store.trace.lock().unwrap().fail = Some((remove_index, true));
        assert!(execute(&store, &proposal, || Ok(())).await.is_err());
        assert!(
            active_intent(&store).await.unwrap().is_none(),
            "unlink became visible before its successful reply"
        );
        let proof = match query(&store, proposal.command_id()).await.unwrap() {
            ProjectFormatMigrationState::Settled(proof) => proof,
            other => panic!("observation alone is not a durable success: {other:?}"),
        };
        for after in [false, true] {
            *store.trace.lock().unwrap() = Trace {
                events: Vec::new(),
                fail: Some((confirmation_index, after)),
            };
            assert!(
                confirm_result(&store, proposal.command_id(), &proof, &mut || Ok(()))
                    .await
                    .is_err(),
                "parent confirmation failure must preserve Unknown"
            );
            assert!(active_intent(&store).await.unwrap().is_none());
            assert!(
                store
                    .trace
                    .lock()
                    .unwrap()
                    .events
                    .iter()
                    .all(|event| event == "flush" || event.starts_with("flush_parent ")),
                "absence confirmation must not recreate a guard or reinstall roots"
            );
        }
        *store.trace.lock().unwrap() = Trace::default();
        assert_eq!(
            confirm_result(&store, proposal.command_id(), &proof, &mut || Ok(()))
                .await
                .unwrap(),
            proof
        );
        assert!(
            store
                .trace
                .lock()
                .unwrap()
                .events
                .iter()
                .any(|event| event.starts_with("flush_parent .cell/publication/journal/"))
        );
    });
}
