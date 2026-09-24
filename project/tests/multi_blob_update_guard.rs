#![cfg(not(target_arch = "wasm32"))]

use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_project::{
    ExternalChangeResolution, ProjectAccessMode, ProjectCommand, ProjectCommandError,
    ProjectCommandRequest, ProjectCommandResult, ProjectCommandStatus, ProjectDomainAdapter,
    ProjectDomainApplyResult, ProjectDomainMigration, ProjectErrorCode, ProjectResourceSession,
    ProjectResourceState,
};
use cell_storage::{MemoryStorage, OperationContext, Storage, VirtualPath};
use db::{AssetId, AssetKind, AssetPath, AssetRevisionId, BlobId, BlobReference, ResourceCatalog};
use std::{collections::BTreeMap, sync::Arc};

const CONTENT_PATH: &str = "project://Content/model.bin";
const HEAD_PATH: &str = "project://.cell/HEAD.json";
const BASELINE: &[u8] = b"descriptor version 1";
const EXTERNAL: &[u8] = b"external descriptor version 1";

struct DescriptorAdapter;

impl ProjectDomainAdapter for DescriptorAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        "test.multiblob".parse().unwrap()
    }

    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Binary
    }

    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(BASELINE.to_vec())
    }

    fn apply_action(
        &self,
        _: AssetId,
        bytes: &[u8],
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        let mut bytes = bytes.to_vec();
        bytes.extend_from_slice(b" edited");
        Ok(ProjectDomainApplyResult {
            bytes,
            diff: Default::default(),
            reverse_diff: Default::default(),
        })
    }

    fn validate_document(&self, _: &[u8]) -> Result<(), ProjectCommandError> {
        Ok(())
    }

    fn migrate_document(
        &self,
        _: AssetId,
        bytes: &[u8],
    ) -> Result<Option<ProjectDomainMigration>, ProjectCommandError> {
        Ok((bytes == BASELINE).then(|| ProjectDomainMigration {
            from_schema: 1,
            to_schema: 2,
            bytes: b"descriptor version 2".to_vec(),
            identity_map: BTreeMap::new(),
        }))
    }
}

type Session = ProjectResourceSession<MemoryStorage, SequenceIdGenerator>;

struct Fixture {
    session: Session,
    principal: PrincipalContext,
    ids: SequenceIdGenerator,
    asset: AssetId,
    baseline_revision: AssetRevisionId,
    blobs: Vec<BlobReference>,
}

fn path(value: &str) -> VirtualPath {
    value.parse().unwrap()
}

fn object_path(blob: BlobId) -> VirtualPath {
    let hex = blob.hex();
    path(&format!("project://.cell/objects/{}/{hex}", &hex[..2]))
}

fn read(session: &Session, value: &str) -> Vec<u8> {
    session
        .storage()
        .read(&path(value), &OperationContext::default())
        .unwrap()
}

fn assert_unsupported(result: &ProjectCommandResult) {
    assert_eq!(
        result.status,
        ProjectCommandStatus::Unsupported,
        "{result:?}"
    );
    assert!(
        result
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == ProjectErrorCode::Unsupported),
        "{result:?}"
    );
    assert!(result.diff.changes.is_empty(), "{result:?}");
}

impl Fixture {
    async fn new(multi_blob: bool) -> Self {
        Self::seeded(multi_blob, false).await
    }

