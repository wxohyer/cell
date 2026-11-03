use super::*;
use crate::ProjectEntryRef;
use cell_id::SequenceIdGenerator;
use cell_permission::{Effect, PolicyRule, SubjectSelector};
use cell_semantics::{SemanticActionRequest, SemanticRef, SemanticValue};
use cell_storage::{MemoryStorage, OperationContext, Storage, StorageScheme, VirtualPath};
use db::{
    AssetId, AssetKind, AssetPath, AssetRecord, HistoryLimits, ProjectManifest, ResourceCatalog,
};

struct Counter;
#[path = "session_object_tests.rs"]
mod object_tests;
impl ProjectDomainAdapter for Counter {
    fn duplicate_document_with_identities(
        &self,
        _: AssetId,
        _: AssetId,
        bytes: &[u8],
        _: &crate::ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(bytes.to_vec())
    }
    fn prepare_extraction(
        &self,
        context: &crate::ProjectDomainExtractionContext,
        input: crate::ProjectDomainExtractionInput<'_>,
        _: &crate::ProjectDomainDescriptors,
    ) -> Result<crate::ProjectDomainExtraction, ProjectCommandError> {
        let old: u64 = std::str::from_utf8(input.current).unwrap().parse().unwrap();
        let next = (old + 1).to_string().into_bytes();
        let diff = |before, after| cell_semantics::SemanticDiff {
            changes: vec![cell_semantics::SemanticChange::PropertyChanged {
                target: input.request.target.clone(),
                property: "test.value".parse().unwrap(),
                before: Some(SemanticValue::Integer(before)),
                after: Some(SemanticValue::Integer(after)),
            }],
        };
        Ok(crate::ProjectDomainExtraction {
            owner_current: next,
            owner_saved: input.saved.map(<[u8]>::to_vec),
            owner_diff: diff(old as i64, old as i64 + 1),
            owner_reverse_diff: diff(old as i64 + 1, old as i64),
            artifact: crate::ProjectDomainArtifact {
                asset: context.new_asset,
                kind: AssetKind::Binary,
                domain: "test.catalog".into(),
                current: b"99".to_vec(),
                saved: Some(b"99".to_vec()),
            },
            references: Vec::new(),
            semantic_mapping: Default::default(),
        })
    }
    fn domain(&self) -> cell_semantics::SemanticName {
        "test.catalog".parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Binary
    }
    fn operation_schema(&self) -> Result<crate::ProjectDomainSchema, ProjectCommandError> {
        Ok(crate::ProjectDomainSchema {
            schema_version: cell_semantics::SEMANTIC_SCHEMA_VERSION,
            domain: self.domain(),
            operations: vec![],
        })
    }
    fn query_snapshot_with_project(
        &self,
        _: db::ProjectId,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
    ) -> Result<cell_semantics::SemanticSnapshot, ProjectCommandError> {
        let mut snapshot = cell_semantics::SemanticSnapshot::new(self.domain(), revision);
        snapshot.nodes = ["first", "second"]
            .into_iter()
            .map(|name| cell_semantics::SemanticNode {
                reference: SemanticRef::document_path(
                    self.domain(),
                    asset.into_raw(),
                    cell_semantics::SemanticPath::new(name).unwrap(),
                ),
                kind: self.domain(),
                label: format!("{name}:{}", std::str::from_utf8(bytes).unwrap()),
                description: None,
                state: Default::default(),
                properties: Default::default(),
                relations: vec![],
                affordances: vec![],
                origin: None,
            })
            .collect();
        Ok(snapshot)
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(b"0".to_vec())
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        _: u64,
        request: &SemanticActionRequest,
    ) -> Result<crate::ProjectDomainApplyResult, ProjectCommandError> {
        let SemanticValue::Integer(value) = request.arguments[&"test.value"
            .parse::<cell_semantics::SemanticName>()
            .unwrap()]
        else {
            panic!()
        };
        Ok(crate::ProjectDomainApplyResult {
            bytes: value.to_string().into_bytes(),
            diff: Default::default(),
            reverse_diff: Default::default(),
        })
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        if std::str::from_utf8(bytes)
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .is_none()
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "invalid counter",
            ));
        }
        Ok(())
    }
}
type Session = ProjectResourceSession<MemoryStorage, SequenceIdGenerator>;
struct Fixture {
    session: Session,
    ids: SequenceIdGenerator,
    principal: PrincipalContext,
    asset: AssetId,
    other: AssetId,
}
impl Fixture {
    async fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(11_000_000);
        let project = ids.generate();
        let asset = ids.generate();
        let other = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = ResourceCatalog::new(project, "Accepted catalog");
        for capability in [
            "project.view",
            "asset.view",
            "project.domain.edit",
            "project.domain.commit",
            "project.checkpoint",
            "project.resource.rename",
            "project.resource.move",
            "project.resource.create",
            "project.resource.delete",
            "project.resource.restore",
            "project.resource.duplicate",
            "project.resource.import",
            "project.resource.set_entrypoint",
            "project.settings.edit",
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
        for (id, path) in [
            (asset, "Blueprints/Main.bin"),
            (other, "Blueprints/Other.bin"),
        ] {
            catalog.assets.insert(
                id,
                AssetRecord {
                    id,
                    kind: AssetKind::Binary,
                    path: AssetPath::new(path).unwrap(),
                    display_name: path.into(),
                    tags: Default::default(),
                    current_revision: None,
                    created_at: now,
                    updated_at: now,
                },
            );
        }
        let storage = MemoryStorage::default();
        storage
            .write_atomic(
                &VirtualPath::new(StorageScheme::Project, "project.json").unwrap(),
                &serde_json::to_vec(&ProjectManifest::new(project, "Accepted catalog")).unwrap(),
                &OperationContext::default(),
            )
            .unwrap();
        let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        for (id, bytes) in [(asset, b"0".as_slice()), (other, b"7".as_slice())] {
            state.working_copies.insert(
                id,
                crate::ProjectWorkingCopy {
                    domain: "test.catalog".into(),
                    revision: 0,
                    bytes: bytes.to_vec().into(),
                    dirty: true,
                },
            );
        }
        let mut session = ProjectResourceSession::create(
            storage,
            state,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(11_100_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        session.register_domain_adapter(Arc::new(Counter)).unwrap();
        session
            .register_entrypoint_policy(ProjectEntrypointPolicy {
                role: "main".into(),
                allowed_kinds: [AssetKind::Binary].into(),
            })
            .unwrap();
        let mut f = Self {
            session,
            ids,
            principal,
            asset,
            other,
        };
        let save = f.request(ProjectCommand::SaveAll);
        assert_eq!(
            f.session.execute(&save).await.status,
            ProjectCommandStatus::Applied
        );
        f
    }
    fn request(&mut self, command: ProjectCommand) -> ProjectCommandRequest {
        ProjectCommandRequest {
            command_id: self.ids.generate(),
            expected_revision: self.session.revision(),
            principal: self.principal.clone(),
            label: "Accepted catalog regression".into(),
            merge_key: None,
            dry_run: false,
            command,
        }
    }
    async fn accept(&mut self, command: ProjectCommand) -> crate::ProjectSessionEditResult {
        let command = self.request(command);
        let result = self
            .session
            .accept_in_session(&crate::ProjectSessionEditRequest {
                expected: self.session.edit_cursor(),
                command,
            })
            .await;
        assert_eq!(
            result.status,
            crate::ProjectSessionEditStatus::AcceptedInSession,
            "{:?}",
            result.diagnostics
        );
        result
    }
    async fn edit(&mut self, value: i64) {
        let command = ProjectCommand::ApplySemanticAction {
            asset: self.asset,
            request: SemanticActionRequest {
                request_id: self.ids.generate(),
                target: SemanticRef::persistent(
                    "test.catalog".parse().unwrap(),
                    *self.asset.as_raw(),
                ),
                operation: "test.set".parse().unwrap(),
                arguments: [("test.value".parse().unwrap(), SemanticValue::Integer(value))].into(),
                expected_revision: Some(self.session.state.working_copies[&self.asset].revision),
                dry_run: false,
            },
        };
        self.accept(command).await;
    }
    async fn save(&mut self) {
        let command = self.request(ProjectCommand::SaveAll);
        let cursor = self.session.edit_cursor();
        let result = self.session.save_all_in_session(&command, cursor).await;
        assert_eq!(
            result.command.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            result.command.diagnostics
        );
    }
    fn head(&self) -> Vec<u8> {
        self.session
            .storage()
            .read(
                &VirtualPath::new(
                    StorageScheme::Project,
                    crate::publication::PROJECT_HEAD_PATH,
                )
                .unwrap(),
                &OperationContext::default(),
            )
            .unwrap()
    }
    async fn recover(&mut self) -> Session {
        self.session.flush_recovery().await.unwrap();
        assert!(!self.session.recovery_disabled);
        let paths = self
            .session
            .recovery_candidates()
            .await
            .unwrap()
            .into_iter()
            .find(|c| c.base_matches_current_head)
            .unwrap()
            .paths;
        let storage = std::mem::replace(
            &mut self.session.storage,
            crate::project_storage_host::ProjectStorageHost::new(MemoryStorage::default()),
        )
        .try_into_inner()
        .unwrap_or_else(|_| panic!("reopen fixture must exclusively own its original storage"));
        let mut reopened = ProjectResourceSession::open(
            storage,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(11_200_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        reopened.register_domain_adapter(Arc::new(Counter)).unwrap();
        reopened
            .register_entrypoint_policy(ProjectEntrypointPolicy {
                role: "main".into(),
                allowed_kinds: [AssetKind::Binary].into(),
            })
            .unwrap();
        reopened
            .restore_recovery_segments(&self.principal, &paths)
            .await
            .unwrap();
        assert_eq!(reopened.state, self.session.state);
        assert_eq!(histories(&reopened), histories(&self.session));
        assert_eq!(reopened.edit_cursor(), self.session.edit_cursor());
        assert_eq!(
            reopened.saved_through_seq(),
            self.session.saved_through_seq()
        );
        reopened
    }
}
fn histories(
    s: &Session,
) -> (
    Vec<crate::session_recovery::RecoveryHistoryRecord>,
    Vec<crate::session_recovery::RecoveryHistoryRecord>,
) {
    let (undo, redo) = s.history.entries_for_backup();
    (
        undo.iter().map(ProjectChangeSet::recovery_record).collect(),
        redo.iter().map(ProjectChangeSet::recovery_record).collect(),
    )
}

#[test]
fn checkpoint_only_accepted_root_is_dirty_and_cannot_be_lost_by_reload() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let storage = std::mem::replace(
            &mut f.session.storage,
            crate::project_storage_host::ProjectStorageHost::new(MemoryStorage::default()),
        )
        .try_into_inner()
        .unwrap_or_else(|_| panic!("reopen fixture must exclusively own its original storage"));
        f.session = ProjectResourceSession::open(
            storage,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(11_300_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        f.session
            .register_domain_adapter(Arc::new(Counter))
            .unwrap();
        assert!(!f.session.history.can_undo());
        assert!(
            f.session
                .state
                .working_copies
                .values()
                .all(|copy| !copy.dirty)
        );
        f.accept(ProjectCommand::CreateCheckpoint {
            message: "Only pending metadata".into(),
        })
        .await;
        let state = f.session.state.clone();
        let cursor = f.session.edit_cursor();
        assert!(f.session.has_uncommitted_changes());
        assert!(matches!(
            f.session.reload_from_storage().await,
            Err(ProjectResourceSessionError::DirtyExternalReload)
        ));
        assert_eq!(f.session.state, state);
        assert_eq!(f.session.edit_cursor(), cursor);
        let history = histories(&f.session);
        f.save().await;
        assert_eq!(histories(&f.session), history);
        assert_eq!(
            f.session.state.catalog.checkpoints,
            state.catalog.checkpoints
        );
    });
}

#[test]
fn accepted_checkpoint_keeps_saved_versions_dirty_body_and_both_history_stacks() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let saved = f.session.state.catalog.assets[&f.asset].current_revision;
        f.edit(123).await;
        f.edit(124).await;
        f.accept(ProjectCommand::Undo).await;
        let body = f.session.state.working_copies.clone();
        let history = histories(&f.session);
        let head = f.head();
        let published = f.session.revision();
        let accepted = f
            .accept(ProjectCommand::CreateCheckpoint {
                message: "Saved, not dirty author".into(),
            })
            .await;
        let [ProjectChange::CheckpointCreated { checkpoint }] = accepted.changes.as_slice() else {
            panic!("checkpoint diff missing")
        };
        assert_eq!(
            f.session.state.catalog.checkpoints[checkpoint]
                .revisions
                .get(&f.asset)
                .copied(),
            saved
        );
        assert_eq!(f.session.state.working_copies, body);
        assert_eq!(histories(&f.session), history);
        assert_eq!(f.head(), head);
        assert_eq!(accepted.published_revision, published);
        let mut reopened = f.recover().await;
        let undo = f.request(ProjectCommand::Undo);
        let result = reopened
            .accept_in_session(&crate::ProjectSessionEditRequest {
                command: undo,
                expected: reopened.edit_cursor(),
            })
            .await;
        assert_eq!(
            result.status,
            crate::ProjectSessionEditStatus::AcceptedInSession
        );
        assert!(reopened.state.catalog.checkpoints.contains_key(checkpoint));
    });
}

