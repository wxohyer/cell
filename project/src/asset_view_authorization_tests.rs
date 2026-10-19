use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, SubjectSelector};
use cell_storage::{
    ByteRange, MemoryStorage, OperationContext, Storage, StorageCapabilities, StorageError,
    StorageMetadata, StorageMutation, VirtualPath,
};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

#[derive(Clone, Default)]
struct Probe {
    inner: Arc<MemoryStorage>,
    io: Arc<AtomicUsize>,
}
impl Probe {
    fn touch(&self) {
        self.io.fetch_add(1, Ordering::SeqCst);
    }
}
impl Storage for Probe {
    fn capabilities(&self, s: StorageScheme) -> Result<StorageCapabilities, StorageError> {
        self.touch();
        self.inner.capabilities(s)
    }
    fn read(&self, p: &VirtualPath, c: &OperationContext) -> Result<Vec<u8>, StorageError> {
        self.touch();
        self.inner.read(p, c)
    }
    fn read_range(
        &self,
        p: &VirtualPath,
        r: ByteRange,
        c: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        self.touch();
        self.inner.read_range(p, r, c)
    }
    fn write_atomic(
        &self,
        p: &VirtualPath,
        b: &[u8],
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.touch();
        self.inner.write_atomic(p, b, c)
    }
    fn apply_batch_atomic(
        &self,
        m: &[StorageMutation],
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.touch();
        self.inner.apply_batch_atomic(m, c)
    }
    fn metadata(&self, p: &VirtualPath) -> Result<StorageMetadata, StorageError> {
        self.touch();
        self.inner.metadata(p)
    }
    fn list(&self, p: &VirtualPath) -> Result<Vec<StorageMetadata>, StorageError> {
        self.touch();
        self.inner.list(p)
    }
    fn copy(
        &self,
        a: &VirtualPath,
        b: &VirtualPath,
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.touch();
        self.inner.copy(a, b, c)
    }
    fn move_path(
        &self,
        a: &VirtualPath,
        b: &VirtualPath,
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.touch();
        self.inner.move_path(a, b, c)
    }
    fn remove(&self, p: &VirtualPath) -> Result<(), StorageError> {
        self.touch();
        self.inner.remove(p)
    }
    fn flush(&self, s: StorageScheme) -> Result<(), StorageError> {
        self.touch();
        self.inner.flush(s)
    }
}
type Session = ProjectResourceSession<Probe, SequenceIdGenerator>;
struct Fixture {
    session: Session,
    principal: PrincipalContext,
    ids: SequenceIdGenerator,
    assets: Vec<AssetId>,
}
impl Fixture {
    async fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(98_800_000);
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = db::ResourceCatalog::new(ids.generate(), "asset views");
        for capability in [
            "project.view",
            "asset.view",
            "project.resource.delete",
            "project.resource.rename",
            "project.domain.edit",
            "project.domain.commit",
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
        let now = chrono::Utc::now();
        let assets = (0..2).map(|_| ids.generate()).collect::<Vec<AssetId>>();
        for (index, asset) in assets.iter().enumerate() {
            catalog.assets.insert(
                *asset,
                db::AssetRecord {
                    id: *asset,
                    kind: AssetKind::Binary,
                    path: AssetPath::new(format!("{index}.bin")).unwrap(),
                    display_name: format!("asset-{index}"),
                    tags: Default::default(),
                    current_revision: None,
                    created_at: now,
                    updated_at: now,
                },
            );
        }
        // Two immutable versions at the same author/project baseline. Authorization is
        // for the asset identity, independent of a frozen caller's selected version.
        let old = ids.generate();
        let current = ids.generate();
        let storage = Probe::default();
        for (id, parent, bytes) in [
            (old, None, b"old".as_slice()),
            (current, Some(old), b"current".as_slice()),
        ] {
            let hash = BlobId::for_bytes(bytes);
            let hex = hash.hex();
            storage
                .inner
                .write_atomic(
                    &VirtualPath::new(
                        StorageScheme::Project,
                        format!(".cell/objects/{}/{hex}", &hex[..2]),
                    )
                    .unwrap(),
                    bytes,
                    &OperationContext::default(),
                )
                .unwrap();
            catalog.revisions.insert(
                id,
                db::AssetRevision {
                    id,
                    asset_id: assets[0],
                    parent,
                    author: principal.principal(),
                    created_at: now,
                    message: "frozen version".into(),
                    blobs: vec![db::BlobReference {
                        role: "content".into(),
                        blob: BlobId::for_bytes(bytes),
                        len: bytes.len() as u64,
                    }],
                },
            );
        }
        catalog.assets.get_mut(&assets[0]).unwrap().current_revision = Some(current);
        storage
            .inner
            .write_atomic(
                &VirtualPath::new(StorageScheme::Project, "Content/0.bin").unwrap(),
                b"current",
                &OperationContext::default(),
            )
            .unwrap();
        let state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        let session = Session::create(
            storage,
            state,
            ProjectAccessMode::Writable,
            ids.clone(),
            db::HistoryLimits::default(),
        )
        .await
        .unwrap();
        Self {
            session,
            principal,
            ids,
            assets,
        }
    }
    fn baseline(
        &self,
    ) -> (
        ProjectResourceState,
        ProjectRevision,
        ProjectHistoryState,
        crate::ProjectEditCursor,
        Vec<u8>,
    ) {
        (
            self.session.state().clone(),
            self.session.revision(),
            self.session.history_state(),
            self.session.edit_cursor(),
            self.session
                .storage()
                .inner
                .read(
                    &VirtualPath::new(StorageScheme::Project, ".cell/HEAD.json").unwrap(),
                    &OperationContext::default(),
                )
                .unwrap(),
        )
    }
    fn check(
        &self,
        assets: &[AssetId],
        expected: ProjectRevision,
    ) -> Result<(), crate::ProjectSessionPortError> {
        self.session.authorize_asset_views(
            &self.principal,
            self.session.state().catalog.project_id,
            assets,
            expected,
        )
    }
    async fn command(&mut self, command: ProjectCommand) {
        let request = ProjectCommandRequest {
            command_id: self.ids.generate(),
            expected_revision: self.session.revision(),
            principal: self.principal.clone(),
            label: "权限回归".into(),
            merge_key: None,
            dry_run: false,
            command,
        };
        let result = self.session.execute(&request).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
    }
}