    async fn seeded(multi_blob: bool, floating_dependent: bool) -> Self {
        let mut ids = SequenceIdGenerator::new(400_000);
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = ResourceCatalog::new(ids.generate(), "Multi-blob update guard");
        for capability in [
            "asset.view",
            "project.domain.edit",
            "project.domain.commit",
            "project.resource.reconcile",
            "project.resource.import",
            "project.migrate",
            "project.checkpoint",
        ] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    capability.parse().unwrap(),
                    db::project_scope(&catalog).unwrap(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        let asset = ids.generate();
        let baseline_revision = ids.generate();
        let storage = MemoryStorage::default();
        let mut images: Vec<(&str, &[u8])> = vec![("content", BASELINE)];
        if multi_blob {
            images.extend([
                ("geometry/0", b"immutable geometry".as_slice()),
                ("texture/0", b"immutable texture".as_slice()),
            ]);
        }
        let blobs: Vec<_> = images
            .into_iter()
            .map(|(role, bytes)| {
                let blob = BlobId::for_bytes(bytes);
                storage
                    .write_atomic(&object_path(blob), bytes, &OperationContext::default())
                    .unwrap();
                BlobReference {
                    role: role.into(),
                    blob,
                    len: bytes.len() as u64,
                }
            })
            .collect();
        storage
            .write_atomic(&path(CONTENT_PATH), BASELINE, &OperationContext::default())
            .unwrap();
        let now = chrono::Utc::now();
        catalog.assets.insert(
            asset,
            db::AssetRecord {
                id: asset,
                kind: AssetKind::Binary,
                path: AssetPath::new("model.bin").unwrap(),
                display_name: "Model".into(),
                tags: Default::default(),
                current_revision: Some(baseline_revision),
                created_at: now,
                updated_at: now,
            },
        );
        catalog.revisions.insert(
            baseline_revision,
            db::AssetRevision {
                id: baseline_revision,
                asset_id: asset,
                parent: None,
                author: principal.principal(),
                created_at: now,
                message: "saved multi-blob baseline".into(),
                blobs: blobs.clone(),
            },
        );
        if floating_dependent {
            let source = ids.generate();
            let source_revision = ids.generate();
            let bytes = b"dependent author document";
            let blob = BlobId::for_bytes(bytes);
            storage
                .write_atomic(&object_path(blob), bytes, &OperationContext::default())
                .unwrap();
            storage
                .write_atomic(
                    &path("project://Content/dependent.bin"),
                    bytes,
                    &OperationContext::default(),
                )
                .unwrap();
            catalog.assets.insert(
                source,
                db::AssetRecord {
                    id: source,
                    path: AssetPath::new("dependent.bin").unwrap(),
                    display_name: "Dependent".into(),
                    current_revision: Some(source_revision),
                    ..catalog.assets[&asset].clone()
                },
            );
            catalog.revisions.insert(
                source_revision,
                db::AssetRevision {
                    id: source_revision,
                    asset_id: source,
                    blobs: vec![BlobReference {
                        role: "content".into(),
                        blob,
                        len: bytes.len() as u64,
                    }],
                    ..catalog.revisions[&baseline_revision].clone()
                },
            );
            catalog.dependencies.push(db::DependencyEdge {
                source,
                target: asset,
                pinned_revision: None,
                role: "test.floating-input".into(),
            });
        }
        let mut session = ProjectResourceSession::create(
            storage,
            ProjectResourceState::new(catalog, BTreeMap::new()).unwrap(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(500_000),
            Default::default(),
        )
        .await
        .unwrap();
        session
            .register_domain_adapter(Arc::new(DescriptorAdapter))
            .unwrap();
        let fixture = Self {
            session,
            principal,
            ids,
            asset,
            baseline_revision,
            blobs,
        };
        fixture.assert_saved_roles();
        fixture
    }

    async fn command(&mut self, command: ProjectCommand) -> ProjectCommandResult {
        self.session
            .execute(&ProjectCommandRequest {
                command_id: self.ids.generate(),
                expected_revision: self.session.revision(),
                principal: self.principal.clone(),
                label: "multi-blob update regression".into(),
                merge_key: None,
                dry_run: false,
                command,
            })
            .await
    }

    async fn edit(&mut self) {
        let request = cell_semantics::SemanticActionRequest {
            request_id: self.ids.generate(),
            target: cell_semantics::SemanticRef::persistent(
                "test.multiblob".parse().unwrap(),
                self.asset.into_raw(),
            ),
            operation: "test.edit".parse().unwrap(),
            arguments: Default::default(),
            expected_revision: None,
            dry_run: false,
        };
        let result = self
            .command(ProjectCommand::ApplySemanticAction {
                asset: self.asset,
                request,
            })
            .await;
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        let draft = &self.session.state().working_copies[&self.asset];
        assert!(draft.dirty);
        assert_eq!(draft.bytes.as_slice(), b"descriptor version 1 edited");
    }

    fn assert_saved_roles(&self) {
        let catalog = &self.session.state().catalog;
        assert_eq!(
            catalog.assets[&self.asset].current_revision,
            Some(self.baseline_revision)
        );
        assert_eq!(catalog.revisions[&self.baseline_revision].blobs, self.blobs);
        for blob in &self.blobs {
            let bytes = self
                .session
                .storage()
                .read(&object_path(blob.blob), &OperationContext::default())
                .unwrap();
            assert_eq!(bytes.len() as u64, blob.len);
            assert_eq!(BlobId::for_bytes(&bytes), blob.blob);
        }
    }

    async fn assert_reopen_preserves(mut self, expected_content: &[u8]) {
        let state = self.session.state().clone();
        let revision = self.session.revision();
        let head = read(&self.session, HEAD_PATH);
        self.session = ProjectResourceSession::open(
            self.session.into_storage(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(600_000),
            Default::default(),
        )
        .await
        .unwrap();
        assert_eq!(self.session.state(), &state);
        assert_eq!(self.session.revision(), revision);
        assert_eq!(read(&self.session, HEAD_PATH), head);
        assert_eq!(read(&self.session, CONTENT_PATH), expected_content);
        assert!(!self.session.recovery_required());
        self.assert_saved_roles();
    }
}

#[test]
fn saving_edited_multi_blob_document_rejects_without_losing_roles_or_draft() {
    pollster::block_on(async {
        let mut f = Fixture::new(true).await;
        f.edit().await;
        let state = f.session.state().clone();
        let revision = f.session.revision();
        let history = f.session.history_state();
        let head = read(&f.session, HEAD_PATH);
        let result = f
            .command(ProjectCommand::CommitWorkingCopy {
                asset: f.asset,
                message: "save edited descriptor".into(),
            })
            .await;
        assert_unsupported(&result);
        assert_eq!(f.session.state(), &state);
        assert_eq!(f.session.revision(), revision);
        assert_eq!(f.session.history_state(), history);
        assert_eq!(read(&f.session, HEAD_PATH), head);
        assert_eq!(read(&f.session, CONTENT_PATH), BASELINE);
        f.assert_saved_roles();
        f.assert_reopen_preserves(BASELINE).await;
    });
}

async fn assert_external_resolution_rejected(resolution: ExternalChangeResolution) {
    for dirty in [false, true] {
        let mut f = Fixture::new(true).await;
        if dirty {
            f.edit().await;
        }
        f.session
            .storage()
            .write_atomic(&path(CONTENT_PATH), EXTERNAL, &OperationContext::default())
            .unwrap();
        let state = f.session.state().clone();
        let revision = f.session.revision();
        let history = f.session.history_state();
        let head = read(&f.session, HEAD_PATH);
        let plan = f
            .session
            .prepare_external_changes(f.principal.clone(), &["Content/model.bin".into()])
            .await
            .unwrap();
        assert_eq!(plan.entries().len(), 1);
        assert_eq!(plan.entries()[0].dirty, dirty);
        let result = f
            .session
            .apply_external_changes(
                plan,
                &BTreeMap::from([("Content/model.bin".into(), resolution.clone())]),
            )
            .await;
        assert_unsupported(&result);
        assert_eq!(f.session.state(), &state);
        assert_eq!(f.session.revision(), revision);
        assert_eq!(f.session.history_state(), history);
        assert_eq!(read(&f.session, HEAD_PATH), head);
        assert_eq!(read(&f.session, CONTENT_PATH), EXTERNAL);
        f.assert_saved_roles();
        f.assert_reopen_preserves(EXTERNAL).await;
    }
}

#[test]
fn accepting_external_multi_blob_document_preserves_saved_roles_and_external_bytes() {
    pollster::block_on(assert_external_resolution_rejected(
        ExternalChangeResolution::AcceptExternal,
    ));
}

#[test]
fn keeping_local_multi_blob_document_preserves_saved_roles_and_external_bytes() {
    pollster::block_on(assert_external_resolution_rejected(
        ExternalChangeResolution::KeepLocal,
    ));
}

#[test]
fn migrating_saved_multi_blob_document_rejects_before_writing_a_replacement() {
    pollster::block_on(async {
        let f = Fixture::new(true).await;
        let state = f.session.state().clone();
        let revision = f.session.revision();
        let head = read(&f.session, HEAD_PATH);
        let error = match f
            .session
            .prepare_domain_migration(f.principal.clone(), &[f.asset])
            .await
        {
            Ok(_) => panic!("multi-blob migration must require a complete graph update"),
            Err(error) => error,
        };
        assert_eq!(error.code, ProjectErrorCode::Unsupported, "{error:?}");
        assert_eq!(f.session.state(), &state);
        assert_eq!(f.session.revision(), revision);
        assert_eq!(read(&f.session, HEAD_PATH), head);
        assert!(matches!(
            f.session
                .storage()
                .metadata(&path("project://.cell/domain-migrations/active.json")),
            Err(cell_storage::StorageError::NotFound(_))
        ));
        f.assert_saved_roles();
        f.assert_reopen_preserves(BASELINE).await;
    });
}

#[test]
fn content_only_document_still_saves_and_prepares_migration() {
    pollster::block_on(async {
        let mut f = Fixture::new(false).await;
        let migration = f
            .session
            .prepare_domain_migration(f.principal.clone(), &[f.asset])
            .await
            .unwrap();
        assert!(migration.needs_migration());
        assert_eq!(migration.entries().len(), 1);
        f.edit().await;
        let result = f
            .command(ProjectCommand::CommitWorkingCopy {
                asset: f.asset,
                message: "save content-only descriptor".into(),
            })
            .await;
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        assert_eq!(
            read(&f.session, CONTENT_PATH),
            b"descriptor version 1 edited"
        );
        assert!(!f.session.state().working_copies[&f.asset].dirty);
        let revision = f.session.state().catalog.current_revision(f.asset).unwrap();
        assert_eq!(revision.blobs.len(), 1);
        assert_eq!(revision.blobs[0].role, "content");
    });
}

#[test]
fn saving_content_only_target_of_floating_dependency_publishes_its_new_content() {
    pollster::block_on(async {
        let mut f = Fixture::seeded(false, true).await;
        let dependency = f.session.state().catalog.dependencies[0].clone();
        assert_eq!(dependency.target, f.asset);
        assert_eq!(dependency.pinned_revision, None);
        let source = f.session.state().catalog.assets[&dependency.source].clone();
        let source_revision =
            f.session.state().catalog.revisions[&source.current_revision.unwrap()].clone();
        f.edit().await;
        let revision_before_commit = f.session.revision();
        let result = f
            .command(ProjectCommand::CommitWorkingCopy {
                asset: f.asset,
                message: "update target of floating dependency".into(),
            })
            .await;
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        assert_eq!(result.revision.value(), revision_before_commit.value() + 1);
        assert!(!f.session.recovery_required());
        assert!(!f.session.state().working_copies[&f.asset].dirty);
        let catalog = &f.session.state().catalog;
        let target_revision = catalog.current_revision(f.asset).unwrap();
        assert_ne!(target_revision.id, f.baseline_revision);
        assert_eq!(target_revision.parent, Some(f.baseline_revision));
        assert_eq!(target_revision.blobs.len(), 1);
        let blob = &target_revision.blobs[0];
        let expected = b"descriptor version 1 edited";
        assert_eq!(blob.role, "content");
        assert_eq!(blob.blob, BlobId::for_bytes(expected));
        assert_eq!(blob.len, expected.len() as u64);
        assert_eq!(
            f.session
                .storage()
                .read(&object_path(blob.blob), &OperationContext::default())
                .unwrap(),
            expected
        );
        assert_eq!(read(&f.session, CONTENT_PATH), expected);
        assert_eq!(catalog.dependencies, vec![dependency.clone()]);
        assert_eq!(catalog.assets[&dependency.source], source);
        assert_eq!(catalog.revisions[&source_revision.id], source_revision);
        assert_eq!(
            read(&f.session, "project://Content/dependent.bin"),
            b"dependent author document"
        );
        let state = f.session.state().clone();
        let head = read(&f.session, HEAD_PATH);
        let reopened = ProjectResourceSession::open(
            f.session.into_storage(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(600_000),
            Default::default(),
        )
        .await
        .unwrap();
        assert_eq!(reopened.state(), &state);
        assert_eq!(reopened.revision(), result.revision);
        assert_eq!(read(&reopened, HEAD_PATH), head);
        assert_eq!(read(&reopened, CONTENT_PATH), expected);
    });
}
