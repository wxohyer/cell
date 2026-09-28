#![cfg(not(target_arch = "wasm32"))]
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::*;
use cell_storage::{DesktopFsStorage, OperationContext, StorageScheme};
use db::{AssetId, AssetKind, AssetPath, ProjectManifest, ProjectWorkspace, ResourceRepository};
use std::sync::Arc;

struct Adapter;
impl ProjectDomainAdapter for Adapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        "test.migration_port".parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Binary
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(b"v1 body".to_vec())
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        if bytes.starts_with(b"v1 ") || bytes.starts_with(b"v2 ") {
            Ok(())
        } else {
            Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "invalid test body",
            ))
        }
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        unreachable!()
    }
    fn minimum_document_epoch(&self, bytes: &[u8]) -> Result<u32, ProjectCommandError> {
        self.validate_document(bytes)?;
        Ok(if bytes.starts_with(b"v2 ") { 8 } else { 2 })
    }
    fn migrate_document(
        &self,
        _: AssetId,
        bytes: &[u8],
    ) -> Result<Option<ProjectDomainMigration>, ProjectCommandError> {
        self.validate_document(bytes)?;
        if bytes.starts_with(b"v2 ") {
            return Ok(None);
        }
        let mut bytes = bytes.to_vec();
        bytes[1] = b'2';
        Ok(Some(ProjectDomainMigration {
            from_schema: 1,
            to_schema: 2,
            bytes,
            identity_map: Default::default(),
        }))
    }
}
struct CurrentAdapter;
impl ProjectDomainAdapter for CurrentAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        Adapter.domain()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        Adapter.supports(kind)
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(b"v2 body".to_vec())
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        Adapter.validate_document(bytes)
    }
    fn minimum_document_epoch(&self, bytes: &[u8]) -> Result<u32, ProjectCommandError> {
        Adapter.minimum_document_epoch(bytes)
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        unreachable!()
    }
}
async fn create(root: &std::path::Path, seed: u128) -> (DesktopProjectSession, [AssetId; 2]) {
    create_with_adapter(root, seed, Arc::new(Adapter)).await
}
async fn create_with_adapter(
    root: &std::path::Path,
    seed: u128,
    adapter: Arc<dyn ProjectDomainAdapter>,
) -> (DesktopProjectSession, [AssetId; 2]) {
    let mut ids = SequenceIdGenerator::new(seed);
    let project = ids.generate();
    let workspace =
        ProjectWorkspace::create(root, ProjectManifest::new(project, "Migration port")).unwrap();
    let storage = DesktopFsStorage::builder()
        .mount(
            StorageScheme::Project,
            workspace.layout().resource_storage_root(),
        )
        .build()
        .unwrap();
    let mut repo =
        ResourceRepository::create(storage, SequenceIdGenerator::new(seed), "Migration port")
            .await
            .unwrap();
    let mut assets = Vec::new();
    for name in ["target.bin", "unselected.bin"] {
        assets.push(
            repo.create_asset(AssetKind::Binary, AssetPath::new(name).unwrap(), name)
                .await
                .unwrap(),
        );
    }
    drop(repo);
    let session = DesktopProjectSession::open(root, ProjectAccessMode::Writable)
        .await
        .unwrap();
    session.register_domain_adapter(adapter).unwrap();
    (session, assets.try_into().unwrap())
}
async fn prepare(
    session: &DesktopProjectSession,
    asset: AssetId,
) -> ProjectPreparedDomainMigration {
    ProjectSessionCommandPort::prepare_domain_migration(
        session,
        vec![asset],
        "迁移测试".into(),
        session.revision(),
    )
    .await
    .unwrap()
}
fn folder(session: &DesktopProjectSession, name: &str) {
    assert_eq!(
        session
            .execute_command(
                ProjectCommand::CreateFolder {
                    parent: ProjectEntryRef::Project {
                        id: session.manifest().project_id
                    },
                    name: name.into()
                },
                name
            )
            .unwrap()
            .status,
        ProjectCommandStatus::Applied
    );
}

#[test]
fn migration_port_reviews_without_writing_and_preserves_backup_save_reopen() {
    pollster::block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("source.cell");
        let (session, assets) = create(&root, 9_900_000).await;
        folder(&session, "History");
        let revision = session.revision();
        let plan = prepare(&session, assets[0]).await;
        assert_eq!(session.revision(), revision);
        assert!(session.history_state().can_undo);
        assert!(!root.join(".cell/domain-migrations/active.json").exists());
        let preview = plan.preview().clone();
        assert_eq!(preview.project, session.manifest().project_id);
        assert_eq!(preview.expected_revision, revision);
        assert_eq!(preview.target_epoch, 8);
        assert!(preview.needs_migration);
        assert!(preview.history_backup_bytes > 0);
        assert!(preview.estimated_size_bytes >= preview.history_backup_bytes);
        assert_eq!(preview.entries.len(), 1);
        assert_eq!(preview.entries[0].image, "initial");
        let requirements = plan.authorization_requirements().unwrap();
        for capability in [
            "project.migrate",
            "project.checkpoint",
            "project.domain.edit",
            "project.domain.commit",
            "asset.view",
        ] {
            assert!(
                requirements
                    .iter()
                    .any(|r| r.capability.as_str() == capability)
            );
        }
        assert!(requirements.iter().any(|r| r.scope
            == db::asset_scope(&session.current_catalog(), assets[1]).unwrap()
            && r.capability.as_str() == "asset.view"));
        let result = ProjectSessionCommandPort::apply_domain_migration(&session, plan)
            .await
            .unwrap();
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        assert_eq!(result.command_id, preview.command_id);
        assert_eq!(result.revision.value(), revision.value() + 2);
        assert!(!session.history_state().can_undo);
        assert!(
            session
                .current_catalog()
                .checkpoints
                .contains_key(&preview.checkpoint)
        );
        let request = ProjectAuthorDocumentRequest {
            project: preview.project,
            asset: assets[0],
            expected_project_revision: result.revision,
            max_bytes: 1024,
        };
        let author = session
            .read_author_document(request, OperationContext::default())
            .await
            .unwrap();
        assert_eq!(author.document.bytes.as_ref(), b"v2 body");
        assert!(author.document.dirty);
        assert_eq!(
            session
                .execute_command(
                    ProjectCommand::CommitWorkingCopy {
                        asset: assets[0],
                        message: "保存迁移文档".into()
                    },
                    "Save"
                )
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        drop(session);
        let reopened = DesktopProjectSession::open(&root, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        reopened.register_domain_adapter(Arc::new(Adapter)).unwrap();
        let author = reopened
            .read_author_document(
                ProjectAuthorDocumentRequest {
                    project: preview.project,
                    asset: assets[0],
                    expected_project_revision: reopened.revision(),
                    max_bytes: 1024,
                },
                OperationContext::default(),
            )
            .await
            .unwrap();
        assert_eq!(author.document.bytes.as_ref(), b"v2 body");
        assert!(!author.document.dirty);
    });
}

