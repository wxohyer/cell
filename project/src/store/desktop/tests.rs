//! 桌面端项目存储提供者的创建恢复、权限与工作区布局单元测试。

use std::{
    fs,
    sync::{Arc, Barrier},
};

use super::*;

#[derive(Default)]
struct ReadProbe {
    reject: std::sync::Mutex<Option<crate::ProjectReadAdmissionPhase>>,
    phases: std::sync::Mutex<Vec<crate::ProjectReadAdmissionPhase>>,
    provider: std::sync::Mutex<std::sync::Weak<DesktopProjectStoreProvider>>,
    bytes: std::sync::atomic::AtomicU64,
}
impl crate::ProjectReadAdmission for ReadProbe {
    fn reserve_known_layout(
        &self,
        phase: crate::ProjectReadAdmissionPhase,
        bytes: u64,
    ) -> Result<(), crate::ProjectReadAdmissionError> {
        if let Some(provider) = self.provider.lock().unwrap().upgrade() {
            assert!(
                provider.registry.admission_lock_is_free(),
                "quota callback underregistrylock"
            );
        }
        self.phases.lock().unwrap().push(phase);
        if self.reject.lock().unwrap().as_ref() == Some(&phase) {
            return Err(crate::ProjectReadAdmissionError::BudgetExceeded);
        }
        self.bytes
            .fetch_add(bytes, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }
}
fn create_read_fixture() -> (tempfile::TempDir, PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Admitted.cell");
    let creator =
        DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));
    drop(
        pollster::block_on(creator.create_project(ProjectCreateRequest {
            name: "Admitted".into(),
            locator: Some(ProjectLocator::DesktopPath(root.clone())),
        }))
        .unwrap(),
    );
    (temp, root)
}
fn read_handle(probe: Arc<ReadProbe>) -> crate::ProjectReadAdmissionHandle {
    crate::ProjectReadAdmissionHandle::new(probe)
}
#[test]
fn admitted_open_known_callbacks_are_outside_locks_and_none_authority_matches() {
    let (_temp, root) = create_read_fixture();
    let before_manifest = fs::read(root.join("project.json")).unwrap();
    let before_head = fs::read(root.join(".cell/HEAD.json")).unwrap();
    let probe = Arc::new(ReadProbe::default());
    let handle = read_handle(probe.clone());
    let provider = Arc::new(
        DesktopProjectStoreProvider::new_with_read_admission(handle.clone()).unwrap(),
    );
    *probe.provider.lock().unwrap() = Arc::downgrade(&provider);
    let first = pollster::block_on(
        provider
            .open_project_with_read_admission(
                ProjectLocator::DesktopPath(root.clone()),
                ProjectAccessMode::ReadOnly,
                Some(handle.clone()),
            )
            .unwrap(),
    )
    .unwrap();
    let second = pollster::block_on(
        provider
            .open_project_with_read_admission(
                ProjectLocator::DesktopPath(root.clone()),
                ProjectAccessMode::ReadOnly,
                Some(handle),
            )
            .unwrap(),
    )
    .unwrap();
    assert!(Arc::ptr_eq(&first, &second));
    let plain = DesktopProjectStoreProvider::new();
    let none = pollster::block_on(
        plain
            .open_project_with_read_admission(
                ProjectLocator::DesktopPath(root.clone()),
                ProjectAccessMode::ReadOnly,
                None,
            )
            .unwrap(),
    )
    .unwrap();
    assert_eq!(first.manifest(), none.manifest());
    assert_eq!(
        first.current_explorer_snapshot().unwrap().generation,
        none.current_explorer_snapshot().unwrap().generation
    );
    assert_eq!(
        fs::read(root.join("project.json")).unwrap(),
        before_manifest
    );
    assert_eq!(fs::read(root.join(".cell/HEAD.json")).unwrap(), before_head);
    let phases = probe.phases.lock().unwrap();
    assert!(phases.contains(&crate::ProjectReadAdmissionPhase::WorkspaceManifestBytes));
    assert!(phases.contains(&crate::ProjectReadAdmissionPhase::HeadBytes));
    drop(phases);
    let witness = Arc::downgrade(&probe);
    drop(probe);
    drop(provider);
    drop(first);
    assert!(
        witness.upgrade().is_some(),
        "actual reused Session still pins original port"
    );
    drop(second);
    assert!(
        witness.upgrade().is_none(),
        "port retires only after last admitted Session owner"
    );
}
#[test]
fn admitted_global_refusal_before_future_or_raw_read_preserves_registry_and_files() {
    let (_temp, root) = create_read_fixture();
    let manifest = fs::read(root.join("project.json")).unwrap();
    let head = fs::read(root.join(".cell/HEAD.json")).unwrap();
    let probe = Arc::new(ReadProbe::default());
    let handle = read_handle(probe.clone());
    let provider =
        DesktopProjectStoreProvider::new_with_read_admission(handle.clone()).unwrap();
    *probe.reject.lock().unwrap() = Some(crate::ProjectReadAdmissionPhase::ProviderControl);
    let error = provider
        .open_project_with_read_admission(
            ProjectLocator::DesktopPath(root.clone()),
            ProjectAccessMode::ReadOnly,
            Some(handle.clone()),
        )
        .err()
        .unwrap();
    assert_eq!(error.code(), ProjectStoreErrorCode::BudgetExceeded);
    assert_eq!(provider.registry.live_session_count(), 0);
    *probe.reject.lock().unwrap() =
        Some(crate::ProjectReadAdmissionPhase::WorkspaceManifestBytes);
    let error = pollster::block_on(
        provider
            .open_project_with_read_admission(
                ProjectLocator::DesktopPath(root.clone()),
                ProjectAccessMode::ReadOnly,
                Some(handle),
            )
            .unwrap(),
    )
    .err()
    .unwrap();
    assert_eq!(error.code(), ProjectStoreErrorCode::BudgetExceeded);
    assert_eq!(provider.registry.live_session_count(), 0);
    assert_eq!(fs::read(root.join("project.json")).unwrap(), manifest);
    assert_eq!(fs::read(root.join(".cell/HEAD.json")).unwrap(), head);
}
#[test]
fn admitted_head_quota_is_not_a_publication_recovery_failure() {
    let (_temp, root) = create_read_fixture();
    let before = fs::read(root.join(".cell/HEAD.json")).unwrap();
    let probe = Arc::new(ReadProbe::default());
    let handle = read_handle(probe.clone());
    let provider =
        DesktopProjectStoreProvider::new_with_read_admission(handle.clone()).unwrap();
    *probe.reject.lock().unwrap() = Some(crate::ProjectReadAdmissionPhase::HeadBytes);
    let failure = pollster::block_on(
        provider
            .open_project_with_read_admission(
                ProjectLocator::DesktopPath(root.clone()),
                ProjectAccessMode::ReadOnly,
                Some(handle),
            )
            .unwrap(),
    )
    .err()
    .unwrap();
    assert_eq!(failure.code(), ProjectStoreErrorCode::BudgetExceeded);
    assert_eq!(provider.registry.live_session_count(), 0);
    assert_eq!(fs::read(root.join(".cell/HEAD.json")).unwrap(), before);
    assert!(!failure.to_string().contains("requires recovery"));
}

