use std::sync::atomic::{AtomicI64, Ordering};

use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{
    ProjectCommitError, ProjectCommitPhase, ProjectCommitPlan, ProjectResourceState,
    ProjectRevision, ProjectStaging,
};
#[cfg(not(target_arch = "wasm32"))]
use cell_storage::DesktopFsStorage;
use cell_storage::{
    ByteRange, MemoryStorage, OperationContext, Storage, StorageCapabilities, StorageError,
    StorageMetadata, StorageScheme, VirtualPath,
};
use db::{ProjectId, ResourceCatalog};

fn path(value: &str) -> VirtualPath {
    value.parse().unwrap()
}

fn fixture_plan() -> ProjectCommitPlan {
    ProjectCommitPlan::new(7, 8)
        .write(path("project://.cell/catalog.json"), b"new-catalog")
        .write(path("project://Content/UI/Main.eui.xml"), b"new-ui")
        .remove(path("project://Content/UI/Legacy.eui.xml"))
}

fn seed(storage: &impl Storage) {
    let context = OperationContext::default();
    storage
        .write_atomic(
            &path("project://.cell/catalog.json"),
            b"old-catalog",
            &context,
        )
        .unwrap();
    storage
        .write_atomic(
            &path("project://Content/UI/Main.eui.xml"),
            b"old-ui",
            &context,
        )
        .unwrap();
    storage
        .write_atomic(
            &path("project://Content/UI/Legacy.eui.xml"),
            b"legacy-ui",
            &context,
        )
        .unwrap();
}

#[test]
fn atomic_backend_commits_catalog_and_content_together_and_keeps_tombstones_for_undo() {
    pollster::block_on(async {
        let storage = MemoryStorage::default();
        seed(&storage);
        let mut staging = ProjectStaging::new(storage, SequenceIdGenerator::new(1_000));
        let prepared = staging.prepare(fixture_plan()).await.unwrap();
        staging.publish(prepared).await.unwrap();
        assert_eq!(
            staging.phase(prepared.id).await.unwrap(),
            ProjectCommitPhase::Applied
        );
        assert_values(staging.storage(), b"new-catalog", b"new-ui", None);

        staging.revert(prepared.id).await.unwrap();
        assert_eq!(
            staging.phase(prepared.id).await.unwrap(),
            ProjectCommitPhase::Reverted
        );
        assert_values(
            staging.storage(),
            b"old-catalog",
            b"old-ui",
            Some(b"legacy-ui"),
        );

        staging.reapply(prepared.id).await.unwrap();
        assert_values(staging.storage(), b"new-catalog", b"new-ui", None);
    });
}

#[test]
fn memory_atomic_batch_failure_exposes_only_old_state_then_recovers_to_new_state() {
    pollster::block_on(async {
        let storage = MemoryStorage::default();
        seed(&storage);
        let mut staging = ProjectStaging::new(storage, SequenceIdGenerator::new(2_000));
        let prepared = staging.prepare(fixture_plan()).await.unwrap();
        staging.storage().inject_next_write_failure();

        assert!(matches!(
            staging.publish(prepared).await,
            Err(ProjectCommitError::PublishIncomplete { .. })
        ));
        assert_values(
            staging.storage(),
            b"old-catalog",
            b"old-ui",
            Some(b"legacy-ui"),
        );
        assert_eq!(
            staging.phase(prepared.id).await.unwrap(),
            ProjectCommitPhase::Prepared
        );

        let report = staging.recover().await.unwrap();
        assert_eq!(report.applied, vec![prepared.id]);
        assert_values(staging.storage(), b"new-catalog", b"new-ui", None);
    });
}