#[test]
#[cfg(feature = "memory-first-authoring")]
fn saved_asset_authorization_keeps_unsaved_deleted_source_then_rejects_published_deletion() {
    pollster::block_on(async {
        use crate::ProjectSessionErrorCode as Code;
        let mut f = Fixture::new().await;
        let project = f.session.state().catalog.project_id;
        let asset = f.assets[0];
        let revision = f.session.revision();
        let request = crate::ProjectSessionEditRequest {
            expected: f.session.edit_cursor(),
            command: ProjectCommandRequest {
                command_id: f.ids.generate(),
                expected_revision: revision,
                principal: f.principal.clone(),
                label: "unsaved retirement".into(),
                merge_key: None,
                dry_run: false,
                command: ProjectCommand::DeleteEntries {
                    targets: vec![crate::ProjectEntryRef::Asset { id: asset }],
                },
            },
        };
        let result = f.session.accept_in_session(&request).await;
        assert_eq!(
            result.status,
            crate::ProjectSessionEditStatus::AcceptedInSession,
            "{result:?}"
        );
        assert_eq!(f.session.revision(), revision);
        let before = f.baseline();
        f.session.storage().io.store(0, Ordering::SeqCst);
        assert_eq!(
            f.check(&[asset], revision).unwrap_err().code(),
            Code::NotFound
        );
        f.session
            .authorize_saved_publication_asset_views(
                &f.principal,
                project,
                &[asset, asset],
                revision,
            )
            .unwrap();
        assert_eq!(f.session.storage().io.load(Ordering::SeqCst), 0);
        assert_eq!(f.baseline(), before);
        let save = ProjectCommandRequest {
            command_id: f.ids.generate(),
            expected_revision: revision,
            principal: f.principal.clone(),
            label: "save retirement".into(),
            merge_key: None,
            dry_run: false,
            command: ProjectCommand::SaveAll,
        };
        let cursor = f.session.edit_cursor();
        let saved = f.session.save_all_in_session(&save, cursor).await;
        assert_eq!(
            saved.command.status,
            ProjectCommandStatus::Applied,
            "{saved:?}"
        );
        assert_eq!(
            f.session
                .authorize_saved_publication_asset_views(
                    &f.principal,
                    project,
                    &[asset],
                    f.session.revision()
                )
                .unwrap_err()
                .code(),
            Code::NotFound
        );
    });
}

