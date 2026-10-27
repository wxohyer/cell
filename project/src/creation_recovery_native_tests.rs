// R3-B真实Native Provider NeedsOpen窄门；空合法项目，无AssetIDs/Blueprint通过声称。
use super::*;

fn recovery_tree(root: &std::path::Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
    fn read(
        root: &std::path::Path,
        dir: &std::path::Path,
        out: &mut std::collections::BTreeMap<PathBuf, Vec<u8>>,
    ) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                read(root, &entry.path(), out)
            } else {
                out.insert(
                    entry.path().strip_prefix(root).unwrap().to_owned(),
                    std::fs::read(entry.path()).unwrap(),
                );
            }
        }
    }
    let mut out = std::collections::BTreeMap::new();
    if root.exists() {
        read(root, root, &mut out);
    }
    out
}
fn recovery_materials(
    parent: &std::path::Path,
    stage: &str,
    target: &std::path::Path,
    context: Option<&crate::ProjectCreationRecoveryContext>,
    details: serde_json::Value,
) {
    let destination = parent.join("forensics").join(stage);
    std::fs::create_dir_all(&destination).unwrap();
    let mut files = vec![];
    for (path, bytes) in recovery_tree(target) {
        let copied = destination.join("target").join(&path);
        std::fs::create_dir_all(copied.parent().unwrap()).unwrap();
        std::fs::write(copied, &bytes).unwrap();
        files.push(serde_json::json!({"path":path,"length":bytes.len(),"digest":db::BlobId::for_bytes(&bytes)}));
    }
    let receipt = serde_json::json!({"stage":stage,"target":target,"context":context,"details":details,"files":files});
    std::fs::write(
        destination.join("receipt.json"),
        serde_json::to_vec_pretty(&receipt).unwrap(),
    )
    .unwrap();
    println!("R3B recovery forensic {receipt}");
}
#[test]
fn native_creation_published_needs_open_recovers_original_context_without_recreate() {
    pollster::block_on(async {
        let artifacts = std::path::Path::new(
            "/Volumes/App/codex/cell-large-document-p2-p3-20261025/p3-r3b-creation-recovery/tests/native-needs-open",
        );
        std::fs::create_dir_all(artifacts).unwrap();
        let persistent = tempfile::tempdir_in(artifacts).unwrap().keep();
        let target = persistent.join("Original.cell");
        println!(
            "R3B actual creation persistent root={}",
            persistent.display()
        );
        let provider =
            DesktopProjectStoreProvider::with_user_state_root(persistent.join("user-state"));
        let request = ProjectCreateRequest {
            name: "Original R3B".into(),
            locator: Some(ProjectLocator::DesktopPath(target.clone())),
        };
        // 仅一次真实原create，旧cfg phase实际发生在no-overwrite publish之后、open之前。
        let failed = provider
            .create_project_transaction(
                request.clone(),
                Some(DesktopProjectCreatePhase::AfterPublish),
            )
            .await;
        let error = match failed {
            Err(error) => error,
            Ok(_) => panic!("real post-publication fault must fire"),
        };
        recovery_materials(
            &persistent,
            "original-needs-open-before-context-assert",
            &target,
            error.creation_recovery(),
            serde_json::json!({"original_create_request":request,"error":format!("{error:?}")}),
        );
        let context = error
            .creation_recovery()
            .expect("published NeedsOpen must retain the exact original publication context")
            .clone();
        assert!(matches!(
            context.stage(),
            crate::ProjectCreationRecoveryStage::Open
        ));
        assert_eq!(
            context.target().locator,
            ProjectLocator::DesktopPath(target.clone())
        );
        let original_head =
            std::fs::read(target.join(crate::publication::PROJECT_HEAD_PATH)).unwrap();
        assert_eq!(
            db::BlobId::for_bytes(&original_head),
            context.publication().final_head()
        );
        let original_objects = recovery_tree(&target.join(".cell/objects"));
        let location_path = target.join(".cell/creation-location.json");
        let original_location = std::fs::read(&location_path).unwrap();
        let location: serde_json::Value = serde_json::from_slice(&original_location).unwrap();
        assert_eq!(location["format"], "cell-native-creation-location");
        assert_eq!(location["version"], 1);
        assert_eq!(
            location["project"],
            serde_json::to_value(context.publication().project()).unwrap()
        );
        assert_eq!(location["target"], serde_json::to_value(&target).unwrap());
        assert!(
            location["retained_origin"]
                .as_str()
                .is_some_and(|p| !p.is_empty())
        );
        assert_eq!(
            context.retained_locator(),
            Some(&ProjectLocator::DesktopPath(target.clone()))
        );
        assert!(context.rename_confirmed());

        let original_project = context.publication().project();
        let original_publication = context.publication().publication();
        let original_plan = context.publication().plan();
        for attempt in 1..=2 {
            let request = crate::ProjectCreationRecoveryRequest {
                context: context.clone(),
            };
            // 正式恢复envelope沿原durable publication CID，非原Create的correlation CID。
            let request = crate::ProjectLifecycleRequest::recover_creation(request);
            assert_eq!(request.command_id, original_publication);
            let result = crate::ProjectLifecycleCommands::trusted_local(&provider)
                .execute(request)
                .await;
            let outcome = match &result.outcome {
                crate::ProjectLifecycleOutcome::Created(session) => {
                    serde_json::json!({"kind":"created","manifest":session.manifest()})
                }
                crate::ProjectLifecycleOutcome::CreatedNeedsOpen { record, error } => {
                    serde_json::json!({"kind":"created_needs_open","record":record,"error":format!("{error:?}"),"context":error.creation_recovery()})
                }
                crate::ProjectLifecycleOutcome::Rejected(error)
                | crate::ProjectLifecycleOutcome::Unknown(error) => {
                    serde_json::json!({"kind":"error","error":format!("{error:?}"),"context":error.creation_recovery()})
                }
                crate::ProjectLifecycleOutcome::Migrated(_) => {
                    serde_json::json!({"kind":"unexpected_migrated"})
                }
            };
            recovery_materials(
                &persistent,
                &format!("recover-{attempt}-before-result-assert"),
                &target,
                Some(&context),
                serde_json::json!({"original_project":original_project,"original_publication":original_publication,"original_plan":original_plan,"lifecycle_CID":result.command_id,"outcome":outcome,"template_factory_used":false}),
            );
            let session = result
                .into_session()
                .expect("original creation recovery must deliver the same project");
            assert_eq!(session.manifest().project_id, original_project);
            assert_eq!(
                std::fs::read(target.join(crate::publication::PROJECT_HEAD_PATH)).unwrap(),
                original_head
            );
            assert_eq!(
                recovery_tree(&target.join(".cell/objects")),
                original_objects
            );
            assert_eq!(
                std::fs::read(&location_path).unwrap(),
                original_location,
                "recovery must not rewrite the immutable native path binding"
            );
            assert_eq!(context.publication().publication(), original_publication);
            assert_eq!(context.publication().plan(), original_plan);
            drop(session); // 真正释放writer之后才重复原恢复请求。
        }
    });
}