#[test]
fn accepted_rename_move_entrypoint_and_create_use_true_diff_and_recover_without_changing_bodies() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.edit(123).await;
        let copies = f.session.state.working_copies.clone();
        let head = f.head();
        let renamed = f
            .accept(ProjectCommand::RenameEntry {
                target: crate::ProjectEntryRef::Asset { id: f.asset },
                name: "Renamed.bin".into(),
            })
            .await;
        assert!(!renamed.changes.is_empty());
        f.accept(ProjectCommand::CreateFolder {
            parent: crate::ProjectEntryRef::Project {
                id: f.session.state.catalog.project_id,
            },
            name: "Destination".into(),
        })
        .await;
        f.accept(ProjectCommand::MoveEntries {
            targets: vec![crate::ProjectEntryRef::Asset { id: f.asset }],
            destination: crate::ProjectEntryRef::Folder {
                path: AssetPath::new("Destination").unwrap(),
            },
        })
        .await;
        f.accept(ProjectCommand::SetEntrypoint {
            role: "main".into(),
            asset: Some(f.asset),
        })
        .await;
        f.accept(ProjectCommand::CreateAsset {
            parent: crate::ProjectEntryRef::Folder {
                path: AssetPath::new("Destination").unwrap(),
            },
            name: "New.bin".into(),
            kind: AssetKind::Binary,
        })
        .await;
        assert_eq!(f.session.state.working_copies, copies);
        assert_eq!(f.head(), head);
        assert_eq!(
            f.session.state.catalog.assets[&f.asset].path.as_str(),
            "Destination/Renamed.bin"
        );
        let mut recovered = f.recover().await;
        assert_eq!(recovered.state.entrypoints.get("main"), Some(&f.asset));
        let undo = f.request(ProjectCommand::Undo);
        assert_eq!(
            recovered
                .accept_in_session(&crate::ProjectSessionEditRequest {
                    expected: recovered.edit_cursor(),
                    command: undo
                })
                .await
                .status,
            crate::ProjectSessionEditStatus::AcceptedInSession
        );
    });
}