#[test]
fn saved_asset_authorization_uses_current_policy_and_preserves_all_group_guards() {
    pollster::block_on(async {
        use crate::ProjectSessionErrorCode as Code;
        let mut f = Fixture::new().await;
        let project = f.session.state().catalog.project_id;
        let mut policies = f.session.state().catalog.policies.clone();
        policies
            .insert(PolicyRule::new(
                f.ids.generate(),
                SubjectSelector::Principal(f.principal.principal()),
                "asset.view".parse().unwrap(),
                db::asset_scope(&f.session.state().catalog, f.assets[0]).unwrap(),
                Effect::Deny,
            ))
            .unwrap();
        f.session
            .replace_policies_from_trusted_host(policies)
            .await
            .unwrap();
        let revision = f.session.revision();
        let before = f.baseline();
        f.session.storage().io.store(0, Ordering::SeqCst);
        for (assets, expected, code) in [
            (f.assets.clone(), revision, Code::PermissionDenied),
            (vec![], revision, Code::InvalidRequest),
            (vec![f.assets[1]; 4097], revision, Code::BudgetExceeded),
            (vec![f.ids.generate()], revision, Code::NotFound),
            (
                vec![f.assets[1]],
                ProjectRevision::new(revision.value() + 1),
                Code::RevisionConflict,
            ),
        ] {
            assert_eq!(
                f.session
                    .authorize_saved_publication_asset_views(
                        &f.principal,
                        project,
                        &assets,
                        expected
                    )
                    .unwrap_err()
                    .code(),
                code
            );
        }
        assert_eq!(
            f.session
                .authorize_saved_publication_asset_views(
                    &f.principal,
                    f.ids.generate(),
                    &[f.assets[1]],
                    revision
                )
                .unwrap_err()
                .code(),
            Code::InvalidTarget
        );
        assert_eq!(f.session.storage().io.load(Ordering::SeqCst), 0);
        assert_eq!(f.baseline(), before);
        f.session.recovery_required = true;
        assert_eq!(
            f.session
                .authorize_saved_publication_asset_views(
                    &f.principal,
                    project,
                    &[f.assets[1]],
                    revision
                )
                .unwrap_err()
                .code(),
            Code::RecoveryRequired
        );
    });
}

#[test]
fn saved_asset_authorization_rechecks_project_view_before_source_existence_without_changing_author_views()
 {
    pollster::block_on(async {
        use crate::ProjectSessionErrorCode as Code;
        let mut f = Fixture::new().await;
        let project = f.session.state().catalog.project_id;
        let mut policies = f.session.state().catalog.policies.clone();
        policies
            .insert(PolicyRule::new(
                f.ids.generate(),
                SubjectSelector::Principal(f.principal.principal()),
                "project.view".parse().unwrap(),
                db::project_scope(&f.session.state().catalog).unwrap(),
                Effect::Deny,
            ))
            .unwrap();
        f.session
            .replace_policies_from_trusted_host(policies)
            .await
            .unwrap();
        let revision = f.session.revision();
        let before = f.baseline();
        f.session.storage().io.store(0, Ordering::SeqCst);
        // Existing author-view capability stays asset-only. Saved publication
        // must retain the stronger Project metadata permission at final delivery.
        f.check(&f.assets, revision).unwrap();
        for assets in [f.assets.clone(), vec![f.ids.generate()]] {
            assert_eq!(
                f.session
                    .authorize_saved_publication_asset_views(
                        &f.principal,
                        project,
                        &assets,
                        revision,
                    )
                    .unwrap_err()
                    .code(),
                Code::PermissionDenied
            );
        }
        assert_eq!(f.session.storage().io.load(Ordering::SeqCst), 0);
        assert_eq!(f.baseline(), before);
    });
}

