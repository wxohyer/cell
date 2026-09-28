use super::*;
use crate::test_support::CrashStorage;
use cell_id::SequenceIdGenerator;
use cell_permission::{Effect, PolicyRule, SubjectSelector};
use cell_storage::{OperationContext, Storage, VirtualPath};
use db::{AssetId, AssetKind, AssetPath, AssetRecord, AssetRevision, BlobId, BlobReference};
use std::sync::atomic::Ordering;

type Session = ProjectResourceSession<CrashStorage, SequenceIdGenerator>;
fn domain(kind: &AssetKind) -> &'static str {
    match kind {
        AssetKind::Blueprint => "test.save.blueprint",
        AssetKind::Scene => "test.save.scene",
        _ => "test.save.ui",
    }
}
struct Adapter {
    kind: AssetKind,
    target: AssetId,
    invalid: bool,
    relations: bool,
}
impl ProjectDomainAdapter for Adapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        domain(&self.kind).parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == self.kind
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(b"new".to_vec())
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        if self.invalid || !matches!(bytes, b"new" | b"old") {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "invalid save fixture",
            ));
        }
        Ok(())
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> Result<crate::ProjectDomainApplyResult, ProjectCommandError> {
        Ok(crate::ProjectDomainApplyResult {
            bytes: b"new".to_vec(),
            diff: Default::default(),
            reverse_diff: Default::default(),
        })
    }
    fn referenced_assets(
        &self,
        _: &[u8],
    ) -> Result<Vec<crate::ProjectDomainAssetReference>, ProjectCommandError> {
        Ok(vec![crate::ProjectDomainAssetReference {
            asset: self.target,
            expected_kind: None,
            pinned_revision: None,
        }])
    }
    fn validates_relations(&self) -> bool {
        self.relations
    }
    fn validate_relations(
        &self,
        _: AssetId,
        bytes: &[u8],
        descriptors: &crate::ProjectDomainDescriptors,
    ) -> Result<crate::ProjectDomainRelationCheck, ProjectCommandError> {
        let Some(target) = descriptors.get(self.target, None) else {
            return Ok(crate::ProjectDomainRelationCheck::Require(
                self.referenced_assets(bytes)?,
            ));
        };
        // Saving an owner before its dirty peer would compare new with old. Only
        // validation against the complete candidate can accept this batch.
        if target.bytes.as_ref() != bytes {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "peer must publish matching data",
            ));
        }
        Ok(crate::ProjectDomainRelationCheck::Complete)
    }
}
fn path(value: &str) -> VirtualPath {
    VirtualPath::new(StorageScheme::Project, value).unwrap()
}
struct Fixture {
    session: Session,
    principal: PrincipalContext,
    assets: Vec<AssetId>,
    ids: SequenceIdGenerator,
}
impl Fixture {
    async fn new(invalid_last: bool, relations: bool) -> Self {
        let mut ids = SequenceIdGenerator::new(2_900_000);
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = db::ResourceCatalog::new(ids.generate(), "Save All");
        for capability in ["asset.view", "project.domain.edit", "project.domain.commit"] {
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
        let assets: Vec<AssetId> = (0..3).map(|_| ids.generate()).collect();
        let kinds = [
            AssetKind::Blueprint,
            AssetKind::Custom("ui".into()),
            AssetKind::Scene,
        ];
        let storage = CrashStorage::default();
        let now = chrono::Utc::now();
        let mut copies = std::collections::BTreeMap::new();
        for (index, asset) in assets.iter().enumerate() {
            let name = format!("document{index}.bin");
            let revision = ids.generate();
            let blob = BlobId::for_bytes(b"old");
            storage
                .write_atomic(
                    &path(&format!(
                        ".cell/objects/{}/{}",
                        &blob.hex()[..2],
                        blob.hex()
                    )),
                    b"old",
                    &OperationContext::default(),
                )
                .unwrap();
            storage
                .write_atomic(
                    &path(&format!("Content/{name}")),
                    b"old",
                    &OperationContext::default(),
                )
                .unwrap();
            catalog.assets.insert(
                *asset,
                AssetRecord {
                    id: *asset,
                    kind: kinds[index].clone(),
                    path: AssetPath::new(&name).unwrap(),
                    display_name: name,
                    tags: Default::default(),
                    current_revision: Some(revision),
                    created_at: now,
                    updated_at: now,
                },
            );
            catalog.revisions.insert(
                revision,
                AssetRevision {
                    id: revision,
                    asset_id: *asset,
                    parent: None,
                    author: principal.principal(),
                    created_at: now,
                    message: "saved baseline".into(),
                    blobs: vec![BlobReference {
                        role: "content".into(),
                        blob,
                        len: 3,
                    }],
                },
            );
            copies.insert(
                *asset,
                crate::ProjectWorkingCopy {
                    domain: domain(&kinds[index]).into(),
                    revision: 7,
                    bytes: b"new".to_vec().into(),
                    dirty: true,
                },
            );
        }
        let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        state.working_copies = copies;
        let mut session = Session::create(
            storage,
            state,
            ProjectAccessMode::Writable,
            ids.clone(),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        for (index, kind) in kinds.into_iter().enumerate() {
            session
                .register_domain_adapter(Arc::new(Adapter {
                    kind,
                    target: assets[(index + 1) % 3],
                    invalid: invalid_last && index == 2,
                    relations,
                }))
                .unwrap();
        }
        Self {
            session,
            principal,
            assets,
            ids,
        }
    }
    fn request(&mut self, command: ProjectCommand) -> ProjectCommandRequest {
        ProjectCommandRequest {
            command_id: self.ids.generate(),
            expected_revision: self.session.revision,
            principal: self.principal.clone(),
            label: "Save All fixture".into(),
            merge_key: None,
            dry_run: false,
            command,
        }
    }
    fn head(&self) -> Vec<u8> {
        self.session
            .storage
            .read(&path(".cell/HEAD.json"), &OperationContext::default())
            .unwrap()
    }
    fn deny(&mut self, asset: AssetId, capability: &str) {
        let scope = db::asset_scope(&self.session.state.catalog, asset).unwrap();
        self.session
            .state
            .catalog
            .policies
            .insert(PolicyRule::new(
                self.ids.generate(),
                SubjectSelector::Principal(self.principal.principal()),
                capability.parse().unwrap(),
                scope,
                Effect::Deny,
            ))
            .unwrap();
    }
    fn assert_copies(&self, dirty: bool, content: &[u8]) {
        for (index, asset) in self.assets.iter().enumerate() {
            let copy = &self.session.state.working_copies[asset];
            assert_eq!(copy.dirty, dirty);
            assert_eq!(copy.bytes.as_ref(), b"new");
            assert_eq!(copy.revision, 7);
            assert_eq!(
                self.session
                    .storage
                    .read(
                        &path(&format!("Content/document{index}.bin")),
                        &OperationContext::default()
                    )
                    .unwrap(),
                content
            );
        }
    }
}

#[test]
fn save_all_reviews_one_batch_publishes_once_and_undo_redo_preserve_author_text() {
    pollster::block_on(async {
        let mut f = Fixture::new(false, false).await;
        let before = f.session.revision;
        let head = f.head();
        let writes = f.session.storage.writes.load(Ordering::SeqCst);
        let request = f.request(ProjectCommand::SaveAll);
        let prepared = f.session.prepare_command(&request).await.unwrap();
        assert_eq!(prepared.affected_assets(), f.assets);
        assert_eq!(prepared.changes().len(), 9);
        assert_eq!(
            prepared
                .changes()
                .iter()
                .filter(|change| matches!(change, ProjectChange::AssetDependenciesChanged { .. }))
                .count(),
            3
        );
        let diff = prepared.changes().to_vec();
        assert_eq!(f.head(), head);
        assert_eq!(f.session.storage.writes.load(Ordering::SeqCst), writes);
        let result = f.session.apply_prepared(prepared).await;
        assert_eq!(
            result.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            result.diagnostics
        );
        assert_eq!(result.diff.changes, diff);
        assert_eq!(result.revision.value(), before.value() + 1);
        assert_eq!(f.session.history_state().undo_len, 1);
        f.assert_copies(false, b"new");
        let request = f.request(ProjectCommand::Undo);
        let result = f.session.execute(&request).await;
        assert_eq!(
            result.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            result.diagnostics
        );
        f.assert_copies(true, b"old");
        let request = f.request(ProjectCommand::Redo);
        let result = f.session.execute(&request).await;
        assert_eq!(
            result.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            result.diagnostics
        );
        f.assert_copies(false, b"new");
        let expected = f.session.state.clone();
        let storage = f.session.into_storage();
        let reopened = Session::open(
            storage,
            ProjectAccessMode::Writable,
            f.ids,
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        assert_eq!(reopened.state(), &expected);
    });
}

#[test]
fn save_all_empty_is_no_publication_or_history_and_old_prepared_noop_is_rejected() {
    pollster::block_on(async {
        let mut f = Fixture::new(false, false).await;
        let request = f.request(ProjectCommand::SaveAll);
        assert_eq!(
            f.session.execute(&request).await.status,
            ProjectCommandStatus::Applied
        );
        let head = f.head();
        let revision = f.session.revision;
        let history = f.session.history_state();
        let writes = f.session.storage.writes.load(Ordering::SeqCst);
        let request = f.request(ProjectCommand::SaveAll);
        let plan = f.session.prepare_command(&request).await.unwrap();
        assert!(plan.changes().is_empty());
        assert_eq!(
            f.session.apply_prepared(plan).await.status,
            ProjectCommandStatus::Validated
        );
        assert_eq!(f.head(), head);
        assert_eq!(f.session.revision, revision);
        assert_eq!(f.session.history_state(), history);
        assert_eq!(f.session.storage.writes.load(Ordering::SeqCst), writes);
        let plan = f.session.prepare_command(&request).await.unwrap();
        let undo = f.request(ProjectCommand::Undo);
        assert_eq!(
            f.session.execute(&undo).await.status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(
            f.session.apply_prepared(plan).await.status,
            ProjectCommandStatus::Conflict
        );
        f.assert_copies(true, b"old");
    });
}

#[test]
fn save_all_rejects_whole_batch_for_invalid_peer_permissions_or_reference_reads() {
    pollster::block_on(async {
        for failure in 0..3 {
            let mut f = Fixture::new(failure == 0, false).await;
            if failure > 0 {
                f.deny(
                    f.assets[2],
                    if failure == 1 {
                        "project.domain.commit"
                    } else {
                        "asset.view"
                    },
                );
            }
            let before = f.session.state.clone();
            let head = f.head();
            let writes = f.session.storage.writes.load(Ordering::SeqCst);
            let request = f.request(ProjectCommand::SaveAll);
            let result = f.session.execute(&request).await;
            assert_eq!(
                result.status,
                ProjectCommandStatus::Rejected,
                "{:?}",
                result.diagnostics
            );
            assert_eq!(f.session.state, before);
            assert_eq!(f.head(), head);
            assert_eq!(f.session.storage.writes.load(Ordering::SeqCst), writes);
            assert_eq!(f.session.history_state().undo_len, 0);
            f.assert_copies(true, b"old");
        }
    });
}

#[test]
fn save_all_apply_rechecks_permissions_and_read_only_after_review() {
    pollster::block_on(async {
        for read_only in [false, true] {
            let mut f = Fixture::new(false, false).await;
            let request = f.request(ProjectCommand::SaveAll);
            let plan = f.session.prepare_command(&request).await.unwrap();
            let head = f.head();
            if read_only {
                f.session.access_mode = ProjectAccessMode::ReadOnly;
            } else {
                f.deny(f.assets[1], "project.domain.commit");
            }
            assert_eq!(
                f.session.apply_prepared(plan).await.status,
                ProjectCommandStatus::Rejected
            );
            assert_eq!(f.head(), head);
            f.assert_copies(true, b"old");
        }
    });
}

#[test]
fn save_all_each_publication_fault_recovers_complete_old_or_new_batch() {
    pollster::block_on(async {
        let mut success = Fixture::new(false, false).await;
        let start = success.session.storage.writes.load(Ordering::SeqCst);
        let request = success.request(ProjectCommand::SaveAll);
        assert_eq!(
            success.session.execute(&request).await.status,
            ProjectCommandStatus::Applied
        );
        let count = success.session.storage.writes.load(Ordering::SeqCst) - start;
        assert!(count > 1);
        for boundary in 1..=count {
            let mut f = Fixture::new(false, false).await;
            let before = f.session.state.clone();
            let start = f.session.storage.writes.load(Ordering::SeqCst);
            f.session
                .storage
                .fail_at
                .store(start + boundary, Ordering::SeqCst);
            let request = f.request(ProjectCommand::SaveAll);
            let result = f.session.execute(&request).await;
            if result.status != ProjectCommandStatus::Applied {
                assert_eq!(f.session.state, before);
                assert_eq!(f.session.history_state().undo_len, 0);
            }
            f.session.storage.fail_at.store(0, Ordering::SeqCst);
            let storage = f.session.into_storage();
            f.session = Session::open(
                storage,
                ProjectAccessMode::Writable,
                f.ids.clone(),
                HistoryLimits::default(),
            )
            .await
            .unwrap();
            let dirty = f.session.state.working_copies[&f.assets[0]].dirty;
            f.assert_copies(dirty, if dirty { b"old" } else { b"new" });
        }
    });
}

#[cfg(feature = "memory-first-authoring")]
#[test]
fn save_all_feature_preserves_cursor_when_publishing_production_dirty_then_session_edits() {
    pollster::block_on(async {
        let mut f = Fixture::new(false, false).await;
        let cursor = f.session.edit_cursor();
        let mut stale = cursor;
        stale.seq += 1;
        let request = f.request(ProjectCommand::SaveAll);
        let head = f.head();
        assert_eq!(
            f.session
                .save_all_in_session(&request, stale)
                .await
                .command
                .status,
            ProjectCommandStatus::Conflict
        );
        assert_eq!(f.head(), head);
        let saved = f.session.save_all_in_session(&request, cursor).await;
        assert_eq!(
            saved.command.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            saved.command.diagnostics
        );
        assert_eq!(saved.saved_through, cursor);
        assert_eq!(f.session.edit_cursor(), cursor);
        f.assert_copies(false, b"new");
        // The original published revision is now stale even though the edit cursor is unchanged.
        assert_eq!(
            f.session
                .save_all_in_session(&request, cursor)
                .await
                .command
                .status,
            ProjectCommandStatus::Conflict
        );
        let request = f.request(ProjectCommand::Undo);
        let edited = f
            .session
            .accept_in_session(&ProjectSessionEditRequest {
                command: request,
                expected: cursor,
            })
            .await;
        assert_eq!(
            edited.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{:?}",
            edited.diagnostics
        );
        assert_eq!(edited.to.seq, cursor.seq + 1);
        assert!(f.session.has_unpublished_edits());
        let request = f.request(ProjectCommand::SaveAll);
        // Regular SaveAll may not bypass the unpublished edit cursor.
        assert_eq!(
            f.session.execute(&request).await.status,
            ProjectCommandStatus::Conflict
        );
        assert_eq!(
            f.session
                .save_all_in_session(&request, cursor)
                .await
                .command
                .status,
            ProjectCommandStatus::Conflict
        );
        let saved = f.session.save_all_in_session(&request, edited.to).await;
        assert_eq!(
            saved.command.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            saved.command.diagnostics
        );
        assert_eq!(saved.saved_through, edited.to);
        assert_eq!(f.session.saved_through_seq(), edited.to.seq);
        assert!(!f.session.has_unpublished_edits());
        f.assert_copies(false, b"new");
    });
}

#[test]
fn save_all_validates_cross_resource_relations_against_complete_saved_candidate() {
    pollster::block_on(async {
        // A synthetic dirty baseline with mutually dependent prospective saved images.
        // A partial saved candidate is invalid; this verifies the batch validation boundary.
        let mut f = Fixture::new(false, true).await;
        let request = f.request(ProjectCommand::SaveAll);
        let result = f.session.execute(&request).await;
        assert_eq!(
            result.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            result.diagnostics
        );
        f.assert_copies(false, b"new");
    });
}

#[test]
fn save_all_undo_reopens_with_all_confirmed_author_bytes_still_dirty() {
    pollster::block_on(async {
        let mut f = Fixture::new(false, false).await;
        let mut dry = f.request(ProjectCommand::SaveAll);
        dry.dry_run = true;
        let head = f.head();
        assert_eq!(
            f.session.execute(&dry).await.status,
            ProjectCommandStatus::Validated
        );
        assert_eq!(f.head(), head);
        assert_eq!(f.session.history_state().undo_len, 0);
        let save = f.request(ProjectCommand::SaveAll);
        assert_eq!(
            f.session.execute(&save).await.status,
            ProjectCommandStatus::Applied
        );
        let undo = f.request(ProjectCommand::Undo);
        assert_eq!(
            f.session.execute(&undo).await.status,
            ProjectCommandStatus::Applied
        );
        let storage = f.session.into_storage();
        f.session = Session::open(
            storage,
            ProjectAccessMode::Writable,
            f.ids.clone(),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        f.assert_copies(true, b"old");
    });
}

#[test]
fn repeated_clean_save_all_receipts_match_live_kernel_head_and_reopened_revision() {
    pollster::block_on(async {
        let mut f = Fixture::new(false, false).await;
        let request = f.request(ProjectCommand::SaveAll);
        let saved = f.session.execute(&request).await;
        assert_eq!(saved.status, ProjectCommandStatus::Applied);
        let revision = f.session.revision;
        let head = f.head();
        let history = f.session.history_state();
        assert_eq!(
            serde_json::from_slice::<crate::publication::ProjectHead>(&head)
                .unwrap()
                .generation,
            revision.value()
        );
        for prepared in [false, true, false, true] {
            let request = f.request(ProjectCommand::SaveAll);
            let receipt = if prepared {
                let plan = f.session.prepare_command(&request).await.unwrap();
                assert!(plan.changes().is_empty());
                assert_eq!(plan.expected_revision(), revision);
                f.session.apply_prepared(plan).await
            } else {
                f.session.execute(&request).await
            };
            assert_eq!(receipt.status, ProjectCommandStatus::Validated);
            assert_eq!(receipt.revision, revision);
            assert_eq!(receipt.diff.from_revision, revision);
            assert_eq!(receipt.diff.to_revision, revision);
            assert!(receipt.diff.changes.is_empty());
            assert_eq!(receipt.history, history);
            assert_eq!(f.session.revision, revision);
            assert_eq!(f.head(), head);
            f.assert_copies(false, b"new");
        }
        let storage = f.session.into_storage();
        f.session = Session::open(
            storage,
            ProjectAccessMode::ReadOnly,
            f.ids.clone(),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        assert_eq!(f.session.revision, revision);
        assert_eq!(f.head(), head);
        f.assert_copies(false, b"new");
    });
}