#[test]
fn accepted_settings_can_update_twice_then_publish_manifest_and_keep_save_undo_contract() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.edit(123).await;
        let hash = f.session.state.catalog.project_manifest_hash.unwrap();
        let other = f.session.state.working_copies[&f.other].clone();
        for name in ["First", "Second"] {
            let mut settings = super::super::settings::current_settings(&f.session.state);
            settings.name = name.into();
            settings.main = Some(f.asset);
            f.accept(ProjectCommand::UpdateProjectSettings {
                settings,
                expected_manifest: hash,
            })
            .await;
        }
        let view = f
            .session
            .query_project_settings(
                &f.principal,
                &ProjectSettingsQuery {
                    project: f.session.state.catalog.project_id,
                    expected_revision: f.session.revision(),
                },
            )
            .await
            .unwrap();
        assert_eq!(view.settings.name, "Second");
        assert!(view.external_settings.is_none());
        f.save().await;
        let (manifest, _) = super::super::settings::read_manifest(
            f.session.storage(),
            f.session.state.catalog.project_id,
        )
        .await
        .unwrap();
        assert_eq!(manifest.name, "Second");
        assert_eq!(manifest.settings().main, Some(f.asset));
        assert_eq!(f.session.state.working_copies[&f.other], other);
        f.accept(ProjectCommand::Undo).await;
        assert_eq!(
            f.session.state.working_copies[&f.asset].bytes.as_slice(),
            b"123"
        );
        assert!(f.session.state.working_copies[&f.asset].dirty);
        assert_eq!(f.session.state.catalog.project_name, "Second");
        f.accept(ProjectCommand::Undo).await;
        assert_eq!(f.session.state.catalog.project_name, "First");
        f.recover().await;
    });
}