#[test]
fn synchronous_group_authorization_reads_no_storage_and_changes_no_author_state() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let before = f.baseline();
        f.session.storage().io.store(0, Ordering::SeqCst);
        f.check(&f.assets, f.session.revision()).unwrap();
        f.check(&[f.assets[0], f.assets[0]], f.session.revision())
            .unwrap();
        let stranger = PrincipalContext::new(cell_id::SystemIdGenerator.generate());
        assert_eq!(
            f.session
                .authorize_asset_views(
                    &stranger,
                    f.session.state().catalog.project_id,
                    &f.assets,
                    f.session.revision()
                )
                .unwrap_err()
                .code(),
            crate::ProjectSessionErrorCode::PermissionDenied
        );
        assert_eq!(f.session.storage().io.load(Ordering::SeqCst), 0);
        assert_eq!(f.baseline(), before);
    });
}

#[test]
fn full_group_identity_revision_budget_and_recovery_are_validated_before_permissions() {
    pollster::block_on(async {
        use crate::ProjectSessionErrorCode as Code;
        let mut f = Fixture::new().await;
        let before = f.baseline();
        f.session.storage().io.store(0, Ordering::SeqCst);
        for (assets, expected, code) in [
            (vec![], f.session.revision(), Code::InvalidRequest),
            (
                vec![f.assets[0]; 4097],
                f.session.revision(),
                Code::BudgetExceeded,
            ),
            (
                vec![f.assets[0], cell_id::SystemIdGenerator.generate()],
                f.session.revision(),
                Code::NotFound,
            ),
            (
                f.assets.clone(),
                ProjectRevision::new(f.session.revision().value() + 1),
                Code::RevisionConflict,
            ),
        ] {
            assert_eq!(f.check(&assets, expected).unwrap_err().code(), code);
        }
        assert_eq!(
            f.session
                .authorize_asset_views(
                    &f.principal,
                    f.ids.generate(),
                    &f.assets,
                    f.session.revision()
                )
                .unwrap_err()
                .code(),
            Code::InvalidTarget
        );
        assert_eq!(f.session.storage().io.load(Ordering::SeqCst), 0);
        assert_eq!(f.baseline(), before);
        f.session.recovery_required = true;
        assert_eq!(
            f.check(&f.assets, f.session.revision()).unwrap_err().code(),
            Code::RecoveryRequired
        );
        assert_eq!(f.session.storage().io.load(Ordering::SeqCst), 0);
    });
}

#[test]
fn revocation_and_retirement_reject_the_entire_group_without_author_mutation() {
    pollster::block_on(async {
        use crate::ProjectSessionErrorCode as Code;
        let mut f = Fixture::new().await;
        let old = f.session.revision();
        let mut policies = f.session.state().catalog.policies.clone();
        policies
            .insert(PolicyRule::new(
                f.ids.generate(),
                SubjectSelector::Principal(f.principal.principal()),
                "asset.view".parse().unwrap(),
                db::asset_scope(&f.session.state().catalog, f.assets[1]).unwrap(),
                Effect::Deny,
            ))
            .unwrap();
        f.session
            .replace_policies_from_trusted_host(policies)
            .await
            .unwrap();
        let before = f.baseline();
        f.session.storage().io.store(0, Ordering::SeqCst);
        assert_eq!(
            f.check(&f.assets, old).unwrap_err().code(),
            Code::RevisionConflict
        );
        assert_eq!(
            f.check(&f.assets, f.session.revision()).unwrap_err().code(),
            Code::PermissionDenied
        );
        assert_eq!(f.session.storage().io.load(Ordering::SeqCst), 0);
        assert_eq!(f.baseline(), before);
        f.command(ProjectCommand::DeleteEntries {
            targets: vec![crate::ProjectEntryRef::Asset { id: f.assets[0] }],
        })
        .await;
        let before = f.baseline();
        f.session.storage().io.store(0, Ordering::SeqCst);
        assert_eq!(
            f.check(&f.assets, f.session.revision()).unwrap_err().code(),
            Code::NotFound
        );
        assert_eq!(f.session.storage().io.load(Ordering::SeqCst), 0);
        assert_eq!(f.baseline(), before);
    });
}