fn native_recovery_fixture(
    case: &str,
) -> (
    PathBuf,
    PathBuf,
    DesktopProjectStoreProvider,
    ProjectCreateRequest,
) {
    let parent = PathBuf::from(
        "/Volumes/App/codex/cell-large-document-p2-p3-20261025/p3-r3b-creation-recovery/tests/native-matrix",
    );
    std::fs::create_dir_all(&parent).unwrap();
    let persistent = tempfile::Builder::new()
        .prefix(case)
        .tempdir_in(&parent)
        .unwrap()
        .keep();
    let target = persistent.join("Original.cell");
    println!(
        "R3B actual Native matrix case={case} root={}",
        persistent.display()
    );
    let provider = DesktopProjectStoreProvider::with_user_state_root(persistent.join("user-state"));
    let request = ProjectCreateRequest {
        name: format!("R3B {case}"),
        locator: Some(ProjectLocator::DesktopPath(target.clone())),
    };
    (persistent, target, provider, request)
}
fn retained_root(context: &crate::ProjectCreationRecoveryContext) -> PathBuf {
    match context.retained_locator() {
        Some(ProjectLocator::DesktopPath(path)) => path.clone(),
        other => panic!("actual Native retained locator required, got {other:?}"),
    }
}
fn recovery_outcome(result: &crate::ProjectLifecycleResult) -> serde_json::Value {
    match &result.outcome {
        crate::ProjectLifecycleOutcome::Created(session) => {
            serde_json::json!({"kind":"created","CID":result.command_id,"manifest":session.manifest()})
        }
        crate::ProjectLifecycleOutcome::CreatedNeedsOpen { record, error } => {
            serde_json::json!({"kind":"needs_open","CID":result.command_id,"record":record,"error":format!("{error:?}"),"context":error.creation_recovery()})
        }
        crate::ProjectLifecycleOutcome::Rejected(error)
        | crate::ProjectLifecycleOutcome::Unknown(error) => {
            serde_json::json!({"kind":"error","CID":result.command_id,"error":format!("{error:?}"),"context":error.creation_recovery()})
        }
        crate::ProjectLifecycleOutcome::Migrated(_) => {
            serde_json::json!({"kind":"unexpected_migration"})
        }
    }
}
async fn recover_original(
    provider: &DesktopProjectStoreProvider,
    context: &crate::ProjectCreationRecoveryContext,
) -> crate::ProjectLifecycleResult {
    crate::ProjectLifecycleCommands::trusted_local(provider)
        .execute(crate::ProjectLifecycleRequest::recover_creation(
            crate::ProjectCreationRecoveryRequest {
                context: context.clone(),
            },
        ))
        .await
}
fn actual_plan_bytes(
    root: &std::path::Path,
    context: &crate::ProjectCreationRecoveryContext,
) -> Vec<u8> {
    let path = crate::publication::resource_object_path(context.publication().plan()).unwrap();
    std::fs::read(root.join(path.path())).unwrap()
}
fn capture_lease(
    root: &std::path::Path,
    out: &std::sync::Mutex<Vec<(PathBuf, serde_json::Value)>>,
) {
    if let Ok(bytes) = std::fs::read(root.join(".cell/session.lock")) {
        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        out.lock()
            .unwrap()
            .push((root.to_owned(), value["lease_id"].clone()));
    }
}
#[test]
fn native_original_creation_source_intent_final_faults_recover_same_plan_and_lease_identity() {
    pollster::block_on(async {
        for variant in 0..3 {
            let (persistent, target, provider, request) =
                native_recovery_fixture(&format!("head-{variant}"));
            let leases = Arc::new(std::sync::Mutex::new(vec![]));
            let observed = leases.clone();
            let registration =
                creation_test_storage::register(&target, move |point, root, _bytes| {
                    capture_lease(root, &observed);
                    let fail = match variant {
                        0 => point == creation_test_storage::HeadIo::BeforeWrite(1),
                        1 => point == creation_test_storage::HeadIo::AfterWrite(1),
                        _ => point == creation_test_storage::HeadIo::AfterWrite(2),
                    };
                    if fail {
                        Err(StorageError::InjectedFailure(
                            "R3B actual original creation HEAD boundary",
                        ))
                    } else {
                        Ok(())
                    }
                })
                .unwrap();
            let probe = registration.probe();
            let result = provider
                .create_project_transaction(request.clone(), None)
                .await;
            let error = match result {
                Err(error) => error,
                Ok(session) => {
                    recovery_materials(
                        &persistent,
                        "unexpected-head-create-success",
                        &target,
                        None,
                        serde_json::json!({"request":request,"manifest":session.manifest(),"counts":probe.counts(),"written_heads":probe.written_heads()}),
                    );
                    drop(session);
                    panic!("actual creation HEAD fault must fire");
                }
            };
            let context = error.creation_recovery().cloned();
            let actual = context
                .as_ref()
                .map(retained_root)
                .unwrap_or_else(|| target.clone());
            recovery_materials(
                &persistent,
                "head-fault-before-assert",
                &actual,
                context.as_ref(),
                serde_json::json!({"request":request,"error":format!("{error:?}"),"counts":probe.counts(),"written_heads":probe.written_heads()}),
            );
            let context =
                context.expect("original publication fault must keep its original plan context");
            assert!(matches!(
                context.stage(),
                crate::ProjectCreationRecoveryStage::HeadPublication
            ));
            assert!(!target.exists());
            let before_objects = recovery_tree(&actual.join(".cell/objects"));
            let before_plan = actual_plan_bytes(&actual, &context);
            let head = std::fs::read(actual.join(crate::publication::PROJECT_HEAD_PATH));
            match variant {
                0 => {
                    assert!(matches!(head,Err(ref e) if e.kind()==std::io::ErrorKind::NotFound));
                    assert_eq!(probe.counts().1, 0);
                }
                1 => {
                    assert_eq!(
                        db::BlobId::for_bytes(&head.unwrap()),
                        context.publication().intent_head()
                    );
                    assert_eq!(probe.counts().1, 1);
                }
                _ => {
                    assert_eq!(
                        db::BlobId::for_bytes(&head.unwrap()),
                        context.publication().final_head()
                    );
                    assert_eq!(probe.counts().1, 2);
                }
            }
            let result = recover_original(&provider, &context).await;
            recovery_materials(
                &persistent,
                "head-recovered-before-assert",
                &target,
                Some(&context),
                serde_json::json!({"outcome":recovery_outcome(&result),"counts":probe.counts(),"written_heads":probe.written_heads(),"actual_leases":leases.lock().unwrap().clone()}),
            );
            let session = result
                .into_session()
                .expect("same original creation must recover");
            assert_eq!(
                session.manifest().project_id,
                context.publication().project()
            );
            assert_eq!(
                db::BlobId::for_bytes(
                    &std::fs::read(target.join(crate::publication::PROJECT_HEAD_PATH)).unwrap()
                ),
                context.publication().final_head()
            );
            assert_eq!(actual_plan_bytes(&target, &context), before_plan);
            assert_eq!(recovery_tree(&target.join(".cell/objects")), before_objects);
            assert_eq!(probe.counts().1, if variant == 2 { 3 } else { 2 });
            let observed = leases.lock().unwrap();
            let (lease_root, lease_id) = observed
                .last()
                .expect("real recovery lease must be visible during its reACK");
            assert_ne!(
                lease_root, &target,
                "recovery must hold its original lease while still staged"
            );
            let target_lease: serde_json::Value =
                serde_json::from_slice(&std::fs::read(target.join(".cell/session.lock")).unwrap())
                    .unwrap();
            assert_eq!(&target_lease["lease_id"], lease_id);
            drop(observed);
            assert!(
                !actual.exists(),
                "no second staging workspace may remain after same-lease rename"
            );
            drop(session);
        }
    });
}