#[test]
fn accepted_delete_restore_preserves_dirty_author_and_global_history_through_recovery() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.edit(123).await;
        let original = f.session.state.working_copies[&f.asset].clone();
        f.accept(ProjectCommand::DeleteEntries {
            targets: vec![crate::ProjectEntryRef::Asset { id: f.asset }],
        })
        .await;
        assert!(!f.session.state.catalog.assets.contains_key(&f.asset));
        f.accept(ProjectCommand::RestoreEntries {
            targets: vec![crate::ProjectEntryRef::Asset { id: f.asset }],
        })
        .await;
        assert_eq!(f.session.state.working_copies[&f.asset], original);
        f.recover().await;
    });
}

#[test]
fn frozen_save_keeps_later_rename_checkpoint_ids_and_metadata_only_save_history() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.edit(123).await;
        let old_saved = f.session.state.catalog.assets[&f.asset]
            .current_revision
            .unwrap();
        let request = f.request(ProjectCommand::SaveAll);
        let cursor = f.session.edit_cursor();
        let frozen = f
            .session
            .freeze_session_save(&request, cursor)
            .unwrap()
            .unwrap();
        f.accept(ProjectCommand::RenameEntry {
            target: crate::ProjectEntryRef::Asset { id: f.asset },
            name: "During.bin".into(),
        })
        .await;
        let cp = f
            .accept(ProjectCommand::CreateCheckpoint {
                message: "Original saved snapshot".into(),
            })
            .await;
        let [ProjectChange::CheckpointCreated { checkpoint }] = cp.changes.as_slice() else {
            panic!()
        };
        let mut frontier = f.session.ids.clone();
        let completed = frozen.publish(f.session.storage()).await;
        let saved = f.session.complete_session_save(completed);
        assert_eq!(
            saved.command.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            saved.command.diagnostics
        );
        assert_eq!(saved.saved_through, cursor);
        assert_eq!(f.session.edit_cursor(), cp.to);
        assert_eq!(
            f.session.state.catalog.assets[&f.asset].path.as_str(),
            "Blueprints/During.bin"
        );
        assert_eq!(
            f.session.state.catalog.checkpoints[checkpoint].revisions[&f.asset],
            old_saved
        );
        assert!(!f.session.state.working_copies[&f.asset].dirty);
        let mut actual = f.session.ids.clone();
        assert_eq!(
            frontier.generate::<crate::ProjectCommandId>(),
            actual.generate::<crate::ProjectCommandId>()
        );
        let mut recovered = f.recover().await;
        let before_history = histories(&recovered);
        let mut request = f.request(ProjectCommand::SaveAll);
        request.expected_revision = recovered.revision();
        let saved = recovered
            .save_all_in_session(&request, recovered.edit_cursor())
            .await;
        assert_eq!(
            saved.command.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            saved.command.diagnostics
        );
        assert_eq!(histories(&recovered), before_history);
        assert!(recovered.state.catalog.checkpoints.contains_key(checkpoint));
    });
}

