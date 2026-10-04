#![cfg(not(target_arch = "wasm32"))]
#[path = "current_project_fixture.rs"]
mod current_project_fixture;

use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, ScopePath, SubjectSelector};
use cell_project::*;
use cell_storage::*;
use db::{AssetPath, HistoryLimits, ResourceCatalog};
use std::sync::atomic::{AtomicBool, Ordering};

struct FaultStorage {
    inner: MemoryStorage,
    fail_batch: AtomicBool,
}
impl Default for FaultStorage {
    fn default() -> Self {
        Self {
            inner: MemoryStorage::default(),
            fail_batch: AtomicBool::new(false),
        }
    }
}
impl Storage for FaultStorage {
    fn capabilities(&self, s: StorageScheme) -> Result<StorageCapabilities, StorageError> {
        self.inner.capabilities(s)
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
        self.inner.write_atomic(p, b, c)
    }
    fn apply_batch_atomic(
        &self,
        m: &[StorageMutation],
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        if self.fail_batch.swap(false, Ordering::SeqCst) {
            return Err(StorageError::InjectedFailure("audit checkpoint batch"));
        }
        self.inner.apply_batch_atomic(m, c)
    }
    fn metadata(&self, p: &VirtualPath) -> Result<StorageMetadata, StorageError> {
        self.inner.metadata(p)
    }
    fn list(&self, p: &VirtualPath) -> Result<Vec<StorageMetadata>, StorageError> {
        self.inner.list(p)
    }
    fn copy(
        &self,
        s: &VirtualPath,
        d: &VirtualPath,
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.inner.copy(s, d, c)
    }
    fn move_path(
        &self,
        s: &VirtualPath,
        d: &VirtualPath,
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.inner.move_path(s, d, c)
    }
    fn remove(&self, p: &VirtualPath) -> Result<(), StorageError> {
        self.inner.remove(p)
    }
    fn flush(&self, s: StorageScheme) -> Result<(), StorageError> {
        self.inner.flush(s)
    }
}
async fn resource_fixture() -> (
    ProjectResourceSession<FaultStorage, SequenceIdGenerator>,
    PrincipalContext,
    SequenceIdGenerator,
) {
    let mut ids = SequenceIdGenerator::new(10000);
    let project = ids.generate();
    let principal = PrincipalContext::new(ids.generate());
    let mut catalog = ResourceCatalog::new(project, "Audit");
    let scope: ScopePath = format!("project/{project}").parse().unwrap();
    for cap in [
        "project.checkpoint",
        "project.resource.create",
        "project.resource.import",
        "project.resource.rename",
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
    let session = ProjectResourceSession::create(
        FaultStorage::default(),
        ProjectResourceState::new(catalog, Default::default()).unwrap(),
        ProjectAccessMode::Writable,
        SequenceIdGenerator::new(100000),
        HistoryLimits::default(),
    )
    .await
    .unwrap();
    (session, principal, ids)
}
fn request(
    session: &ProjectResourceSession<FaultStorage, SequenceIdGenerator>,
    principal: &PrincipalContext,
    ids: &mut SequenceIdGenerator,
    command: ProjectCommand,
) -> ProjectCommandRequest {
    ProjectCommandRequest {
        command_id: ids.generate(),
        expected_revision: session.revision(),
        principal: principal.clone(),
        label: "audit".into(),
        merge_key: None,
        dry_run: false,
        command,
    }
}
#[test]
fn failed_checkpoint_blocks_writes_until_recovery() {
    pollster::block_on(async {
        let (mut session, principal, mut ids) = resource_fixture().await;
        let project = session.state().catalog.project_id;
        session.storage().fail_batch.store(true, Ordering::SeqCst);
        let req = request(
            &session,
            &principal,
            &mut ids,
            ProjectCommand::CreateCheckpoint {
                message: "fails in publish".into(),
            },
        );
        let result = session.execute(&req).await;
        assert_ne!(result.status, ProjectCommandStatus::Applied);
        assert!(session.recovery_required());
        let req = request(
            &session,
            &principal,
            &mut ids,
            ProjectCommand::CreateFolder {
                parent: ProjectEntryRef::Project { id: project },
                name: "MustSurvive".into(),
            },
        );
        assert_ne!(
            session.execute(&req).await.status,
            ProjectCommandStatus::Applied
        );
        assert!(
            !session
                .state()
                .folders
                .contains(&AssetPath::new("MustSurvive").unwrap())
        );
        let reopened = ProjectResourceSession::open(
            session.into_storage(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(300000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        println!(
            "CHECKPOINT RECOVERY: successfully created folder retained = {}",
            reopened
                .state()
                .folders
                .contains(&AssetPath::new("MustSurvive").unwrap())
        );
        assert!(
            !reopened
                .state()
                .folders
                .contains(&AssetPath::new("MustSurvive").unwrap())
        );
    });
}

#[cfg(not(target_arch = "wasm32"))]
mod desktop {
    use super::*;
    use db::{AssetId, ProjectManifest, ProjectWorkspace, ResourceRepository};
    fn desktop_fixture() -> (tempfile::TempDir, std::path::PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Audit.cell");
        let mut ids = SequenceIdGenerator::default();
        let workspace =
            ProjectWorkspace::create(&root, ProjectManifest::new(ids.generate(), "Audit")).unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(
                StorageScheme::Project,
                workspace.layout().resource_storage_root(),
            )
            .build()
            .unwrap();
        pollster::block_on(ResourceRepository::create(
            storage,
            SequenceIdGenerator::default(),
            "Audit",
        ))
        .unwrap();
        crate::current_project_fixture::initialize(&root);
        (tmp, root)
    }
    fn imported(root: &std::path::Path) -> (DesktopProjectSession, AssetId) {
        let session = pollster::block_on(DesktopProjectSession::open(
            root,
            ProjectAccessMode::Writable,
        ))
        .unwrap();
        let result = session
            .execute_command(
                ProjectCommand::ImportFiles {
                    destination: ProjectEntryRef::Project {
                        id: session.manifest().project_id,
                    },
                    files: vec![ProjectImportFile {
                        name: "source.txt".into(),
                        bytes: b"original".to_vec(),
                    }],
                },
                "import",
            )
            .unwrap();
        assert_eq!(result.status, ProjectCommandStatus::Applied);
        let asset = session
            .current_catalog()
            .asset_by_path(&AssetPath::new("source.txt").unwrap())
            .unwrap()
            .id;
        (session, asset)
    }

    #[test]
    fn saved_copy_delete_checkpoint_undo_redo_and_reopen_preserve_history() {
        let (_tmp, root) = desktop_fixture();
        let (session, asset) = imported(&root);
        let original = session.current_catalog().assets[&asset]
            .current_revision
            .unwrap();
        let execute = |command| {
            let result = session.execute_command(command, "lifecycle").unwrap();
            assert_eq!(
                result.status,
                ProjectCommandStatus::Applied,
                "{:?}",
                result.diagnostics
            );
        };
        execute(ProjectCommand::DuplicateAssets {
            assets: vec![asset],
            destination: ProjectEntryRef::Project {
                id: session.manifest().project_id,
            },
        });
        let catalog = session.current_catalog();
        let copy = catalog
            .asset_by_path(&AssetPath::new("source Copy.txt").unwrap())
            .unwrap();
        let copy_id = copy.id;
        let copy_revision = copy.current_revision.unwrap();
        assert_ne!(copy_revision, original);
        assert_eq!(catalog.revisions[&copy_revision].asset_id, copy_id);
        assert_eq!(
            std::fs::read(root.join("Content/source Copy.txt")).unwrap(),
            b"original"
        );
        execute(ProjectCommand::CreateCheckpoint {
            message: "before delete".into(),
        });
        execute(ProjectCommand::DeleteEntries {
            targets: vec![ProjectEntryRef::Asset { id: asset }],
        });
        assert!(!root.join("Content/source.txt").exists());
        let catalog = session.current_catalog();
        assert!(catalog.retired_assets.contains_key(&asset));
        assert_eq!(catalog.revisions[&original].asset_id, asset);
        assert!(
            catalog
                .checkpoints
                .values()
                .any(|checkpoint| checkpoint.revisions.get(&asset) == Some(&original))
        );
        execute(ProjectCommand::Undo);
        assert_eq!(
            std::fs::read(root.join("Content/source.txt")).unwrap(),
            b"original"
        );
        execute(ProjectCommand::Redo);
        assert!(
            session
                .current_catalog()
                .retired_assets
                .contains_key(&asset)
        );
        drop(session);
        let reopened = pollster::block_on(DesktopProjectSession::open(
            &root,
            ProjectAccessMode::Writable,
        ))
        .unwrap();
        let catalog = reopened.current_catalog();
        db::validate_catalog(&catalog).unwrap();
        assert!(catalog.retired_assets.contains_key(&asset));
        assert!(catalog.assets.contains_key(&copy_id));
        let restore = reopened
            .execute_command(
                ProjectCommand::RestoreEntries {
                    targets: vec![ProjectEntryRef::Asset { id: asset }],
                },
                "restore",
            )
            .unwrap();
        assert_eq!(
            restore.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            restore.diagnostics
        );
        assert_eq!(
            std::fs::read(root.join("Content/source.txt")).unwrap(),
            b"original"
        );
    }
    #[test]
    fn external_reload_imports_new_revision_before_rename_and_reopen() {
        let (_tmp, root) = desktop_fixture();
        let (session, asset) = imported(&root);
        let previous = session.current_catalog().assets[&asset].current_revision;
        drop(session);
        // Changes made while the project is closed must also be detected on open.
        std::fs::write(root.join("Content/source.txt"), b"edited outside longer").unwrap();
        let session = pollster::block_on(DesktopProjectSession::open(
            &root,
            ProjectAccessMode::Writable,
        ))
        .unwrap();
        assert_ne!(
            session.poll_external_changes().unwrap(),
            ProjectExternalChangeState::Unchanged
        );
        session.reload_external_changes().unwrap();
        assert_eq!(
            session.poll_external_changes().unwrap(),
            ProjectExternalChangeState::Unchanged
        );
        assert_ne!(
            session.current_catalog().assets[&asset].current_revision,
            previous
        );
        let result = session
            .execute_command(
                ProjectCommand::RenameEntry {
                    target: ProjectEntryRef::Asset { id: asset },
                    name: "renamed.txt".into(),
                },
                "rename received content",
            )
            .unwrap();
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        assert_eq!(
            std::fs::read(root.join("Content/renamed.txt")).unwrap(),
            b"edited outside longer"
        );
        drop(session);
        let reopened = pollster::block_on(DesktopProjectSession::open(
            &root,
            ProjectAccessMode::Writable,
        ))
        .unwrap();
        assert_eq!(
            reopened.current_catalog().assets[&asset].path.as_str(),
            "renamed.txt"
        );
        assert_eq!(
            reopened.poll_external_changes().unwrap(),
            ProjectExternalChangeState::Unchanged
        );
    }

    #[test]
    fn unknown_external_file_requires_plan_and_metadata_tampering_stays_pending() {
        let (_tmp, root) = desktop_fixture();
        let (session, _) = imported(&root);
        std::fs::write(root.join("Content/new.txt"), b"new external file").unwrap();
        assert!(session.reload_external_changes().is_err());
        let plan = session.prepare_external_changes().unwrap();
        assert_eq!(plan.entries()[0].kind, ExternalChangeKind::Added);
        let result = session
            .apply_external_changes(
                plan,
                &std::collections::BTreeMap::from([(
                    "Content/new.txt".into(),
                    ExternalChangeResolution::AcceptExternal,
                )]),
            )
            .unwrap();
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        assert_eq!(
            session.poll_external_changes().unwrap(),
            ProjectExternalChangeState::Unchanged
        );
        std::fs::write(root.join(".cell/catalog.json"), b"tampered barrier").unwrap();
        assert!(session.reload_external_changes().is_err());
        assert_ne!(
            session.poll_external_changes().unwrap(),
            ProjectExternalChangeState::Unchanged
        );
    }
}