#[test]
fn admitted_registry_does_not_retag_old_or_foreign_handle_sessions() {
    let (_temp, root) = create_read_fixture();
    let probe = Arc::new(ReadProbe::default());
    let handle = read_handle(probe);
    let provider =
        DesktopProjectStoreProvider::new_with_read_admission(handle.clone()).unwrap();
    let old = pollster::block_on(provider.open_project(
        ProjectLocator::DesktopPath(root.clone()),
        ProjectAccessMode::ReadOnly,
    ))
    .unwrap();
    let refused = pollster::block_on(
        provider
            .open_project_with_read_admission(
                ProjectLocator::DesktopPath(root.clone()),
                ProjectAccessMode::ReadOnly,
                Some(handle.clone()),
            )
            .unwrap(),
    )
    .err()
    .unwrap();
    assert_eq!(refused.code(), ProjectStoreErrorCode::Unsupported);
    assert_eq!(provider.registry.live_session_count(), 1);
    drop(old);
    let first = pollster::block_on(
        provider
            .open_project_with_read_admission(
                ProjectLocator::DesktopPath(root.clone()),
                ProjectAccessMode::ReadOnly,
                Some(handle),
            )
            .unwrap(),
    )
    .unwrap();
    let foreign = read_handle(Arc::new(ReadProbe::default()));
    assert_eq!(
        provider
            .open_project_with_read_admission(
                ProjectLocator::DesktopPath(root),
                ProjectAccessMode::ReadOnly,
                Some(foreign)
            )
            .err()
            .unwrap()
            .code(),
        ProjectStoreErrorCode::Unsupported
    );
    assert_eq!(provider.registry.live_session_count(), 1);
    drop(first);
}
#[test]
fn admitted_writable_request_is_rejected_before_any_callback_or_write() {
    let (_temp, root) = create_read_fixture();
    let probe = Arc::new(ReadProbe::default());
    let handle = read_handle(probe.clone());
    let provider =
        DesktopProjectStoreProvider::new_with_read_admission(handle.clone()).unwrap();
    let before = probe.phases.lock().unwrap().len();
    let head = fs::read(root.join(".cell/HEAD.json")).unwrap();
    assert_eq!(
        provider
            .open_project_with_read_admission(
                ProjectLocator::DesktopPath(root.clone()),
                ProjectAccessMode::Writable,
                Some(handle)
            )
            .err()
            .unwrap()
            .code(),
        ProjectStoreErrorCode::Unsupported
    );
    assert_eq!(probe.phases.lock().unwrap().len(), before);
    assert_eq!(fs::read(root.join(".cell/HEAD.json")).unwrap(), head);
    assert_eq!(provider.registry.live_session_count(), 0);
}