#[test]
fn unsupported_versions_and_revoked_checkpoint_fail_without_losing_author_or_allocators() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.edit(123).await;
        let state = f.session.state.clone();
        let history = histories(&f.session);
        let cursor = f.session.edit_cursor();
        let mut ids = f.session.ids.clone();
        let next = ids.generate::<crate::ProjectCommandId>();
        let mut request = f.request(ProjectCommand::CreateCheckpoint {
            message: "Denied".into(),
        });
        request.principal = PrincipalContext::new(f.ids.generate());
        let result = f
            .session
            .accept_in_session(&crate::ProjectSessionEditRequest {
                expected: cursor,
                command: request,
            })
            .await;
        assert_eq!(result.status, crate::ProjectSessionEditStatus::Rejected);
        let checkpoint = f.ids.generate();
        let request = f.request(ProjectCommand::RestoreCheckpoint { checkpoint });
        let result = f
            .session
            .accept_in_session(&crate::ProjectSessionEditRequest {
                expected: cursor,
                command: request,
            })
            .await;
        assert_eq!(result.status, crate::ProjectSessionEditStatus::Unsupported);
        assert_eq!(f.session.state, state);
        assert_eq!(histories(&f.session), history);
        assert_eq!(f.session.edit_cursor(), cursor);
        let mut ids = f.session.ids.clone();
        assert_eq!(ids.generate::<crate::ProjectCommandId>(), next);
    });
}

