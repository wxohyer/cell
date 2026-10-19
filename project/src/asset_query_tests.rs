use super::*;
use crate::{ProjectSessionCommandPort, ProjectSessionQueryPort};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, SubjectSelector};
use cell_storage::{MemoryStorage, OperationContext, Storage, VirtualPath};

type Session = ProjectResourceSession<MemoryStorage, SequenceIdGenerator>;
async fn fixture(count: usize) -> (Session, PrincipalContext, SequenceIdGenerator) {
    fixture_storage(count, MemoryStorage::default()).await
}
async fn fixture_storage<S: AsyncStorage>(
    count: usize,
    storage: S,
) -> (
    ProjectResourceSession<S, SequenceIdGenerator>,
    PrincipalContext,
    SequenceIdGenerator,
) {
    let mut ids = SequenceIdGenerator::new(9_500_000);
    let principal = PrincipalContext::new(ids.generate());
    let mut catalog = db::ResourceCatalog::new(ids.generate(), "query assets");
    for capability in ["asset.view", "project.resource.rename"] {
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
    for index in 0..count {
        let id = ids.generate();
        catalog.assets.insert(
            id,
            db::AssetRecord {
                id,
                kind: if index % 2 == 0 {
                    AssetKind::Binary
                } else {
                    AssetKind::Image
                },
                path: AssetPath::new(format!("folder/{index}.bin")).unwrap(),
                display_name: format!("visible-{index}"),
                tags: Default::default(),
                current_revision: None,
                created_at: now,
                updated_at: now,
            },
        );
    }
    let state = ProjectResourceState::new(catalog, Default::default()).unwrap();
    let session = ProjectResourceSession::create(
        storage,
        state,
        ProjectAccessMode::Writable,
        ids.clone(),
        db::HistoryLimits::default(),
    )
    .await
    .unwrap();
    (session, principal, ids)
}
fn request(session: &Session) -> ProjectAssetQuery {
    ProjectAssetQuery::new(session.state.catalog.project_id)
}
fn head(session: &Session) -> Vec<u8> {
    session
        .storage
        .read(
            &VirtualPath::new(StorageScheme::Project, ".cell/HEAD.json").unwrap(),
            &OperationContext::default(),
        )
        .unwrap()
}

#[test]
fn asset_query_pages_only_authorized_metadata_in_stable_order_without_side_effects() {
    pollster::block_on(async {
        let (mut s, p, mut ids) = fixture(6).await;
        let denied = *s.state.catalog.assets.keys().nth(1).unwrap();
        let mut policies = s.state.catalog.policies.clone();
        policies
            .insert(PolicyRule::new(
                ids.generate(),
                SubjectSelector::Principal(p.principal()),
                "asset.view".parse().unwrap(),
                db::asset_scope(&s.state.catalog, denied).unwrap(),
                Effect::Deny,
            ))
            .unwrap();
        s.replace_policies_from_trusted_host(policies)
            .await
            .unwrap();
        let before = s.state.clone();
        let h = head(&s);
        let history = s.history_state();
        let mut query = request(&s);
        query.limit = 2;
        let mut assets = vec![];
        loop {
            let page = s.query_assets(&p, &query).await.unwrap();
            let serialized = serde_json::to_string(&page).unwrap();
            assert!(!serialized.contains("visible-1"));
            assert!(!serialized.contains(&denied.to_string()));
            assert!(!serialized.contains("total"));
            assert!(page.assets.len() <= 2);
            assert_eq!(page.project_revision, s.revision);
            assets.extend(page.assets.into_iter().map(|entry| entry.asset));
            query.cursor = page.next_cursor;
            if query.cursor.is_none() {
                break;
            }
        }
        assert_eq!(
            assets,
            s.state
                .catalog
                .assets
                .keys()
                .filter(|id| **id != denied)
                .copied()
                .collect::<Vec<_>>()
        );
        assert_eq!(s.state, before);
        assert_eq!(head(&s), h);
        assert_eq!(s.history_state(), history);
        assert!(s.state.working_copies.is_empty());
        query.cursor = None;
        query.kinds = vec![AssetKind::Image];
        let page = s.query_assets(&p, &query).await.unwrap();
        assert!(
            page.assets
                .iter()
                .all(|entry| entry.kind == AssetKind::Image)
        );
        let stranger = PrincipalContext::new(ids.generate());
        query.kinds.clear();
        let page = s.query_assets(&stranger, &query).await.unwrap();
        assert!(page.assets.is_empty());
        assert!(page.next_cursor.is_none());
    });
}

#[test]
fn asset_query_cursor_binds_principal_filter_revision_policy_epoch_mode_and_session() {
    pollster::block_on(async {
        let (mut s, p, mut ids) = fixture(4).await;
        let mut query = request(&s);
        query.limit = 1;
        let page = s.query_assets(&p, &query).await.unwrap();
        query.cursor = page.next_cursor;
        assert!(query.cursor.is_some());
        let stranger = PrincipalContext::new(ids.generate());
        assert_eq!(
            s.query_assets(&stranger, &query).await.unwrap_err().code,
            ProjectErrorCode::RevisionConflict
        );
        let mut changed = query.clone();
        changed.kinds = vec![AssetKind::Binary];
        assert_eq!(
            s.query_assets(&p, &changed).await.unwrap_err().code,
            ProjectErrorCode::RevisionConflict
        );
        changed = query.clone();
        changed.limit = 2;
        assert_eq!(
            s.query_assets(&p, &changed).await.unwrap_err().code,
            ProjectErrorCode::RevisionConflict
        );
        changed = query.clone();
        changed.expected_revision = Some(ProjectRevision::new(999));
        assert_eq!(
            s.query_assets(&p, &changed).await.unwrap_err().code,
            ProjectErrorCode::RevisionConflict
        );
        s.access_mode = ProjectAccessMode::ReadOnly;
        assert_eq!(
            s.query_assets(&p, &query).await.unwrap_err().code,
            ProjectErrorCode::RevisionConflict
        );
        s.access_mode = ProjectAccessMode::Writable;
        // Even installation of exactly the same state at the same published revision retires cursors.
        s.install_state(s.state.clone(), s.revision);
        assert_eq!(
            s.query_assets(&p, &query).await.unwrap_err().code,
            ProjectErrorCode::RevisionConflict
        );
        query.cursor = None;
        query.cursor = s.query_assets(&p, &query).await.unwrap().next_cursor;
        let state = s.state.clone();
        let storage = s.into_storage();
        let mut reopened = Session::open(
            storage,
            ProjectAccessMode::Writable,
            ids.clone(),
            Default::default(),
        )
        .await
        .unwrap();
        assert_eq!(reopened.state, state);
        assert_eq!(
            reopened.query_assets(&p, &query).await.unwrap_err().code,
            ProjectErrorCode::RevisionConflict
        );
        query.cursor = None;
        query.cursor = reopened.query_assets(&p, &query).await.unwrap().next_cursor;
        let mut policies = reopened.state.catalog.policies.clone();
        policies
            .insert(PolicyRule::new(
                ids.generate(),
                SubjectSelector::Principal(p.principal()),
                "asset.view".parse().unwrap(),
                db::project_scope(&reopened.state.catalog).unwrap(),
                Effect::Deny,
            ))
            .unwrap();
        reopened
            .replace_policies_from_trusted_host(policies)
            .await
            .unwrap();
        assert_eq!(
            reopened.query_assets(&p, &query).await.unwrap_err().code,
            ProjectErrorCode::RevisionConflict
        );
    });
}

#[test]
fn asset_query_protocol_recovery_and_input_budgets_reject_without_changes() {
    pollster::block_on(async {
        let (mut s, p, mut ids) = fixture(2).await;
        let original = request(&s);
        let before = s.state.clone();
        let h = head(&s);
        for mode in 0..8 {
            let mut q = original.clone();
            let expected = match mode {
                0 => {
                    q.schema_version += 1;
                    ProjectErrorCode::Unsupported
                }
                1 => {
                    q.project = ids.generate();
                    ProjectErrorCode::InvalidTarget
                }
                2 => {
                    q.limit = 0;
                    ProjectErrorCode::BudgetExceeded
                }
                3 => {
                    q.limit = ASSET_QUERY_MAX_LIMIT + 1;
                    ProjectErrorCode::BudgetExceeded
                }
                4 => {
                    q.cursor = Some("x".repeat(MAX_CURSOR_BYTES + 1));
                    ProjectErrorCode::BudgetExceeded
                }
                5 => {
                    q.cursor = Some("{}".into());
                    ProjectErrorCode::InvalidRequest
                }
                6 => {
                    q.kinds = vec![AssetKind::Binary; MAX_KINDS + 1];
                    ProjectErrorCode::BudgetExceeded
                }
                _ => {
                    q.kinds = vec![AssetKind::Custom("x".repeat(129))];
                    ProjectErrorCode::BudgetExceeded
                }
            };
            assert_eq!(
                s.query_assets(&p, &q).await.unwrap_err().code,
                expected,
                "mode={mode}"
            );
        }
        s.recovery_required = true;
        assert_eq!(
            s.query_assets(&p, &original).await.unwrap_err().code,
            ProjectErrorCode::RecoveryRequired
        );
        assert_eq!(s.state, before);
        assert_eq!(head(&s), h);
    });
}

#[test]
fn asset_query_response_scan_and_policy_work_budgets_are_bounded() {
    pollster::block_on(async {
        let (mut s, p, mut ids) = fixture(2).await;
        let q = request(&s);
        let first = *s.state.catalog.assets.keys().next().unwrap();
        s.state.catalog.assets.get_mut(&first).unwrap().display_name =
            "\n".repeat(ASSET_QUERY_MAX_BYTES);
        assert_eq!(
            s.asset_page(&p, &q, false).unwrap_err().code,
            ProjectErrorCode::BudgetExceeded
        );
        // Unauthorized oversized names never get encoded or returned.
        let stranger = PrincipalContext::new(ids.generate());
        assert!(
            s.asset_page(&stranger, &q, false)
                .unwrap()
                .assets
                .is_empty()
        );
        for record in s.state.catalog.assets.values_mut() {
            record.display_name = "x".repeat(ASSET_QUERY_MAX_BYTES / 2 + 1);
        }
        let first_page = s.asset_page(&p, &q, false).unwrap();
        assert_eq!(first_page.assets.len(), 1);
        assert!(first_page.next_cursor.is_some());
        assert!(serde_json::to_vec(&first_page).unwrap().len() <= ASSET_QUERY_MAX_BYTES);
        let second_page = s
            .asset_page(
                &p,
                &ProjectAssetQuery {
                    cursor: first_page.next_cursor,
                    ..q.clone()
                },
                false,
            )
            .unwrap();
        assert_eq!(second_page.assets.len(), 1);
        assert!(second_page.next_cursor.is_none());
        for record in s.state.catalog.assets.values_mut() {
            record.display_name = "ok".into();
        }
        s.state.catalog.assets.get_mut(&first).unwrap().display_name = "ok".into();
        let template = s.state.catalog.assets[&first].clone();
        while s.state.catalog.assets.len() <= ASSET_QUERY_MAX_SCANNED {
            let id = ids.generate();
            let mut record = template.clone();
            record.id = id;
            s.state.catalog.assets.insert(id, record);
        }
        assert_eq!(
            s.asset_page(&stranger, &q, false).unwrap_err().code,
            ProjectErrorCode::BudgetExceeded
        );
        // Below the asset-count limit, the product of scan and policy work is bounded too.
        while s.state.catalog.assets.len() > 40_001 {
            s.state.catalog.assets.pop_last();
        }
        for _ in 0..100 {
            s.state
                .catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(p.principal()),
                    "asset.view".parse().unwrap(),
                    db::project_scope(&s.state.catalog).unwrap(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        assert_eq!(
            s.asset_page(&stranger, &q, false).unwrap_err().code,
            ProjectErrorCode::BudgetExceeded
        );
    });
}

#[test]
fn asset_query_read_only_session_can_enumerate_and_prepared_requirements_are_observation_only() {
    pollster::block_on(async {
        let (mut s, p, mut ids) = fixture(2).await;
        let q = request(&s);
        let id = *s.state.catalog.assets.keys().next().unwrap();
        let command = ProjectCommandRequest {
            command_id: ids.generate(),
            expected_revision: s.revision,
            principal: p.clone(),
            label: "rename".into(),
            merge_key: None,
            dry_run: false,
            command: ProjectCommand::RenameEntry {
                target: crate::ProjectEntryRef::Asset { id },
                name: "renamed.bin".into(),
            },
        };
        // Local high-level plans preserve all of the lower-level authorization requirements.
        let low = s.prepare_command(&command).await.unwrap();
        let requirements = low.authorization_requirements().to_vec();
        let affected = low.affected_assets().to_vec();
        // Sequence-ID plans cannot be wrapped by the System-ID Host wrapper, so the wrapper's
        // local requirements accessor is exercised by the Desktop port test below.
        assert!(!requirements.is_empty());
        assert_eq!(affected, vec![id]);
        let before = s.state.clone();
        s.access_mode = ProjectAccessMode::ReadOnly;
        assert_eq!(s.query_assets(&p, &q).await.unwrap().assets.len(), 2);
        assert_eq!(s.state, before);
        assert_eq!(
            s.apply_prepared(low).await.status,
            ProjectCommandStatus::Rejected
        );
        let remote = crate::ProjectPreparedCommand {
            preview: crate::ProjectCommandPreview {
                command_id: ids.generate(),
                expected_revision: s.revision,
                changes: vec![],
                affected_assets: vec![id],
                imported_assets: Default::default(),
                semantic_mapping: Vec::new(),
            },
            body: crate::prepared::PreparedCommandBody::Remote {
                session: "test".into(),
                token: "opaque".into(),
                binding: BlobId::for_bytes(b"test"),
            },
        };
        assert_eq!(
            remote.authorization_requirements().unwrap_err().code(),
            crate::ProjectSessionErrorCode::Unsupported
        );
        assert_eq!(remote.affected_assets(), &[id]);
    });
}

struct TrustedOnly;
impl ProjectSessionQueryPort for TrustedOnly {
    fn manifest(&self) -> &db::ProjectManifest {
        panic!("no trusted metadata fallback")
    }
    fn current_explorer_snapshot(
        &self,
    ) -> Result<crate::ProjectExplorerSnapshot, crate::ProjectSessionPortError> {
        panic!("no trusted Explorer fallback")
    }
    fn history_state(&self) -> Result<ProjectHistoryState, crate::ProjectSessionPortError> {
        panic!("no history fallback")
    }
    fn current_catalog(&self) -> Result<db::ResourceCatalog, crate::ProjectSessionPortError> {
        panic!("no trusted Catalog fallback")
    }
}
impl ProjectSessionCommandPort for TrustedOnly {
    fn execute_command<'a>(
        &'a self,
        _: ProjectCommand,
        _: String,
    ) -> crate::ProjectSessionFuture<'a, ProjectCommandResult> {
        panic!("no unbound execute fallback")
    }
}
#[test]
fn asset_query_and_bound_execute_default_to_unsupported_without_trusted_fallback() {
    pollster::block_on(async {
        let mut ids = SequenceIdGenerator::new(991_000);
        assert_eq!(
            TrustedOnly
                .query_assets(ProjectAssetQuery::new(ids.generate()))
                .await
                .unwrap_err()
                .code(),
            crate::ProjectSessionErrorCode::Unsupported
        );
        assert_eq!(
            TrustedOnly
                .execute_command_at_revision(
                    ProjectCommand::Undo,
                    "Undo".into(),
                    ProjectRevision::INITIAL
                )
                .await
                .unwrap_err()
                .code(),
            crate::ProjectSessionErrorCode::Unsupported
        );
    });
}

#[test]
fn asset_metadata_authorizes_before_existence_and_binds_original_project_revision() {
    pollster::block_on(async {
        let (mut session, principal, mut ids) = fixture(2).await;
        let asset = *session.state.catalog.assets.keys().next().unwrap();
        let project = session.state.catalog.project_id;
        let revision = session.revision;
        let before = session.state.clone();
        let history = session.history_state();
        let image = head(&session);
        let metadata = session
            .read_asset_metadata(&principal, project, asset, revision)
            .await
            .unwrap();
        assert_eq!(metadata.asset, asset);
        assert_eq!(
            metadata.display_name,
            before.catalog.assets[&asset].display_name
        );
        assert_eq!(session.state, before);
        assert_eq!(session.history_state(), history);
        assert_eq!(head(&session), image);
        let stranger = PrincipalContext::new(ids.generate());
        for target in [asset, ids.generate()] {
            assert_eq!(
                session
                    .read_asset_metadata(&stranger, project, target, revision)
                    .await
                    .unwrap_err()
                    .code,
                ProjectErrorCode::PermissionDenied
            );
        }
        assert_eq!(
            session
                .read_asset_metadata(&principal, ids.generate(), asset, revision)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::InvalidTarget
        );
        assert_eq!(
            session
                .read_asset_metadata(&principal, project, asset, ProjectRevision::new(999))
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::RevisionConflict
        );
        session.access_mode = ProjectAccessMode::ReadOnly;
        assert_eq!(
            session
                .read_asset_metadata(&principal, project, asset, revision)
                .await
                .unwrap()
                .asset,
            asset
        );
    });
}

#[derive(Clone, Default)]
struct MetadataBatchProbe {
    inner: std::sync::Arc<MemoryStorage>,
    reads: std::sync::Arc<std::sync::Mutex<std::collections::BTreeMap<String, usize>>>,
    writes: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    hook: std::sync::Arc<std::sync::Mutex<Option<MetadataBatchReadFault>>>,
}
struct MetadataBatchReadFault {
    trigger: VirtualPath,
    target: VirtualPath,
    bytes: Vec<u8>,
}
impl Storage for MetadataBatchProbe {
    fn capabilities(
        &self,
        s: StorageScheme,
    ) -> Result<cell_storage::StorageCapabilities, cell_storage::StorageError> {
        self.inner.capabilities(s)
    }
    fn read(
        &self,
        p: &VirtualPath,
        c: &OperationContext,
    ) -> Result<Vec<u8>, cell_storage::StorageError> {
        *self
            .reads
            .lock()
            .unwrap()
            .entry(p.path().to_string())
            .or_default() += 1;
        let bytes = self.inner.read(p, c)?;
        let mut hook = self.hook.lock().unwrap();
        if hook.as_ref().is_some_and(|fault| &fault.trigger == p) {
            let fault = hook.take().unwrap();
            self.inner.write_atomic(&fault.target, &fault.bytes, c)?;
        }
        Ok(bytes)
    }
    fn read_range(
        &self,
        p: &VirtualPath,
        r: cell_storage::ByteRange,
        c: &OperationContext,
    ) -> Result<Vec<u8>, cell_storage::StorageError> {
        self.inner.read_range(p, r, c)
    }
    fn write_atomic(
        &self,
        p: &VirtualPath,
        b: &[u8],
        c: &OperationContext,
    ) -> Result<(), cell_storage::StorageError> {
        self.writes
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.inner.write_atomic(p, b, c)
    }
    fn apply_batch_atomic(
        &self,
        m: &[cell_storage::StorageMutation],
        c: &OperationContext,
    ) -> Result<(), cell_storage::StorageError> {
        self.writes
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.inner.apply_batch_atomic(m, c)
    }
    fn metadata(
        &self,
        p: &VirtualPath,
    ) -> Result<cell_storage::StorageMetadata, cell_storage::StorageError> {
        self.inner.metadata(p)
    }
    fn list(
        &self,
        p: &VirtualPath,
    ) -> Result<Vec<cell_storage::StorageMetadata>, cell_storage::StorageError> {
        self.inner.list(p)
    }
    fn copy(
        &self,
        a: &VirtualPath,
        b: &VirtualPath,
        c: &OperationContext,
    ) -> Result<(), cell_storage::StorageError> {
        self.inner.copy(a, b, c)
    }
    fn move_path(
        &self,
        a: &VirtualPath,
        b: &VirtualPath,
        c: &OperationContext,
    ) -> Result<(), cell_storage::StorageError> {
        self.inner.move_path(a, b, c)
    }
    fn remove(&self, p: &VirtualPath) -> Result<(), cell_storage::StorageError> {
        self.inner.remove(p)
    }
    fn flush(&self, s: StorageScheme) -> Result<(), cell_storage::StorageError> {
        self.inner.flush(s)
    }
}

#[test]
fn metadata_batch_reads_one_catalog_for_full_4096_closure_without_side_effects() {
    pollster::block_on(async {
        let (s, p, _) = fixture_storage(4096, MetadataBatchProbe::default()).await;
        let before = s.state.clone();
        let history = s.history_state();
        let assets = s.state.catalog.assets.keys().copied().collect::<Vec<_>>();
        s.storage.reads.lock().unwrap().clear();
        s.storage
            .writes
            .store(0, std::sync::atomic::Ordering::SeqCst);
        let entries = s
            .read_asset_metadata_batch(&p, s.state.catalog.project_id, &assets, s.revision)
            .await
            .unwrap();
        assert_eq!(entries.len(), 4096);
        for (entry, id) in entries.iter().zip(&assets) {
            let record = &before.catalog.assets[id];
            assert_eq!(entry.asset, *id);
            assert_eq!(entry.kind, record.kind);
            assert_eq!(entry.relative_path, record.path);
            assert_eq!(entry.saved_revision, record.current_revision);
        }
        let reads = s.storage.reads.lock().unwrap();
        let object_reads = reads
            .iter()
            .filter(|(path, _)| path.starts_with(".cell/publication/objects/"))
            .map(|(_, count)| *count)
            .sum::<usize>();
        assert_eq!(
            object_reads, 2,
            "one catalog and one session, not 2N complete publications"
        );
        assert_eq!(reads[".cell/HEAD.json"], 2, "initial plus final Head image");
        assert_eq!(
            s.storage.writes.load(std::sync::atomic::Ordering::SeqCst),
            0
        );
        assert_eq!(s.state, before);
        assert_eq!(s.history_state(), history);
    });
}

#[test]
fn metadata_batch_rejects_empty_duplicate_over_budget_missing_denied_revision_and_recovery() {
    pollster::block_on(async {
        let (mut s, p, mut ids) = fixture_storage(3, MetadataBatchProbe::default()).await;
        let assets = s.state.catalog.assets.keys().copied().collect::<Vec<_>>();
        let project = s.state.catalog.project_id;
        let revision = s.revision;
        let before = s.state.clone();
        let history = s.history_state();
        for (group, code) in [
            (vec![], ProjectErrorCode::InvalidRequest),
            (vec![assets[0], assets[0]], ProjectErrorCode::InvalidRequest),
            (vec![assets[0]; 4097], ProjectErrorCode::BudgetExceeded),
            (
                vec![assets[0], ids.generate()],
                ProjectErrorCode::TargetNotFound,
            ),
        ] {
            assert_eq!(
                s.read_asset_metadata_batch(&p, project, &group, revision)
                    .await
                    .unwrap_err()
                    .code,
                code
            );
        }
        assert_eq!(
            s.read_asset_metadata_batch(&p, ids.generate(), &assets, revision)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::InvalidTarget
        );
        assert_eq!(
            s.read_asset_metadata_batch(&p, project, &assets, ProjectRevision::new(999))
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::RevisionConflict
        );
        s.recovery_required = true;
        assert_eq!(
            s.read_asset_metadata_batch(&p, project, &assets, revision)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::RecoveryRequired
        );
        s.recovery_required = false;
        s.state.catalog.assets.remove(&assets[1]);
        assert_eq!(
            s.read_asset_metadata_batch(&p, project, &assets, revision)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::TargetNotFound
        );
        s.state = before.clone();
        for denied in &assets {
            let rule = PolicyRule::new(
                ids.generate(),
                SubjectSelector::Principal(p.principal()),
                "asset.view".parse().unwrap(),
                db::asset_scope(&s.state.catalog, *denied).unwrap(),
                Effect::Deny,
            );
            let id = rule.id;
            s.state.catalog.policies.insert(rule).unwrap();
            assert_eq!(
                s.read_asset_metadata_batch(&p, project, &assets, revision)
                    .await
                    .unwrap_err()
                    .code,
                ProjectErrorCode::PermissionDenied
            );
            s.state.catalog.policies.remove(id);
        }
        assert_eq!(s.state, before);
        assert_eq!(s.history_state(), history);
    });
}

#[test]
fn metadata_batch_rejects_final_head_change_and_unsettled_journal_before_head_moves() {
    pollster::block_on(async {
        for journal in [false, true] {
            let (s, p, mut ids) = fixture_storage(2, MetadataBatchProbe::default()).await;
            let assets = s.state.catalog.assets.keys().copied().collect::<Vec<_>>();
            let before = s.state.clone();
            let history = s.history_state();
            let hp = VirtualPath::new(StorageScheme::Project, ".cell/HEAD.json").unwrap();
            let raw = s
                .storage
                .inner
                .read(&hp, &OperationContext::default())
                .unwrap();
            let original: crate::publication::ProjectHead = serde_json::from_slice(&raw).unwrap();
            let mut after = original.clone();
            after.generation += 1;
            after.commit_id = ids.generate();
            let sp = VirtualPath::new(
                StorageScheme::Project,
                format!(".cell/publication/objects/{}", original.session_hash.hex()),
            )
            .unwrap();
            let (changed, data) = if journal {
                (VirtualPath::new(StorageScheme::Project,format!(".cell/publication/journal/{}.json",after.commit_id.as_raw())).unwrap(),serde_json::to_vec(&serde_json::json!({"schema_version":1,"before":original,"after":after,"phase":"applying","targets":[]})).unwrap())
            } else {
                (hp.clone(), serde_json::to_vec(&after).unwrap())
            };
            *s.storage.hook.lock().unwrap() = Some(MetadataBatchReadFault {
                trigger: sp,
                target: changed,
                bytes: data,
            });
            s.storage
                .writes
                .store(0, std::sync::atomic::Ordering::SeqCst);
            assert_eq!(
                s.read_asset_metadata_batch(&p, s.state.catalog.project_id, &assets, s.revision)
                    .await
                    .unwrap_err()
                    .code,
                ProjectErrorCode::RevisionConflict
            );
            assert_eq!(s.state, before);
            assert_eq!(s.history_state(), history);
            assert_eq!(
                s.storage.writes.load(std::sync::atomic::Ordering::SeqCst),
                0,
                "only external test fault writes"
            );
            if journal {
                assert_eq!(
                    s.storage
                        .inner
                        .read(&hp, &OperationContext::default())
                        .unwrap(),
                    raw
                );
            }
        }
    });
}

#[test]
fn metadata_batch_checks_policy_work_budget_before_evaluating_first_denied_asset() {
    pollster::block_on(async {
        let (mut s, p, mut ids) = fixture_storage(4096, MetadataBatchProbe::default()).await;
        let assets = s.state.catalog.assets.keys().copied().collect::<Vec<_>>();
        for _ in 0..1000 {
            s.state
                .catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(p.principal()),
                    "asset.view".parse().unwrap(),
                    db::project_scope(&s.state.catalog).unwrap(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        s.state
            .catalog
            .policies
            .insert(PolicyRule::new(
                ids.generate(),
                SubjectSelector::Principal(p.principal()),
                "asset.view".parse().unwrap(),
                db::asset_scope(&s.state.catalog, assets[0]).unwrap(),
                Effect::Deny,
            ))
            .unwrap();
        let before = s.state.clone();
        s.storage.reads.lock().unwrap().clear();
        assert_eq!(
            s.read_asset_metadata_batch(&p, s.state.catalog.project_id, &assets, s.revision)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::BudgetExceeded
        );
        assert!(s.storage.reads.lock().unwrap().is_empty());
        assert_eq!(s.state, before);
    });
}

#[test]
fn readonly_asset_pages_continue_across_fresh_sessions_and_reject_cross_source_cursors() {
    pollster::block_on(async {
        let (s, principal, ids) = fixture(5).await;
        let first = ProjectResourceSession::open(
            crate::staging::BorrowedStorage(&s.storage),
            ProjectAccessMode::ReadOnly,
            ids.clone(),
            db::HistoryLimits::default(),
        )
        .await
        .unwrap();
        let second = ProjectResourceSession::open(
            crate::staging::BorrowedStorage(&s.storage),
            ProjectAccessMode::ReadOnly,
            ids,
            db::HistoryLimits::default(),
        )
        .await
        .unwrap();
        assert_ne!(first.edit_session, second.edit_session);
        for saved in [false, true] {
            let mut query = ProjectAssetQuery::new(first.state.catalog.project_id);
            query.limit = 2;
            let page = if saved {
                first.query_saved_assets(&principal, &query).await
            } else {
                first.query_assets(&principal, &query).await
            }
            .unwrap();
            let expected = page.assets.last().unwrap().asset;
            query.cursor = page.next_cursor;
            assert!(query.cursor.is_some());
            let continued = if saved {
                second.query_saved_assets(&principal, &query).await
            } else {
                second.query_assets(&principal, &query).await
            }
            .unwrap();
            assert_eq!(continued.assets.len(), 2);
            assert!(continued.assets[0].asset > expected);
            let cross = if saved {
                second.query_assets(&principal, &query).await
            } else {
                second.query_saved_assets(&principal, &query).await
            }
            .unwrap_err();
            assert_eq!(cross.code, ProjectErrorCode::RevisionConflict);
        }
    });
}

#[test]
fn saved_asset_pages_filter_current_policy_and_expire_revoked_policy_cursors() {
    pollster::block_on(async {
        let (mut s, principal, mut ids) = fixture(5).await;
        let mut query = request(&s);
        query.limit = 1;
        let first = s.query_saved_assets(&principal, &query).await.unwrap();
        let denied = *s.state.catalog.assets.keys().nth(1).unwrap();
        // Preserve a saved Allow root while current session policy is revoked.
        s.published_state = Some(s.state.clone());
        s.state
            .catalog
            .policies
            .insert(PolicyRule::new(
                ids.generate(),
                SubjectSelector::Principal(principal.principal()),
                "asset.view".parse().unwrap(),
                db::asset_scope(&s.state.catalog, denied).unwrap(),
                Effect::Deny,
            ))
            .unwrap();
        query.cursor = first.next_cursor;
        assert_eq!(
            s.query_saved_assets(&principal, &query)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::RevisionConflict
        );
        query.cursor = None;
        let state = s.state.clone();
        let published = s.published_state.clone();
        let before_head = head(&s);
        let history = s.history_state();
        let mut visible = Vec::new();
        loop {
            let page = s.query_saved_assets(&principal, &query).await.unwrap();
            assert!(
                !serde_json::to_string(&page)
                    .unwrap()
                    .contains(&denied.to_string())
            );
            visible.extend(page.assets.into_iter().map(|entry| entry.asset));
            query.cursor = page.next_cursor;
            if query.cursor.is_none() {
                break;
            }
        }
        assert_eq!(visible.len(), 4);
        assert!(!visible.contains(&denied));
        assert_eq!(s.state, state);
        assert_eq!(s.published_state, published);
        assert_eq!(s.history_state(), history);
        assert_eq!(head(&s), before_head);
        query.limit = 0;
        assert_eq!(
            s.query_saved_assets(&principal, &query)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::BudgetExceeded
        );
        query.limit = ASSET_QUERY_MAX_LIMIT + 1;
        assert_eq!(
            s.query_saved_assets(&principal, &query)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::BudgetExceeded
        );
    });
}