#[test]
fn journal_backend_recovers_every_injected_publication_write() {
    pollster::block_on(async {
        for failure_index in 0..=14 {
            let storage = JournalMemoryStorage::default();
            seed(&storage);
            let mut staging =
                ProjectStaging::new(storage, SequenceIdGenerator::new(10_000 + failure_index));
            staging.storage().fail_after(failure_index as i64);
            let prepared = staging.prepare(fixture_plan()).await;
            match prepared {
                Err(_) => {
                    staging.storage().disarm();
                    assert_values(
                        staging.storage(),
                        b"old-catalog",
                        b"old-ui",
                        Some(b"legacy-ui"),
                    );
                    staging.recover().await.unwrap();
                    assert_values(
                        staging.storage(),
                        b"old-catalog",
                        b"old-ui",
                        Some(b"legacy-ui"),
                    );
                }
                Ok(prepared) => {
                    let publish = staging.publish(prepared).await;
                    staging.storage().disarm();
                    if publish.is_err() {
                        let report = staging.recover().await.unwrap();
                        assert!(
                            report.applied.contains(&prepared.id)
                                || report.unchanged.contains(&prepared.id)
                        );
                    }
                    assert_values(staging.storage(), b"new-catalog", b"new-ui", None);
                }
            }
        }
    });
}

#[test]
fn corrupt_stage_is_reported_as_recovery_required_without_partial_publish() {
    pollster::block_on(async {
        let storage = MemoryStorage::default();
        seed(&storage);
        let mut staging = ProjectStaging::new(storage, SequenceIdGenerator::new(30_000));
        let prepared = staging.prepare(fixture_plan()).await.unwrap();
        let corrupt = path(&format!(
            "project://.cell/journal/commits/{}/after/00000000.bin",
            prepared.id.as_raw()
        ));
        staging
            .storage()
            .write_atomic(&corrupt, b"corrupt", &OperationContext::default())
            .unwrap();

        assert!(matches!(
            staging.publish(prepared).await,
            Err(ProjectCommitError::CorruptStage { .. })
        ));
        assert!(matches!(
            staging.recover().await,
            Err(ProjectCommitError::RecoveryRequired { .. })
        ));
        assert_values(
            staging.storage(),
            b"old-catalog",
            b"old-ui",
            Some(b"legacy-ui"),
        );
    });
}

#[test]
#[cfg(not(target_arch = "wasm32"))]
fn desktop_root_mount_persists_catalog_and_content_for_reopen() {
    pollster::block_on(async {
        let directory = tempfile::tempdir().unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(StorageScheme::Project, directory.path())
            .build()
            .unwrap();
        seed(&storage);
        let mut staging = ProjectStaging::new(storage, SequenceIdGenerator::new(40_000));
        let prepared = staging.prepare(fixture_plan()).await.unwrap();
        staging.publish(prepared).await.unwrap();
        drop(staging);

        let reopened = DesktopFsStorage::builder()
            .mount(StorageScheme::Project, directory.path())
            .build()
            .unwrap();
        assert_values(&reopened, b"new-catalog", b"new-ui", None);
    });
}

#[test]
fn invalid_generation_duplicate_target_and_journal_self_edit_are_rejected() {
    pollster::block_on(async {
        let storage = MemoryStorage::default();
        let mut staging = ProjectStaging::new(storage, SequenceIdGenerator::new(50_000));
        let target = path("project://Content/a.bin");
        let duplicate = ProjectCommitPlan::new(2, 3)
            .write(target.clone(), b"a")
            .remove(target);
        assert!(matches!(
            staging.prepare(duplicate).await,
            Err(ProjectCommitError::InvalidPlan(_))
        ));
        assert!(matches!(
            staging
                .prepare(ProjectCommitPlan::new(3, 3).write(path("project://Content/a.bin"), b"a"))
                .await,
            Err(ProjectCommitError::InvalidPlan(_))
        ));
        assert!(matches!(
            staging
                .prepare(
                    ProjectCommitPlan::new(3, 4)
                        .write(path("project://.cell/journal/commits/self"), b"a")
                )
                .await,
            Err(ProjectCommitError::InvalidPlan(_))
        ));
    });
}