#[test]
fn saved_publication_metadata_and_deleted_blob_stay_on_the_published_root_until_save() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.accept(ProjectCommand::SetEntrypoint {
            role: "main".into(),
            asset: Some(f.asset),
        })
        .await;
        f.save().await;
        let project = f.session.state.catalog.project_id;
        let expected = f.session.revision();
        let baseline = f
            .session
            .saved_publication_snapshot(&f.principal, project, expected)
            .await
            .unwrap();
        let saved_asset = baseline.catalog.assets[&f.asset].clone();
        let head = f.head();
        f.accept(ProjectCommand::SetEntrypoint {
            role: "main".into(),
            asset: Some(f.other),
        })
        .await;
        f.accept(ProjectCommand::RenameEntry {
            target: ProjectEntryRef::Asset { id: f.asset },
            name: "Unsaved.bin".into(),
        })
        .await;
        f.accept(ProjectCommand::CreateFolder {
            parent: ProjectEntryRef::Project { id: project },
            name: "Unsaved".into(),
        })
        .await;
        f.accept(ProjectCommand::MoveEntries {
            targets: vec![ProjectEntryRef::Asset { id: f.asset }],
            destination: ProjectEntryRef::Folder {
                path: AssetPath::new("Unsaved").unwrap(),
            },
        })
        .await;
        f.accept(ProjectCommand::CreateAsset {
            parent: ProjectEntryRef::Folder {
                path: AssetPath::new("Unsaved").unwrap(),
            },
            name: "Created.bin".into(),
            kind: AssetKind::Binary,
        })
        .await;
        f.accept(ProjectCommand::DeleteEntries {
            targets: vec![ProjectEntryRef::Asset { id: f.asset }],
        })
        .await;
        let state = f.session.state.clone();
        let history = f.session.history_state();
        let cursor = f.session.edit_cursor();
        let mut query = crate::ProjectAssetQuery::new(project);
        query.limit = 1;
        let mut saved_assets = Vec::new();
        loop {
            let page = f
                .session
                .query_saved_assets(&f.principal, &query)
                .await
                .unwrap();
            assert!(page.assets.len() <= 1);
            saved_assets.extend(page.assets);
            query.cursor = page.next_cursor;
            if query.cursor.is_none() {
                break;
            }
        }
        assert_eq!(saved_assets.len(), baseline.catalog.assets.len());
        let entry = saved_assets
            .iter()
            .find(|entry| entry.asset == f.asset)
            .unwrap();
        assert_eq!(entry.relative_path, saved_asset.path);
        assert_eq!(entry.display_name, saved_asset.display_name);
        assert!(
            !saved_assets
                .iter()
                .any(|entry| entry.relative_path.as_str().contains("Unsaved"))
        );
        let saved_main = f
            .session
            .query_saved_entrypoint(
                &f.principal,
                &crate::ProjectEntrypointQuery {
                    project,
                    expected_revision: expected,
                    role: "main".into(),
                },
            )
            .await
            .unwrap();
        assert_eq!(saved_main.entry.unwrap().asset, f.asset);
        let domain = f
            .session
            .query_saved_domain(&f.principal, &crate::ProjectDomainQuery::new(f.asset))
            .await
            .unwrap();
        assert_eq!(domain.snapshot.nodes[0].label, "first:0");
        assert!(domain.read_only);
        assert!(!domain.dirty);
        let frozen = f
            .session
            .saved_publication_snapshot(&f.principal, project, expected)
            .await
            .unwrap();
        assert_eq!(frozen.catalog, baseline.catalog);
        assert_eq!(frozen.entrypoints, baseline.entrypoints);
        assert_eq!(frozen.entrypoints["main"], f.asset);
        let request = crate::ProjectResourceBlobRequest {
            project,
            asset: f.asset,
            revision: saved_asset.current_revision.unwrap(),
            role: "content".into(),
            max_bytes: 1024,
            expected_project_revision: Some(expected),
        };
        assert_eq!(
            f.session
                .read_saved_publication_blob(&f.principal, &request, &OperationContext::default())
                .await
                .unwrap()
                .bytes,
            b"0"
        );
        assert!(
            f.session
                .read_resource_blob(&f.principal, &request, &OperationContext::default())
                .await
                .is_err()
        );
        assert_eq!(f.session.state, state);
        assert_eq!(f.session.history_state(), history);
        assert_eq!(f.session.edit_cursor(), cursor);
        assert_eq!(f.head(), head);
        f.save().await;
        let saved = f
            .session
            .saved_publication_snapshot(&f.principal, project, f.session.revision())
            .await
            .unwrap();
        assert_eq!(saved.entrypoints["main"], f.other);
        assert!(!saved.catalog.assets.contains_key(&f.asset));
        assert!(
            saved
                .catalog
                .assets
                .values()
                .any(|asset| asset.path.as_str() == "Unsaved/Created.bin")
        );
        assert!(
            f.session
                .saved_publication_snapshot(&f.principal, project, expected)
                .await
                .is_err()
        );
    });
}

#[test]
fn saved_publication_uses_current_asset_permission_and_preserves_cancellation() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.accept(ProjectCommand::RenameEntry {
            target: ProjectEntryRef::Asset { id: f.asset },
            name: "Unsaved.bin".into(),
        })
        .await;
        let snapshot = f
            .session
            .saved_publication_snapshot(
                &f.principal,
                f.session.state.catalog.project_id,
                f.session.revision(),
            )
            .await
            .unwrap();
        let request = crate::ProjectResourceBlobRequest {
            project: snapshot.catalog.project_id,
            asset: f.asset,
            revision: snapshot.catalog.assets[&f.asset].current_revision.unwrap(),
            role: "content".into(),
            max_bytes: 1024,
            expected_project_revision: Some(f.session.revision()),
        };
        assert!(
            f.session
                .read_saved_publication_blob(&f.principal, &request, &OperationContext::default())
                .await
                .is_ok()
        );
        // Simulate the trusted authority receiving a current permission revocation;
        // the preserved Published catalog still contains the original Allow.
        f.session
            .state
            .catalog
            .policies
            .insert(PolicyRule::new(
                f.ids.generate(),
                SubjectSelector::Principal(f.principal.principal()),
                "asset.view".parse().unwrap(),
                db::asset_scope(&f.session.state.catalog, f.asset).unwrap(),
                Effect::Deny,
            ))
            .unwrap();
        let error = f
            .session
            .read_saved_publication_blob(&f.principal, &request, &OperationContext::default())
            .await
            .unwrap_err();
        assert_eq!(
            error.code(),
            crate::ProjectSessionErrorCode::PermissionDenied
        );
        let cancelled = OperationContext::default();
        cancelled.cancellation.cancel();
        assert_eq!(
            f.session
                .read_saved_publication_blob(&f.principal, &request, &cancelled)
                .await
                .unwrap_err()
                .code(),
            crate::ProjectSessionErrorCode::Cancelled
        );
    });
}