#[cfg(unix)]
#[derive(Default)]
struct PermissionRestore(std::sync::Mutex<Vec<(PathBuf, std::fs::Permissions)>>);
#[cfg(unix)]
impl PermissionRestore {
    fn change(&self, path: &std::path::Path, mode: u32) -> Result<(), StorageError> {
        use std::os::unix::fs::PermissionsExt;
        let old = std::fs::metadata(path)
            .map_err(|e| StorageError::Io {
                operation: "test actual permission metadata",
                message: e.to_string(),
            })?
            .permissions();
        self.0.lock().unwrap().push((path.to_owned(), old));
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).map_err(|e| {
            StorageError::Io {
                operation: "test actual filesystem permissions",
                message: e.to_string(),
            }
        })
    }
    fn restore(&self) {
        for (path, permissions) in self.0.lock().unwrap().drain(..).rev() {
            std::fs::set_permissions(path, permissions).unwrap();
        }
    }
}
#[cfg(unix)]
impl Drop for PermissionRestore {
    fn drop(&mut self) {
        for (path, permissions) in self
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .drain(..)
            .rev()
        {
            let _ = std::fs::set_permissions(path, permissions);
        }
    }
}
#[cfg(unix)]
#[test]
fn native_actual_workspace_sync_rename_parent_sync_failures_retain_and_recover_original() {
    pollster::block_on(async {
        for variant in 0..3 {
            let (persistent, target, provider, request) =
                native_recovery_fixture(&format!("workspace-{variant}"));
            let restore = Arc::new(PermissionRestore::default());
            let change = restore.clone();
            let parent = persistent.clone();
            let leases = Arc::new(std::sync::Mutex::new(vec![]));
            let observed = leases.clone();
            let registration = creation_test_storage::register(&target, move |point, actual, _| {
                capture_lease(actual, &observed);
                if point == creation_test_storage::HeadIo::AfterWrite(2) {
                    match variant {
                        0 => change.change(&actual.join("project.json"), 0o400)?,
                        1 => change.change(&parent, 0o500)?,
                        _ => change.change(&parent, 0o311)?,
                    }
                }
                Ok(())
            })
            .unwrap();
            let probe = registration.probe();
            let result = provider
                .create_project_transaction(request.clone(), None)
                .await;
            // 权限必须在任何forensic/产品断言前恢复；故障成功只以实际phase错误证明。
            restore.restore();
            let error = match result {
                Err(error) => error,
                Ok(session) => {
                    recovery_materials(
                        &persistent,
                        "unexpected-workspace-create-success",
                        &target,
                        None,
                        serde_json::json!({"request":request,"variant":variant,"manifest":session.manifest(),"counts":probe.counts(),"written_heads":probe.written_heads()}),
                    );
                    drop(session);
                    panic!("actual workspace barrier must fail (variant {variant})");
                }
            };
            let context = error.creation_recovery().cloned();
            let actual = context
                .as_ref()
                .map(retained_root)
                .unwrap_or_else(|| target.clone());
            recovery_materials(
                &persistent,
                "workspace-fault-before-assert",
                &actual,
                context.as_ref(),
                serde_json::json!({"request":request,"error":format!("{error:?}"),"counts":probe.counts(),"written_heads":probe.written_heads()}),
            );
            let context = context.expect("real workspace error must retain original creation");
            match variant {
                0 => assert!(matches!(
                    context.stage(),
                    crate::ProjectCreationRecoveryStage::WorkspaceStagingSync
                )),
                1 => assert!(matches!(
                    context.stage(),
                    crate::ProjectCreationRecoveryStage::WorkspaceRename
                )),
                _ => assert!(matches!(
                    context.stage(),
                    crate::ProjectCreationRecoveryStage::WorkspaceParentSync
                )),
            }
            assert_eq!(context.rename_confirmed(), variant == 2);
            assert_eq!(target.exists(), variant == 2);
            assert_eq!(probe.counts().1, 2);
            let objects = recovery_tree(&actual.join(".cell/objects"));
            let plan_bytes = actual_plan_bytes(&actual, &context);
            let result = recover_original(&provider, &context).await;
            recovery_materials(
                &persistent,
                "workspace-recovered-before-assert",
                &target,
                Some(&context),
                serde_json::json!({"outcome":recovery_outcome(&result),"counts":probe.counts(),"written_heads":probe.written_heads(),"actual_leases":leases.lock().unwrap().clone()}),
            );
            let session = result
                .into_session()
                .expect("same original workspace must recover");
            assert_eq!(
                session.manifest().project_id,
                context.publication().project()
            );
            assert_eq!(actual_plan_bytes(&target, &context), plan_bytes);
            assert_eq!(recovery_tree(&target.join(".cell/objects")), objects);
            assert_eq!(probe.counts().1, 3);
            assert_eq!(
                db::BlobId::for_bytes(
                    &std::fs::read(target.join(crate::publication::PROJECT_HEAD_PATH)).unwrap()
                ),
                context.publication().final_head()
            );
            let captured = leases.lock().unwrap();
            let (lease_root, lease_id) = captured.last().unwrap();
            if variant < 2 {
                assert_ne!(lease_root, &target);
            } else {
                assert_eq!(lease_root, &target);
            }
            let final_lease: serde_json::Value =
                serde_json::from_slice(&std::fs::read(target.join(".cell/session.lock")).unwrap())
                    .unwrap();
            assert_eq!(&final_lease["lease_id"], lease_id);
            drop(captured);
            drop(session);
        }
    });
}