#[test]
fn resource_state_plan_publishes_session_catalog_and_source_in_one_commit() {
    pollster::block_on(async {
        let mut ids = SequenceIdGenerator::new(60_000);
        let project = ids.generate::<ProjectId>();
        let state =
            ProjectResourceState::new(ResourceCatalog::new(project, "Unified"), Default::default())
                .unwrap();
        let plan = ProjectCommitPlan::for_resource_state(
            ProjectRevision::INITIAL,
            ProjectRevision::new(1),
            &state,
        )
        .unwrap()
        .write(path("project://Content/Documents/Readme.md"), b"hello");
        let storage = MemoryStorage::default();
        let mut staging = ProjectStaging::new(storage, SequenceIdGenerator::new(61_000));
        let prepared = staging.prepare(plan).await.unwrap();
        staging.publish(prepared).await.unwrap();

        let context = OperationContext::default();
        let catalog: ResourceCatalog = serde_json::from_slice(
            &staging
                .storage()
                .read(&path("project://.cell/catalog.json"), &context)
                .unwrap(),
        )
        .unwrap();
        assert_eq!(catalog.project_id, project);
        assert_eq!(
            staging
                .storage()
                .read(&path("project://Content/Documents/Readme.md"), &context)
                .unwrap(),
            b"hello"
        );
        assert!(
            staging
                .storage()
                .metadata(&path("project://.cell/session/resource-state.json"))
                .is_ok()
        );
    });
}

fn assert_values(storage: &impl Storage, catalog: &[u8], main: &[u8], legacy: Option<&[u8]>) {
    let context = OperationContext::default();
    assert_eq!(
        storage
            .read(&path("project://.cell/catalog.json"), &context)
            .unwrap(),
        catalog
    );
    assert_eq!(
        storage
            .read(&path("project://Content/UI/Main.eui.xml"), &context)
            .unwrap(),
        main
    );
    match legacy {
        Some(expected) => assert_eq!(
            storage
                .read(&path("project://Content/UI/Legacy.eui.xml"), &context)
                .unwrap(),
            expected
        ),
        None => assert!(matches!(
            storage.read(&path("project://Content/UI/Legacy.eui.xml"), &context),
            Err(StorageError::NotFound(_))
        )),
    }
}

#[derive(Default)]
struct JournalMemoryStorage {
    inner: MemoryStorage,
    fail_after: AtomicI64,
}

impl JournalMemoryStorage {
    fn fail_after(&self, operations: i64) {
        self.fail_after.store(operations + 1, Ordering::Release);
    }

    fn disarm(&self) {
        self.fail_after.store(0, Ordering::Release);
    }

    fn gate(&self, operation: &'static str) -> Result<(), StorageError> {
        let current = self.fail_after.load(Ordering::Acquire);
        if current == 0 {
            return Ok(());
        }
        if current == 1 {
            self.fail_after.store(0, Ordering::Release);
            return Err(StorageError::InjectedFailure(operation));
        }
        self.fail_after.fetch_sub(1, Ordering::AcqRel);
        Ok(())
    }
}

impl Storage for JournalMemoryStorage {
    fn capabilities(&self, scheme: StorageScheme) -> Result<StorageCapabilities, StorageError> {
        let mut capabilities = self.inner.capabilities(scheme)?;
        capabilities.atomic_batch = false;
        Ok(capabilities)
    }

    fn read(
        &self,
        path: &VirtualPath,
        context: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        self.inner.read(path, context)
    }

    fn read_range(
        &self,
        path: &VirtualPath,
        range: ByteRange,
        context: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        self.inner.read_range(path, range, context)
    }

    fn write_atomic(
        &self,
        path: &VirtualPath,
        bytes: &[u8],
        context: &OperationContext,
    ) -> Result<(), StorageError> {
        self.gate("journal write")?;
        self.inner.write_atomic(path, bytes, context)
    }

    fn metadata(&self, path: &VirtualPath) -> Result<StorageMetadata, StorageError> {
        self.inner.metadata(path)
    }

    fn list(&self, directory: &VirtualPath) -> Result<Vec<StorageMetadata>, StorageError> {
        self.inner.list(directory)
    }

    fn copy(
        &self,
        source: &VirtualPath,
        destination: &VirtualPath,
        context: &OperationContext,
    ) -> Result<(), StorageError> {
        self.gate("journal copy")?;
        self.inner.copy(source, destination, context)
    }

    fn move_path(
        &self,
        source: &VirtualPath,
        destination: &VirtualPath,
        context: &OperationContext,
    ) -> Result<(), StorageError> {
        self.gate("journal move")?;
        self.inner.move_path(source, destination, context)
    }

    fn remove(&self, path: &VirtualPath) -> Result<(), StorageError> {
        self.gate("journal remove")?;
        self.inner.remove(path)
    }

    fn flush(&self, scheme: StorageScheme) -> Result<(), StorageError> {
        self.gate("journal flush")?;
        self.inner.flush(scheme)
    }
}