#[test]
fn saved_domain_pages_ignore_retained_author_edits_and_bind_source_and_current_policy() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.accept(ProjectCommand::SetEntrypoint {
            role: "main".into(),
            asset: Some(f.asset),
        })
        .await;
        f.save().await;
        f.edit(42).await;
        let project = f.session.state.catalog.project_id;
        let mut query = crate::ProjectDomainQuery::new(f.asset);
        query.query.limit = Some(1);
        let before = f.session.state.clone();
        let published = f.session.saved_publication_state().clone();
        let history = f.session.history_state();
        let cursor = f.session.edit_cursor();
        let head = f.head();
        let author = f.session.query_domain(&f.principal, &query).await.unwrap();
        assert_eq!(author.snapshot.nodes[0].label, "first:42");
        assert!(author.dirty);
        let first = f
            .session
            .query_saved_domain(&f.principal, &query)
            .await
            .unwrap();
        assert_eq!(first.snapshot.nodes[0].label, "first:0");
        assert!(!first.dirty);
        assert!(first.read_only);
        query.query.cursor = first.snapshot.next_cursor;
        assert!(query.query.cursor.is_some());
        let second = f
            .session
            .query_saved_domain(&f.principal, &query)
            .await
            .unwrap();
        assert_eq!(second.snapshot.nodes[0].label, "second:0");
        assert_eq!(
            f.session
                .query_domain(&f.principal, &query)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::RevisionConflict
        );
        assert_eq!(f.session.state, before);
        assert_eq!(f.session.saved_publication_state(), &published);
        assert_eq!(f.session.history_state(), history);
        assert_eq!(f.session.edit_cursor(), cursor);
        assert_eq!(f.head(), head);
        // A policy change affecting another asset also expires a continuation,
        // even when document bytes, owner rights and published revision stay put.
        f.session
            .state
            .catalog
            .policies
            .insert(PolicyRule::new(
                f.ids.generate(),
                SubjectSelector::Principal(f.principal.principal()),
                "asset.view".parse().unwrap(),
                db::asset_scope(&f.session.state.catalog, f.other).unwrap(),
                Effect::Deny,
            ))
            .unwrap();
        assert_eq!(
            f.session
                .query_saved_domain(&f.principal, &query)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::RevisionConflict
        );
        f.session
            .state
            .catalog
            .policies
            .insert(PolicyRule::new(
                f.ids.generate(),
                SubjectSelector::Principal(f.principal.principal()),
                "asset.view".parse().unwrap(),
                db::asset_scope(&f.session.state.catalog, f.asset).unwrap(),
                Effect::Deny,
            ))
            .unwrap();
        query.query.cursor = None;
        assert_eq!(
            f.session
                .query_saved_domain(&f.principal, &query)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::PermissionDenied
        );
        assert_eq!(
            f.session
                .query_saved_entrypoint(
                    &f.principal,
                    &crate::ProjectEntrypointQuery {
                        project,
                        expected_revision: f.session.revision(),
                        role: "main".into(),
                    }
                )
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::PermissionDenied
        );
        assert!(
            f.session
                .query_saved_assets(&f.principal, &crate::ProjectAssetQuery::new(project))
                .await
                .unwrap()
                .assets
                .is_empty()
        );
    });
}

#[test]
fn saved_and_author_domain_cursors_are_distinct_even_for_identical_readonly_images() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let mut session = ProjectResourceSession::open(
            crate::staging::BorrowedStorage(f.session.storage()),
            ProjectAccessMode::ReadOnly,
            SequenceIdGenerator::new(99_100_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        session.register_domain_adapter(Arc::new(Counter)).unwrap();
        let mut query = crate::ProjectDomainQuery::new(f.asset);
        query.query.limit = Some(1);
        let author = session.query_domain(&f.principal, &query).await.unwrap();
        let saved = session
            .query_saved_domain(&f.principal, &query)
            .await
            .unwrap();
        assert_eq!(author.snapshot.nodes, saved.snapshot.nodes);
        assert_eq!(author.document_revision, saved.document_revision);
        assert_ne!(author.snapshot.next_cursor, saved.snapshot.next_cursor);
        query.query.cursor = saved.snapshot.next_cursor;
        assert_eq!(
            session
                .query_domain(&f.principal, &query)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::RevisionConflict
        );
    });
}