#[test]
fn migration_port_rejects_stale_revision_other_session_and_policy_generation() {
    pollster::block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("source.cell");
        let (session, assets) = create(&root, 10_000_000).await;
        let stale = ProjectSessionCommandPort::prepare_domain_migration(
            &session,
            vec![assets[0]],
            "迁移".into(),
            ProjectRevision::new(u64::MAX),
        )
        .await;
        assert!(matches!(stale,Err(e) if e.code()==ProjectSessionErrorCode::RevisionConflict));
        let plan = prepare(&session, assets[0]).await;
        folder(&session, "Changed");
        assert_eq!(
            ProjectSessionCommandPort::apply_domain_migration(&session, plan)
                .await
                .unwrap()
                .status,
            ProjectCommandStatus::Conflict
        );
        let plan = prepare(&session, assets[0]).await;
        session
            .register_entrypoint_policy(ProjectEntrypointPolicy {
                role: "test".into(),
                allowed_kinds: vec![AssetKind::Binary],
            })
            .unwrap();
        assert_eq!(
            ProjectSessionCommandPort::apply_domain_migration(&session, plan)
                .await
                .unwrap()
                .status,
            ProjectCommandStatus::Conflict
        );
        let plan = prepare(&session, assets[0]).await;
        let unchanged_revision = session.revision();
        let unchanged_catalog = session.current_catalog();
        session.configure_domain_adapter(Arc::new(Adapter)).unwrap();
        assert_eq!(session.revision(), unchanged_revision);
        assert_eq!(session.current_catalog(), unchanged_catalog);
        assert_eq!(
            ProjectSessionCommandPort::apply_domain_migration(&session, plan)
                .await
                .unwrap()
                .status,
            ProjectCommandStatus::Conflict
        );
        let plan = prepare(&session, assets[0]).await;
        let (other, _) = create(&dir.path().join("other.cell"), 10_100_000).await;
        assert!(
            matches!(ProjectSessionCommandPort::apply_domain_migration(&other,plan).await,Err(e) if e.code()==ProjectSessionErrorCode::InvalidTarget)
        );
        let plan = prepare(&session, assets[0]).await;
        drop(session);
        let reopened = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        reopened.register_domain_adapter(Arc::new(Adapter)).unwrap();
        assert!(
            matches!(ProjectSessionCommandPort::apply_domain_migration(&reopened,plan).await,Err(e) if e.code()==ProjectSessionErrorCode::InvalidTarget)
        );
        let readonly = DesktopProjectSession::open(&root, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        assert!(
            matches!(ProjectSessionCommandPort::prepare_domain_migration(&readonly,vec![assets[0]],"迁移".into(),readonly.revision()).await,Err(e) if e.code()==ProjectSessionErrorCode::ReadOnly)
        );
    });
}

#[test]
fn initial_current_document_requires_epoch_before_metadata_creation() {
    pollster::block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("current.cell");
        let (session, assets) =
            create_with_adapter(&root, 10_200_000, Arc::new(CurrentAdapter)).await;
        let before = session.current_catalog();
        let command = ProjectCommand::CreateAsset {
            parent: ProjectEntryRef::Project {
                id: session.manifest().project_id,
            },
            name: "new.bin".into(),
            kind: AssetKind::Binary,
        };
        let rejected = session.execute_command(command.clone(), "创建").unwrap();
        assert_eq!(rejected.status, ProjectCommandStatus::Unsupported);
        assert!(
            rejected
                .diagnostics
                .iter()
                .any(|d| d.code == ProjectErrorCode::Unsupported)
        );
        assert_eq!(session.current_catalog(), before);
        let prepared = prepare(&session, assets[0]).await;
        assert!(prepared.preview().entries.is_empty());
        assert_eq!(prepared.preview().target_epoch, 8);
        assert!(prepared.preview().needs_migration);
        assert_eq!(
            ProjectSessionCommandPort::apply_domain_migration(&session, prepared)
                .await
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(
            session.execute_command(command, "创建").unwrap().status,
            ProjectCommandStatus::Applied
        );
    });
}