#[test]
fn native_late_target_preserves_both_workspaces_and_refuses_recovery_overwrite() {
    pollster::block_on(async {
        let (persistent, target, provider, request) = native_recovery_fixture("late-target");
        let occupied = target.clone();
        let registration = creation_test_storage::register(&target, move |point, _, _| {
            if point == creation_test_storage::HeadIo::AfterWrite(2) {
                std::fs::create_dir(&occupied).map_err(|e| StorageError::Io {
                    operation: "test actual late target create",
                    message: e.to_string(),
                })?;
                std::fs::write(
                    occupied.join("foreign-sentinel.bin"),
                    b"foreign target must survive unchanged",
                )
                .map_err(|e| StorageError::Io {
                    operation: "test actual late target sentinel",
                    message: e.to_string(),
                })?;
            }
            Ok(())
        })
        .unwrap();
        let probe = registration.probe();
        let result = provider
            .create_project_transaction(request.clone(), None)
            .await;
        let error = match result {
            Err(error) => error,
            Ok(session) => {
                recovery_materials(
                    &persistent,
                    "unexpected-late-target-create-success",
                    &target,
                    None,
                    serde_json::json!({"request":request,"manifest":session.manifest(),"counts":probe.counts(),"written_heads":probe.written_heads()}),
                );
                drop(session);
                panic!("late occupied destination must not be overwritten");
            }
        };
        let context = error.creation_recovery().cloned();
        let retained = context
            .as_ref()
            .map(retained_root)
            .unwrap_or_else(|| target.clone());
        recovery_materials(
            &persistent,
            "late-target-before-context-assert",
            &target,
            context.as_ref(),
            serde_json::json!({"request":request,"error":format!("{error:?}"),"counts":probe.counts(),"written_heads":probe.written_heads()}),
        );
        recovery_materials(
            &persistent,
            "late-target-retained-before-context-assert",
            &retained,
            context.as_ref(),
            serde_json::json!({"error":format!("{error:?}")}),
        );
        let context = context.expect("complete late-collision candidate must not be deleted");
        assert!(matches!(
            context.stage(),
            crate::ProjectCreationRecoveryStage::WorkspaceRename
        ));
        assert!(!context.rename_confirmed());
        assert_ne!(retained, target);
        assert!(retained.is_dir() && target.is_dir());
        let retained_before = recovery_tree(&retained);
        let target_before = recovery_tree(&target);
        let counts = probe.counts();
        assert_eq!(
            target_before
                .get(&PathBuf::from("foreign-sentinel.bin"))
                .unwrap(),
            b"foreign target must survive unchanged"
        );
        let result = recover_original(&provider, &context).await;
        recovery_materials(
            &persistent,
            "late-target-recovery-refused",
            &target,
            Some(&context),
            serde_json::json!({"outcome":recovery_outcome(&result),"counts":probe.counts()}),
        );
        recovery_materials(
            &persistent,
            "late-retained-recovery-refused",
            &retained,
            Some(&context),
            serde_json::json!({"outcome":recovery_outcome(&result)}),
        );
        let error = match result.into_session() {
            Err(error) => error,
            Ok(_) => panic!("both real workspaces must prevent recovery overwrite"),
        };
        assert_eq!(error.code(), ProjectStoreErrorCode::Conflict);
        assert_eq!(recovery_tree(&target), target_before);
        assert_eq!(recovery_tree(&retained), retained_before);
        assert_eq!(probe.counts(), counts);
    });
}
// R3-B严格拒绝门，所有请求与损坏均绑定真实故障现场。
// 正例ctx只来自实际故障；改变字段只通过外部serde JSON请求，绝不作为成功fixture。
async fn native_negative_context(
    case: &str,
    staged: bool,
) -> (
    PathBuf,
    PathBuf,
    DesktopProjectStoreProvider,
    crate::ProjectCreationRecoveryContext,
    creation_test_storage::Registration,
) {
    let (persistent, target, provider, request) = native_recovery_fixture(case);
    let registration = creation_test_storage::register(&target, move |point, _, _| {
        if staged && point == creation_test_storage::HeadIo::BeforeWrite(1) {
            Err(StorageError::InjectedFailure(
                "R3B negative fixture real initial Source publication fault",
            ))
        } else {
            Ok(())
        }
    })
    .unwrap();
    let created = provider
        .create_project_transaction(
            request.clone(),
            if staged {
                None
            } else {
                Some(DesktopProjectCreatePhase::AfterPublish)
            },
        )
        .await;
    let error = match created {
        Err(error) => error,
        Ok(_) => panic!("negative fixture must return a real recovery context"),
    };
    let context = error.creation_recovery().cloned();
    let actual = context
        .as_ref()
        .map(retained_root)
        .unwrap_or_else(|| target.clone());
    recovery_materials(
        &persistent,
        "negative-fixture-before-assert",
        &actual,
        context.as_ref(),
        serde_json::json!({"request":request,"error":format!("{error:?}"),"counts":registration.probe().counts()}),
    );
    (
        persistent,
        target,
        provider,
        context.expect("actual fault context"),
        registration,
    )
}
#[test]
fn native_recover_capability_and_publication_correlation_reject_before_provider_io() {
    pollster::block_on(async {
        let (persistent, target, provider, context, registration) =
            native_negative_context("authority-envelope", false).await;
        let before = native_nonlease_tree(&target);
        let counts = registration.probe().counts();
        let request = crate::ProjectLifecycleRequest::recover_creation(
            crate::ProjectCreationRecoveryRequest {
                context: context.clone(),
            },
        );
        let denied = crate::ProjectLifecycleCommands::new(
            &provider,
            cell_permission::PrincipalContext::new(SystemIdGenerator.generate()),
            cell_permission::PolicySet::new(),
            "project-store/local".parse().unwrap(),
        );
        let result = denied.execute(request.clone()).await;
        recovery_materials(
            &persistent,
            "capability-denied-before-assert",
            &target,
            Some(&context),
            recovery_outcome(&result),
        );
        let error = match result.into_session() {
            Err(error) => error,
            Ok(_) => panic!("missing RecoverCreation capability cannot open a Session"),
        };
        assert_eq!(error.code(), ProjectStoreErrorCode::PermissionDenied);
        let mut wrong = request;
        wrong.command_id = SystemIdGenerator.generate();
        let result = crate::ProjectLifecycleCommands::trusted_local(&provider)
            .execute(wrong)
            .await;
        recovery_materials(
            &persistent,
            "wrong-envelope-cid-before-assert",
            &target,
            Some(&context),
            recovery_outcome(&result),
        );
        let error = match result.into_session() {
            Err(error) => error,
            Ok(_) => panic!("wrong recovery envelope CID cannot dispatch"),
        };
        assert_eq!(error.code(), ProjectStoreErrorCode::InvalidRequest);
        assert_eq!(native_nonlease_tree(&target), before);
        assert_eq!(registration.probe().counts(), counts);
    });
}
#[test]
fn native_deserialized_identity_and_retained_retarget_hints_cannot_redirect_original_creation() {
    pollster::block_on(async {
        let (persistent, target, provider, context, registration) =
            native_negative_context("untrusted-coordinates", true).await;
        let actual = retained_root(&context);
        let before = native_nonlease_tree(&actual);
        let counts = registration.probe().counts();
        let genuine = serde_json::to_value(crate::ProjectCreationRecoveryRequest {
            context: context.clone(),
        })
        .unwrap();
        for variant in 0..4 {
            let mut data = genuine.clone();
            match variant {
                0 => {
                    data["context"]["target"]["locator"] = serde_json::to_value(
                        ProjectLocator::DesktopPath(persistent.join("Retargeted.cell")),
                    )
                    .unwrap()
                }
                1 => {
                    let id: db::ProjectId = SystemIdGenerator.generate();
                    data["context"]["publication"]["project"] = serde_json::to_value(id).unwrap();
                    data["context"]["target"]["project_id"] = serde_json::to_value(id).unwrap();
                }
                2 => {
                    data["context"]["publication"]["plan"] =
                        serde_json::to_value(db::BlobId::for_bytes(b"missing original plan hash"))
                            .unwrap()
                }
                _ => {
                    data["context"]["publication"]["final_head"] =
                        serde_json::to_value(db::BlobId::for_bytes(b"wrong original Final hash"))
                            .unwrap()
                }
            }
            let untrusted: crate::ProjectCreationRecoveryRequest =
                serde_json::from_value(data.clone()).unwrap();
            let result = crate::ProjectLifecycleCommands::trusted_local(&provider)
                .execute(crate::ProjectLifecycleRequest::recover_creation(untrusted))
                .await;
            recovery_materials(
                &persistent,
                &format!("untrusted-{variant}-before-assert"),
                &actual,
                Some(&context),
                serde_json::json!({"untrusted_request":data,"outcome":recovery_outcome(&result),"counts":registration.probe().counts()}),
            );
            let error = match result.into_session() {
                Err(error) => error,
                Ok(_) => panic!("untrusted altered coordinates cannot yield any Session"),
            };
            // Code最终以Provider公开映射核准；plan不存在当前映射Internal并须另核原CAS NotFound原因，不能把任意Err充通过。
            if variant == 2 {
                assert_eq!(error.code(), ProjectStoreErrorCode::Internal);
                let request_plan: db::BlobId =
                    serde_json::from_value(data["context"]["publication"]["plan"].clone()).unwrap();
                let expected_path = crate::publication::resource_object_path(request_plan).unwrap();
                assert!(
                    error
                        .to_string()
                        .contains(&format!("storage object does not exist: {expected_path}")),
                    "failure must identify this request's actual missing plan: {error}"
                );
            } else {
                assert_eq!(error.code(), ProjectStoreErrorCode::InvalidRequest);
            }
            assert_eq!(native_nonlease_tree(&actual), before);
            assert!(!target.exists());
            assert!(!persistent.join("Retargeted.cell").exists());
            assert_eq!(registration.probe().counts().0, counts.0);
            assert_eq!(registration.probe().counts().1, counts.1);
        }
    });
}
#[test]
fn native_missing_durable_materials_and_live_owner_never_resurrect_or_overwrite_creation() {
    pollster::block_on(async {
        for variant in 0..5 {
            let (persistent, target, provider, context, registration) =
                native_negative_context(&format!("missing-material-{variant}"), false).await;
            let damaged = match variant {
                0 => target.join(".cell/creation-location.json"),
                1 => {
                    let path =
                        crate::publication::resource_object_path(context.publication().plan())
                            .unwrap();
                    target.join(path.path())
                }
                4 => target.join(".cell/creation-location.json"),
                _ => target.join(crate::publication::PROJECT_HEAD_PATH),
            };
            if variant < 3 {
                let original = std::fs::read(&damaged).unwrap();
                std::fs::write(persistent.join("removed-original-bytes.bin"), original).unwrap();
                std::fs::remove_file(&damaged).unwrap();
            }
            if variant == 4 {
                let original = std::fs::read(&damaged).unwrap();
                std::fs::write(persistent.join("original-location-record.bin"), &original).unwrap();
                let mut location: NativeCreationLocation =
                    serde_json::from_slice(&original).unwrap();
                location.target = persistent.join("ForeignTarget.cell");
                std::fs::write(&damaged, serde_json::to_vec(&location).unwrap()).unwrap();
            }
            let live = if variant == 3 {
                Some(
                    recover_original(&provider, &context)
                        .await
                        .into_session()
                        .unwrap(),
                )
            } else {
                None
            };
            let before = native_nonlease_tree(&target);
            let counts = registration.probe().counts();
            let result = recover_original(&provider, &context).await;
            recovery_materials(
                &persistent,
                "material-or-live-rejection-before-assert",
                &target,
                Some(&context),
                serde_json::json!({"variant":variant,"outcome":recovery_outcome(&result),"counts":registration.probe().counts()}),
            );
            let error = match result.into_session() {
                Err(error) => error,
                Ok(_) => {
                    panic!("missing authority bytes or existing live writer cannot be ignored")
                }
            };
            match variant {
                2 => {
                    assert_eq!(error.code(), ProjectStoreErrorCode::InvalidRequest);
                    assert!(
                        !damaged.exists(),
                        "published target without HEAD must not become initial Source(None)"
                    );
                }
                3 => assert_eq!(error.code(), ProjectStoreErrorCode::LeaseBusy),
                0 | 4 => assert_eq!(error.code(), ProjectStoreErrorCode::InvalidRequest),
                1 => {
                    assert_eq!(error.code(), ProjectStoreErrorCode::Internal);
                    let expected_path =
                        crate::publication::resource_object_path(context.publication().plan())
                            .unwrap();
                    assert!(
                        error
                            .to_string()
                            .contains(&format!("storage object does not exist: {expected_path}")),
                        "failure must identify this request's actual removed plan: {error}"
                    );
                }
                _ => unreachable!(),
            }
            assert_eq!(registration.probe().counts().0, counts.0);
            assert_eq!(registration.probe().counts().1, counts.1);
            assert_eq!(
                native_nonlease_tree(&target),
                before,
                "all nonlease bytes must survive rejected recovery"
            );
            drop(live);
        }
    });
}

fn native_nonlease_tree(root: &std::path::Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
    recovery_tree(root)
        .into_iter()
        .filter(|(path, _)| {
            path != &PathBuf::from(".cell/session.lock")
                && !path.starts_with(".cell/journal/lease-heartbeats")
        })
        .collect()
}