#[test]
fn provider_reuses_one_user_state_storage_across_concurrent_callers() {
    const CALLERS: usize = 8;
    let temporary = tempfile::tempdir().unwrap();
    let provider = Arc::new(DesktopProjectStoreProvider::with_user_state_root(
        temporary.path().join("user-state"),
    ));
    let barrier = Arc::new(Barrier::new(CALLERS));
    let callers = (0..CALLERS)
        .map(|_| {
            let provider = Arc::clone(&provider);
            let barrier = Arc::clone(&barrier);
            std::thread::spawn(move || {
                barrier.wait();
                provider.user_state_storage().unwrap()
            })
        })
        .collect::<Vec<_>>();

    let storages = callers
        .into_iter()
        .map(|caller| caller.join().unwrap())
        .collect::<Vec<_>>();
    assert!(
        storages
            .iter()
            .all(|storage| Arc::ptr_eq(storage, &storages[0]))
    );
}

fn create_request(root: &std::path::Path) -> ProjectCreateRequest {
    ProjectCreateRequest {
        name: "Atomic".into(),
        locator: Some(ProjectLocator::DesktopPath(root.to_owned())),
    }
}

#[test]
fn failed_project_initialization_leaves_no_final_workspace_or_staging() {
    for phase in [
        DesktopProjectCreatePhase::AfterWorkspace,
        DesktopProjectCreatePhase::AfterCatalog,
        DesktopProjectCreatePhase::BeforePublish,
    ] {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("Atomic.cell");
        let provider = DesktopProjectStoreProvider::with_user_state_root(
            temporary.path().join("user-state"),
        );
        assert!(
            pollster::block_on(
                provider.create_project_transaction(create_request(&root), Some(phase),)
            )
            .is_err()
        );
        assert!(!root.exists(), "final path leaked after {phase:?}");
        assert!(
            fs::read_dir(temporary.path()).unwrap().all(|entry| {
                !entry
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".cell-project-")
            }),
            "staging directory leaked after {phase:?}"
        );
    }
}