#[test]
#[cfg(feature = "memory-first-authoring")]
fn accepted_memory_author_edit_keeps_authorization_on_the_same_published_revision() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let revision = f.session.revision();
        let cursor = f.session.edit_cursor();
        struct BodyAdapter;
        impl crate::ProjectDomainAdapter for BodyAdapter {
            fn domain(&self) -> cell_semantics::SemanticName {
                "test.asset_authorization".parse().unwrap()
            }
            fn supports(&self, kind: &AssetKind) -> bool {
                *kind == AssetKind::Binary
            }
            fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
                Ok(b"current".to_vec())
            }
            fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
                if bytes.len() > 1024 || std::str::from_utf8(bytes).is_err() {
                    Err(ProjectCommandError::new(
                        ProjectErrorCode::InvalidRequest,
                        "invalid fixture body",
                    ))
                } else {
                    Ok(())
                }
            }
            fn apply_action(
                &self,
                asset: AssetId,
                bytes: &[u8],
                _: u64,
                request: &cell_semantics::SemanticActionRequest,
            ) -> Result<crate::ProjectDomainApplyResult, ProjectCommandError> {
                if request.target
                    != cell_semantics::SemanticRef::persistent(self.domain(), asset.into_raw())
                    || request.operation.as_str() != "test.body_set"
                {
                    return Err(ProjectCommandError::new(
                        ProjectErrorCode::InvalidTarget,
                        "fixture target mismatch",
                    ));
                }
                let before = Some(cell_semantics::SemanticValue::Text(
                    std::str::from_utf8(bytes).unwrap().into(),
                ));
                let after = Some(cell_semantics::SemanticValue::Text("accepted".into()));
                let change = |before, after| cell_semantics::SemanticDiff {
                    changes: vec![cell_semantics::SemanticChange::PropertyChanged {
                        target: request.target.clone(),
                        property: "test.body".parse().unwrap(),
                        before,
                        after,
                    }],
                };
                Ok(crate::ProjectDomainApplyResult {
                    bytes: b"accepted".to_vec(),
                    diff: change(before.clone(), after.clone()),
                    reverse_diff: change(after, before),
                })
            }
        }
        f.session
            .register_domain_adapter(Arc::new(BodyAdapter))
            .unwrap();
        let request = crate::ProjectSessionEditRequest {
            expected: cursor,
            command: ProjectCommandRequest {
                command_id: f.ids.generate(),
                expected_revision: revision,
                principal: f.principal.clone(),
                label: "尚未发布的正文".into(),
                merge_key: None,
                dry_run: false,
                command: ProjectCommand::ApplySemanticAction {
                    asset: f.assets[0],
                    request: cell_semantics::SemanticActionRequest {
                        request_id: f.ids.generate(),
                        target: cell_semantics::SemanticRef::persistent(
                            "test.asset_authorization".parse().unwrap(),
                            f.assets[0].into_raw(),
                        ),
                        operation: "test.body_set".parse().unwrap(),
                        arguments: Default::default(),
                        expected_revision: None,
                        dry_run: false,
                    },
                },
            },
        };
        let result = f.session.accept_in_session(&request).await;
        assert_eq!(
            result.status,
            crate::ProjectSessionEditStatus::AcceptedInSession,
            "{result:?}"
        );
        assert_eq!(f.session.revision(), revision);
        assert_ne!(f.session.edit_cursor(), cursor);
        let before = f.baseline();
        f.session.storage().io.store(0, Ordering::SeqCst);
        f.check(&f.assets, revision).unwrap();
        assert_eq!(f.session.storage().io.load(Ordering::SeqCst), 0);
        assert_eq!(f.baseline(), before);
    });
}

#[test]
fn readonly_authority_and_saved_version_selection_keep_the_same_asset_permission() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let storage = f.session.storage().clone();
        let readonly = Session::open(
            storage.clone(),
            ProjectAccessMode::ReadOnly,
            f.ids.clone(),
            db::HistoryLimits::default(),
        )
        .await
        .unwrap();
        let before = readonly.state().clone();
        let revision = readonly.revision();
        let history = readonly.history_state();
        let cursor = readonly.edit_cursor();
        storage.io.store(0, Ordering::SeqCst);
        assert_eq!(readonly.state().catalog.revisions.len(), 2);
        readonly
            .authorize_asset_views(
                &f.principal,
                readonly.state().catalog.project_id,
                &f.assets,
                revision,
            )
            .unwrap();
        assert_eq!(storage.io.load(Ordering::SeqCst), 0);
        assert_eq!(readonly.state(), &before);
        assert_eq!(readonly.revision(), revision);
        assert_eq!(readonly.history_state(), history);
        assert_eq!(readonly.edit_cursor(), cursor);
    });
}