#[test]
fn readonly_queries_reject_same_revision_retained_author_replacement_and_reopen_uses_new_policy() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.accept(ProjectCommand::SetEntrypoint {
            role: "main".into(),
            asset: Some(f.asset),
        })
        .await;
        // Settings publication freezes main while retaining the dirty domain
        // author root. SaveAll publishes that root and does not retain it.
        f.edit(42).await;
        let save = f.request(ProjectCommand::SaveSettings);
        let saved = f
            .session
            .save_settings_in_session(&save, f.session.edit_cursor())
            .await;
        assert_eq!(
            saved.command.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            saved.command.diagnostics
        );
        let mut reader = ProjectResourceSession::open(
            crate::staging::BorrowedStorage(f.session.storage()),
            ProjectAccessMode::ReadOnly,
            SequenceIdGenerator::new(99_200_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        reader.register_domain_adapter(Arc::new(Counter)).unwrap();
        let project = reader.state.catalog.project_id;
        let revision = reader.revision();
        assert!(
            reader
                .query_saved_domain(&f.principal, &crate::ProjectDomainQuery::new(f.asset))
                .await
                .is_ok()
        );
        let state = reader.state.clone();
        let history = reader.history_state();
        let cursor = reader.edit_cursor();
        let original_saved = reader.saved_publication_state().clone();
        let publisher = crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(
            f.session.storage(),
        ));
        let (old_head, _, catalog, session) = publisher
            .load_state_with_head_image()
            .await
            .unwrap()
            .unwrap();
        let mut header: serde_json::Value = serde_json::from_slice(&session).unwrap();
        let reference = header
            .get_mut("retained_author")
            .expect("save retains author root");
        let root_hash: db::BlobId = serde_json::from_value(reference["blob"].clone()).unwrap();
        let mut retained: serde_json::Value =
            serde_json::from_slice(&publisher.object(root_hash).await.unwrap()).unwrap();
        let mut current: ResourceCatalog =
            serde_json::from_value(retained["catalog"].clone()).unwrap();
        current
            .policies
            .insert(PolicyRule::new(
                f.ids.generate(),
                SubjectSelector::Principal(f.principal.principal()),
                "asset.view".parse().unwrap(),
                db::asset_scope(&current, f.asset).unwrap(),
                Effect::Deny,
            ))
            .unwrap();
        retained["catalog"] = serde_json::to_value(current).unwrap();
        let root_bytes = crate::publication::readable_json_bytes(&retained).unwrap();
        reference["blob"] =
            serde_json::to_value(publisher.store_object(&root_bytes).await.unwrap()).unwrap();
        reference["len"] = serde_json::json!(root_bytes.len());
        let new_session = crate::publication::readable_json_bytes(&header).unwrap();
        // Simulate an external same-generation metadata replacement. The
        // formal publisher correctly requires the generation to advance, so a
        // storage fault/external rewrite is injected directly at this boundary.
        let mut replaced_head = old_head.clone();
        replaced_head.session_hash = publisher.store_object(&new_session).await.unwrap();
        assert_eq!(db::BlobId::for_bytes(&catalog), old_head.catalog_hash);
        f.session
            .storage()
            .write_atomic(
                &VirtualPath::new(
                    StorageScheme::Project,
                    crate::publication::PROJECT_HEAD_PATH,
                )
                .unwrap(),
                &crate::publication::head_storage_bytes(&replaced_head).unwrap(),
                &OperationContext::default(),
            )
            .unwrap();
        let new_head = publisher.head().await.unwrap().unwrap();
        assert_eq!(new_head.generation, old_head.generation);
        assert_eq!(new_head.catalog_hash, old_head.catalog_hash);
        assert_ne!(new_head.session_hash, old_head.session_hash);
        let asset_query = crate::ProjectAssetQuery::new(project);
        assert_eq!(
            reader
                .query_assets(&f.principal, &asset_query)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::RevisionConflict
        );
        assert_eq!(
            reader
                .query_saved_assets(&f.principal, &asset_query)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::RevisionConflict
        );
        assert_eq!(
            reader
                .query_saved_domain(&f.principal, &crate::ProjectDomainQuery::new(f.asset))
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::RevisionConflict
        );
        assert_eq!(
            reader
                .query_saved_entrypoint(
                    &f.principal,
                    &crate::ProjectEntrypointQuery {
                        project,
                        expected_revision: revision,
                        role: "main".into(),
                    }
                )
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::RevisionConflict
        );
        assert_eq!(
            reader
                .authorize_local_location(&f.principal, project, revision)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::RevisionConflict
        );
        assert_eq!(reader.state, state);
        assert_eq!(reader.history_state(), history);
        assert_eq!(reader.edit_cursor(), cursor);
        assert_eq!(reader.saved_publication_state(), &original_saved);
        let mut reopened = ProjectResourceSession::open(
            crate::staging::BorrowedStorage(f.session.storage()),
            ProjectAccessMode::ReadOnly,
            SequenceIdGenerator::new(99_300_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        reopened.register_domain_adapter(Arc::new(Counter)).unwrap();
        assert_eq!(reopened.revision(), revision);
        assert_eq!(
            reopened
                .query_saved_domain(&f.principal, &crate::ProjectDomainQuery::new(f.asset))
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::PermissionDenied
        );
        assert!(
            !reopened
                .query_saved_assets(&f.principal, &asset_query)
                .await
                .unwrap()
                .assets
                .iter()
                .any(|entry| entry.asset == f.asset)
        );
    });
}