#[test]
fn post_publish_open_failure_still_leaves_a_valid_project() {
    fn walk(
        root: &std::path::Path,
        dir: &std::path::Path,
        files: &mut std::collections::BTreeMap<PathBuf, Vec<u8>>,
    ) {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                walk(root, &entry.path(), files);
            } else {
                files.insert(
                    entry.path().strip_prefix(root).unwrap().to_owned(),
                    fs::read(entry.path()).unwrap(),
                );
            }
        }
    }
    let artifacts = PathBuf::from(
        "/Volumes/App/codex/cell-large-document-p2-p3-20261025/p3-r3b-creation-recovery/tests/store-post-publish-open",
    );
    fs::create_dir_all(&artifacts).unwrap();
    let persistent = tempfile::tempdir_in(&artifacts).unwrap().keep();
    let root = persistent.join("Atomic.cell");
    println!(
        "post-publish ordinary-open persistent root={}",
        persistent.display()
    );
    let provider =
        DesktopProjectStoreProvider::with_user_state_root(persistent.join("user-state"));
    let result = pollster::block_on(provider.create_project_transaction(
        create_request(&root),
        Some(DesktopProjectCreatePhase::AfterPublish),
    ));
    let summary = match &result {
        Err(error) => format!("{error:?}"),
        Ok(_) => "unexpected successful creation".into(),
    };
    fs::write(persistent.join("original-create-result.txt"), summary).unwrap();
    let Err(ProjectStoreError::PublishedNeedsOpen { record, .. }) = result else {
        panic!("published project must retain its creation receipt");
    };
    assert_eq!(record.locator, ProjectLocator::DesktopPath(root.clone()));

    let workspace = ProjectWorkspace::open(&root).unwrap();
    assert_eq!(record.project_id, workspace.manifest().project_id);
    let before_head = fs::read(root.join(crate::publication::PROJECT_HEAD_PATH)).unwrap();
    // reference初次publication已占PR1；从原Final指向的实际PublishedCommit核同一值。
    let original_head: serde_json::Value = serde_json::from_slice(&before_head).unwrap();
    let published: crate::reference_format::ObjectRef =
        serde_json::from_value(original_head["root_view"]["published_commit"].clone())
            .unwrap();
    let published_path =
        crate::publication::resource_object_path(published.digest).unwrap();
    let published_bytes = fs::read(root.join(published_path.path())).unwrap();
    let published_bytes = db::publication_object_codec::decode(
        published_bytes,
        published.digest,
        crate::reference_format::CONTROL_BYTES,
    )
    .unwrap();
    let published_payload: serde_json::Value =
        serde_json::from_slice(&published_bytes).unwrap();
    let original_published_revision =
        published_payload["payload"]["publication_generation"]
            .as_u64()
            .unwrap();
    assert_eq!(original_published_revision, 1);
    let objects = root.join(".cell/objects");
    let mut before_objects = std::collections::BTreeMap::new();
    walk(&objects, &objects, &mut before_objects);
    // 已确认Final的普通打开走正式Provider；不调用RecoverCreation或旧格式Repository。
    let session = pollster::block_on(
        provider.open_project(record.locator.clone(), ProjectAccessMode::Writable),
    )
    .unwrap();
    let catalog = session.current_catalog().unwrap();
    fs::write(persistent.join("ordinary-open-receipt.json"), serde_json::to_vec_pretty(&serde_json::json!({"record":record,"manifest":session.manifest(),"catalog":catalog,"revision":session.current_project_revision().unwrap()})).unwrap()).unwrap();
    assert_eq!(catalog.project_id, workspace.manifest().project_id);
    assert_eq!(session.manifest().project_id, record.project_id);
    assert_eq!(
        session.current_project_revision().unwrap(),
        crate::ProjectRevision::new(1)
    );
    assert_eq!(
        session.current_project_revision().unwrap(),
        crate::ProjectRevision::new(original_published_revision)
    );
    assert_eq!(
        fs::read(root.join(crate::publication::PROJECT_HEAD_PATH)).unwrap(),
        before_head
    );
    let mut after_objects = std::collections::BTreeMap::new();
    walk(&objects, &objects, &mut after_objects);
    assert_eq!(after_objects, before_objects);
}

#[test]
fn existing_final_workspace_is_not_modified() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join("Existing.cell");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("owner.txt"), b"keep").unwrap();
    let provider = DesktopProjectStoreProvider::with_user_state_root(
        temporary.path().join("user-state"),
    );

    let error = match pollster::block_on(provider.create_project(create_request(&root))) {
        Ok(_) => panic!("an existing destination must be rejected"),
        Err(error) => error,
    };
    assert_eq!(error.code(), ProjectStoreErrorCode::AlreadyExists);
    assert_eq!(fs::read(root.join("owner.txt")).unwrap(), b"keep");
}

#[test]
fn concurrent_project_creation_has_one_winner_and_never_overwrites() {
    const CREATORS: usize = 2;
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join("Atomic.cell");
    let provider = Arc::new(DesktopProjectStoreProvider::with_user_state_root(
        temporary.path().join("user-state"),
    ));
    let barrier = Arc::new(Barrier::new(CREATORS));
    let creators = (0..CREATORS)
        .map(|_| {
            let provider = Arc::clone(&provider);
            let barrier = Arc::clone(&barrier);
            let request = create_request(&root);
            std::thread::spawn(move || {
                barrier.wait();
                pollster::block_on(provider.create_project(request))
            })
        })
        .collect::<Vec<_>>();
    let results = creators
        .into_iter()
        .map(|creator| creator.join().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
    assert_eq!(results.iter().filter(|result| result.is_err()).count(), 1);
    drop(results);
    drop(provider);
    assert!(ProjectWorkspace::open(root).is_ok());
}
