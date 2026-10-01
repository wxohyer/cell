//! Document-dependent epochs and the durable migration barrier.
use super::*;
use crate::publication::{ProjectHead, ProjectPublisher};
use crate::test_support::CrashStorage;
use crate::{ProjectDomainApplyResult, ProjectDomainMigration, ProjectWorkingCopy};
use cell_id::{IdGeneratorExt, NamespacedIdGenerator, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, SubjectSelector};
use cell_storage::{OperationContext, Storage, StorageError, VirtualPath};
use db::{AssetId, AssetKind, AssetRevision, AssetRevisionId, BlobId, BlobReference};
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;

const ACTIVE: &str = ".cell/domain-migrations/active.json";
type Session = ProjectResourceSession<CrashStorage, SequenceIdGenerator>;

struct EpochAdapter(Option<(AssetId, AssetRevisionId)>);
impl ProjectDomainAdapter for EpochAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        "test.epoch".parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Binary
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(b"v1 new".to_vec())
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        unreachable!("epoch fixtures use resource commands and explicit migration")
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        if bytes.starts_with(b"v1 ") || bytes.starts_with(b"v2 ") {
            Ok(())
        } else {
            Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "unknown epoch fixture document",
            ))
        }
    }
    fn validates_relations(&self) -> bool {
        true
    }
    fn validate_relations(
        &self,
        _: AssetId,
        _: &[u8],
        descriptors: &crate::ProjectDomainDescriptors,
    ) -> Result<crate::ProjectDomainRelationCheck, ProjectCommandError> {
        if let Some((asset, revision)) = self.0
            && descriptors.get(asset, Some(revision)).is_none()
        {
            return Ok(crate::ProjectDomainRelationCheck::Require(vec![
                crate::ProjectDomainAssetReference {
                    asset,
                    expected_kind: Some(AssetKind::Binary),
                    pinned_revision: Some(revision),
                },
            ]));
        }
        Ok(crate::ProjectDomainRelationCheck::Complete)
    }
    fn minimum_document_epoch(&self, bytes: &[u8]) -> Result<u32, ProjectCommandError> {
        self.validate_document(bytes)?;
        Ok(if bytes.starts_with(b"v2 ") { 5 } else { 2 })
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
        let mut converted = bytes.to_vec();
        converted[1] = b'2';
        Ok(Some(ProjectDomainMigration {
            from_schema: 1,
            to_schema: 2,
            bytes: converted,
            identity_map: BTreeMap::new(),
        }))
    }
}

struct Fixture {
    session: Session,
    principal: PrincipalContext,
    asset: AssetId,
    historical_revision: Option<AssetRevisionId>,
}

fn path(value: &str) -> VirtualPath {
    VirtualPath::new(StorageScheme::Project, value).unwrap()
}

fn read_json(storage: &CrashStorage, name: &str) -> Option<serde_json::Value> {
    match storage.read(&path(name), &OperationContext::default()) {
        Ok(bytes) => Some(serde_json::from_slice(&bytes).unwrap()),
        Err(StorageError::NotFound(_)) => None,
        Err(error) => panic!("read {name}: {error}"),
    }
}

async fn head(session: &Session) -> ProjectHead {
    ProjectPublisher::new(crate::staging::BorrowedStorage(session.storage()))
        .head()
        .await
        .unwrap()
        .unwrap()
}

async fn fixture(saved: &[u8], draft: Option<&[u8]>, historical: Option<&[u8]>) -> Fixture {
    let mut ids = SequenceIdGenerator::new(1_750_000);
    let principal = PrincipalContext::new(ids.generate());
    let asset = ids.generate();
    let revision = ids.generate();
    let historical_revision = historical.map(|_| ids.generate());
    let mut catalog = db::ResourceCatalog::new(ids.generate(), "Document epochs");
    for capability in [
        "project.migrate",
        "project.checkpoint",
        "asset.view",
        "project.domain.edit",
        "project.domain.commit",
        "project.resource.rename",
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
    let storage = CrashStorage::default();
    let now = chrono::Utc::now();
    catalog.assets.insert(
        asset,
        db::AssetRecord {
            id: asset,
            path: db::AssetPath::new("asset.bin").unwrap(),
            kind: AssetKind::Binary,
            display_name: "asset".into(),
            tags: Default::default(),
            current_revision: Some(revision),
            created_at: now,
            updated_at: now,
        },
    );
    for (id, bytes, parent) in std::iter::once((revision, saved, historical_revision)).chain(
        historical_revision
            .zip(historical)
            .map(|(id, bytes)| (id, bytes, None)),
    ) {
        let hash = BlobId::for_bytes(bytes);
        storage
            .write_atomic(
                &crate::publication::resource_object_path(hash).unwrap(),
                bytes,
                &OperationContext::default(),
            )
            .unwrap();
        catalog.revisions.insert(
            id,
            AssetRevision {
                id,
                asset_id: asset,
                parent,
                author: principal.principal(),
                created_at: now,
                message: "epoch fixture".into(),
                blobs: vec![BlobReference {
                    role: "content".into(),
                    blob: hash,
                    len: bytes.len() as u64,
                }],
            },
        );
    }
    storage
        .write_atomic(
            &path("Content/asset.bin"),
            saved,
            &OperationContext::default(),
        )
        .unwrap();
    let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
    if let Some(bytes) = draft {
        state.working_copies.insert(
            asset,
            ProjectWorkingCopy {
                domain: "test.epoch".into(),
                revision: 7,
                bytes: bytes.to_vec().into(),
                dirty: bytes != saved,
            },
        );
    }
    let mut session = ProjectResourceSession::create(
        storage,
        state,
        ProjectAccessMode::Writable,
        ids,
        HistoryLimits::default(),
    )
    .await
    .unwrap();
    session
        .register_domain_adapter(Arc::new(EpochAdapter(None)))
        .unwrap();
    session.storage().writes.store(0, Ordering::SeqCst);
    Fixture {
        session,
        principal,
        asset,
        historical_revision,
    }
}

fn request(fixture: &Fixture, command: ProjectCommand) -> ProjectCommandRequest {
    ProjectCommandRequest {
        command_id: SystemIdGenerator.generate(),
        expected_revision: fixture.session.revision(),
        principal: fixture.principal.clone(),
        label: "Document epoch regression".into(),
        merge_key: None,
        dry_run: false,
        command,
    }
}

async fn migration_fixture() -> Fixture {
    let mut fixture = fixture(b"v1 saved", Some(b"v1 draft"), None).await;
    let request = request(
        &fixture,
        ProjectCommand::RenameEntry {
            target: crate::ProjectEntryRef::Asset { id: fixture.asset },
            name: "renamed.bin".into(),
        },
    );
    let result = fixture.session.execute(&request).await;
    assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
    assert!(fixture.session.history_state().can_undo);
    fixture.session.storage().writes.store(0, Ordering::SeqCst);
    fixture
}

// These reproduce only the version acceptance predicates in baseline 8a293d7.
// They are compatibility-range assertions, not execution of an old client binary.
fn legacy_8a293d7_accepts_head(value: &serde_json::Value) -> bool {
    value["schema_version"]
        .as_u64()
        .is_some_and(|epoch| (2..=4).contains(&epoch))
}
fn legacy_8a293d7_accepts_intent(value: &serde_json::Value) -> bool {
    matches!(value["schema"].as_u64(), Some(1 | 2))
        && (value["schema"] != 1
            || value["relation_objects"]
                .as_object()
                .is_none_or(|objects| objects.is_empty()))
}
fn legacy_8a293d7_accepts_journal(value: &serde_json::Value) -> bool {
    matches!(value["schema_version"].as_u64(), Some(2 | 3))
        && legacy_8a293d7_accepts_head(&value["after"])
        && (value["before"].is_null() || legacy_8a293d7_accepts_head(&value["before"]))
}

#[test]
fn v1_default_head_stays_four_until_explicit_migration() {
    pollster::block_on(async {
        let fixture = fixture(b"v1 saved", Some(b"v1 draft"), None).await;
        let before = head(&fixture.session).await;
        assert_eq!(before.schema_version, 4);
        // Positive controls keep the old acceptance-range checks meaningful.
        for epoch in 2..=4 {
            let mut legacy_head = serde_json::to_value(&before).unwrap();
            legacy_head["schema_version"] = epoch.into();
            assert!(legacy_8a293d7_accepts_head(&legacy_head));
        }
        for schema in [1, 2] {
            assert!(legacy_8a293d7_accepts_intent(&serde_json::json!({
                "schema": schema, "relation_objects": {},
            })));
        }
        let original_journal = read_json(
            fixture.session.storage(),
            &format!(
                ".cell/publication/archive/{}.json",
                before.commit_id.as_raw()
            ),
        )
        .unwrap();
        assert!(legacy_8a293d7_accepts_journal(&original_journal));
        let document = fixture
            .session
            .read_domain_document(&fixture.principal, fixture.asset)
            .await
            .unwrap();
        assert_eq!(document.bytes.as_slice(), b"v1 draft");
        assert_eq!(head(&fixture.session).await, before);
        assert_eq!(fixture.session.storage().writes.load(Ordering::SeqCst), 0);
        let plan = fixture
            .session
            .prepare_domain_migration(fixture.principal, &[fixture.asset])
            .await
            .unwrap();
        assert_eq!(plan.target_epoch(), 5);
        assert_eq!(plan.entries().len(), 2);
        assert!(plan.needs_migration());
        assert_eq!(head(&fixture.session).await, before);
        assert_eq!(fixture.session.storage().writes.load(Ordering::SeqCst), 0);
    });
}

#[test]
fn every_epoch_five_migration_boundary_recovers_with_the_first_barrier_journal_at_five() {
    pollster::block_on(async {
        let mut successful = migration_fixture().await;
        let plan = successful
            .session
            .prepare_domain_migration(successful.principal.clone(), &[successful.asset])
            .await
            .unwrap();
        assert_eq!(plan.target_epoch(), 5);
        assert!(plan.history_backup_bytes() > 100);
        let result = successful.session.apply_domain_migration(plan).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        let boundaries = successful.session.storage().writes.load(Ordering::SeqCst);
        assert!(boundaries > 10);
        let mut observed_intents = 0;
        let mut observed_prepared_barriers = 0;
        let mut observed_barrier_heads = 0;
        for fail_at in 1..=boundaries {
            let mut fixture = migration_fixture().await;
            let plan = fixture
                .session
                .prepare_domain_migration(fixture.principal.clone(), &[fixture.asset])
                .await
                .unwrap();
            let initial = plan.head.clone();
            let barrier: crate::ProjectCommitId =
                NamespacedIdGenerator::new(*plan.id.as_raw()).derive("domain-migration/barrier");
            fixture
                .session
                .storage()
                .fail_at
                .store(fail_at, Ordering::SeqCst);
            let _ = fixture.session.apply_domain_migration(plan).await;
            fixture.session.storage().fail_at.store(0, Ordering::SeqCst);

            if let Some(intent) = read_json(fixture.session.storage(), ACTIVE) {
                observed_intents += 1;
                assert_eq!(intent["schema"], 3, "boundary {fail_at}: {intent}");
                assert_eq!(intent["target_epoch"], 5, "boundary {fail_at}: {intent}");
                assert!(!legacy_8a293d7_accepts_intent(&intent));
            }
            for directory in ["journal", "archive"] {
                if let Some(journal) = read_json(
                    fixture.session.storage(),
                    &format!(".cell/publication/{directory}/{}.json", barrier.as_raw()),
                ) {
                    // The exhaustive fault sweep observes the first journal write before its
                    // following flush. An old-epoch write followed by a rewrite fails here.
                    assert_eq!(
                        journal["after"]["schema_version"], 5,
                        "boundary {fail_at}: {journal}"
                    );
                    assert!(!legacy_8a293d7_accepts_journal(&journal));
                    if journal["phase"] == "prepared" {
                        observed_prepared_barriers += 1;
                    }
                }
            }
            let interrupted_head = head(&fixture.session).await;
            if interrupted_head.schema_version == 5 {
                assert!(!legacy_8a293d7_accepts_head(
                    &serde_json::to_value(&interrupted_head).unwrap()
                ));
                if interrupted_head.generation == initial.generation + 1 {
                    observed_barrier_heads += 1;
                }
            }
            if crate::domain_migration::pending(fixture.session.storage())
                .await
                .unwrap()
            {
                assert!(
                    crate::managed::load(fixture.session.storage())
                        .await
                        .is_err()
                );
            }
            let mut reopened = ProjectResourceSession::open(
                fixture.session.into_storage(),
                ProjectAccessMode::Writable,
                SequenceIdGenerator::new(1_950_000),
                HistoryLimits::default(),
            )
            .await
            .unwrap_or_else(|error| panic!("boundary {fail_at}: {error}"));
            reopened
                .register_domain_adapter(Arc::new(EpochAdapter(None)))
                .unwrap();
            let retry = reopened
                .prepare_domain_migration(fixture.principal.clone(), &[fixture.asset])
                .await
                .unwrap();
            assert_eq!(retry.target_epoch(), 5);
            if retry.needs_migration() {
                let result = reopened.apply_domain_migration(retry).await;
                assert_eq!(
                    result.status,
                    ProjectCommandStatus::Applied,
                    "boundary {fail_at}: {result:?}"
                );
            }
            assert_eq!(
                head(&reopened).await.schema_version,
                5,
                "boundary {fail_at}"
            );
            assert_eq!(
                reopened.state().working_copies[&fixture.asset]
                    .bytes
                    .as_slice(),
                b"v2 draft"
            );
            assert!(reopened.state().working_copies[&fixture.asset].dirty);
            assert_eq!(
                reopened
                    .storage()
                    .read(&path("Content/renamed.bin"), &OperationContext::default())
                    .unwrap(),
                b"v2 saved"
            );
            assert_eq!(
                reopened
                    .storage()
                    .read(
                        &crate::publication::resource_object_path(BlobId::for_bytes(b"v1 saved"))
                            .unwrap(),
                        &OperationContext::default()
                    )
                    .unwrap(),
                b"v1 saved"
            );
            assert!(!reopened.history_state().can_undo);
            assert!(
                !crate::domain_migration::pending(reopened.storage())
                    .await
                    .unwrap()
            );
            let completed_head = head(&reopened).await;
            let retry = reopened
                .prepare_domain_migration(fixture.principal, &[fixture.asset])
                .await
                .unwrap();
            assert!(!retry.needs_migration());
            let result = reopened.apply_domain_migration(retry).await;
            assert_eq!(
                result.status,
                ProjectCommandStatus::Validated,
                "boundary {fail_at}: {result:?}"
            );
            assert_eq!(head(&reopened).await, completed_head);
        }
        assert!(observed_intents > 0);
        assert!(
            observed_prepared_barriers > 0,
            "fault sweep missed the first Prepared journal"
        );
        assert!(
            observed_barrier_heads > 0,
            "fault sweep missed the barrier/final publication interval"
        );
    });
}

async fn interrupted_after_barrier() -> Fixture {
    // Stop at the first failed boundary after Head 5 is durable but before final state.
    for fail_at in 1..=256 {
        let mut fixture = migration_fixture().await;
        let plan = fixture
            .session
            .prepare_domain_migration(fixture.principal.clone(), &[fixture.asset])
            .await
            .unwrap();
        let barrier_generation = plan.head.generation + 1;
        fixture
            .session
            .storage()
            .fail_at
            .store(fail_at, Ordering::SeqCst);
        let result = fixture.session.apply_domain_migration(plan).await;
        fixture.session.storage().fail_at.store(0, Ordering::SeqCst);
        let current = head(&fixture.session).await;
        if current.schema_version == 5
            && current.generation == barrier_generation
            && crate::domain_migration::pending(fixture.session.storage())
                .await
                .unwrap()
        {
            return fixture;
        }
        assert_ne!(
            result.status,
            ProjectCommandStatus::Applied,
            "no interruptible epoch-5 barrier was observed"
        );
    }
    panic!("migration exceeded the bounded fixture fault sweep");
}

#[test]
fn recovery_requires_the_persisted_target_epoch_to_match_the_published_barrier() {
    pollster::block_on(async {
        for target in [Some(4), Some(6), None] {
            let fixture = interrupted_after_barrier().await;
            let before = head(&fixture.session).await;
            let mut intent = read_json(fixture.session.storage(), ACTIVE).unwrap();
            assert_eq!(intent["schema"], 3);
            assert_eq!(intent["target_epoch"], 5);
            if let Some(target) = target {
                intent["target_epoch"] = target.into();
            } else {
                intent.as_object_mut().unwrap().remove("target_epoch");
            }
            fixture
                .session
                .storage()
                .write_atomic(
                    &path(ACTIVE),
                    &serde_json::to_vec(&intent).unwrap(),
                    &OperationContext::default(),
                )
                .unwrap();
            let error = crate::domain_migration::recover(fixture.session.storage())
                .await
                .unwrap_err();
            assert_eq!(
                head(&fixture.session).await,
                before,
                "target {target:?}: {error}"
            );
            assert_eq!(
                fixture
                    .session
                    .storage()
                    .read(&path("Content/renamed.bin"), &OperationContext::default())
                    .unwrap(),
                b"v1 saved"
            );
        }
    });
}

#[test]
fn recovery_rejects_a_journal_that_downgrades_epoch_five_to_four() {
    pollster::block_on(async {
        let fixture = fixture(b"v1 saved", None, None).await;
        let publisher =
            ProjectPublisher::new(crate::staging::BorrowedStorage(fixture.session.storage()));
        let (before, catalog, _) = publisher.load_state().await.unwrap().unwrap();
        let generation = before.generation + 1;
        let session_bytes = crate::session_refs::persist_for_epoch(
            fixture.session.storage(),
            fixture.session.state(),
            ProjectRevision::new(generation),
            5,
        )
        .await
        .unwrap();
        let ready = publisher
            .prepare_format_barrier(
                SystemIdGenerator.generate(),
                &before,
                generation,
                &catalog,
                &session_bytes,
                5,
            )
            .await
            .unwrap();
        let current = publisher.publish(ready).await.unwrap();
        assert_eq!(current.schema_version, 5);
        let id = SystemIdGenerator.generate();
        let ready = publisher
            .prepare(
                id,
                Some(&current),
                current.generation + 1,
                &catalog,
                &session_bytes,
                &[],
            )
            .await
            .unwrap();
        let journal_path = format!(".cell/publication/journal/{}.json", ready.0.as_raw());
        let mut journal = read_json(fixture.session.storage(), &journal_path).unwrap();
        assert_eq!(journal["before"]["schema_version"], 5);
        journal["after"]["schema_version"] = 4.into();
        let bytes = serde_json::to_vec(&journal).unwrap();
        fixture
            .session
            .storage()
            .write_atomic(&path(&journal_path), &bytes, &OperationContext::default())
            .unwrap();
        let writes = fixture.session.storage().writes.load(Ordering::SeqCst);
        assert!(publisher.recover().await.is_err());
        assert_eq!(publisher.head().await.unwrap().unwrap(), current);
        assert_eq!(
            fixture.session.storage().writes.load(Ordering::SeqCst),
            writes
        );
        assert_eq!(
            fixture
                .session
                .storage()
                .read(&path(&journal_path), &OperationContext::default())
                .unwrap(),
            bytes
        );
    });
}

#[test]
fn saved_v2_cannot_hide_behind_a_v1_draft_on_epoch_four() {
    pollster::block_on(async {
        let mut fixture = fixture(b"v2 saved", Some(b"v1 draft"), None).await;
        let before = fixture.session.state().clone();
        let initial = head(&fixture.session).await;
        let error = fixture
            .session
            .read_domain_document(&fixture.principal, fixture.asset)
            .await
            .unwrap_err();
        assert_eq!(error.code, ProjectErrorCode::Unsupported, "{error}");
        let request = request(
            &fixture,
            ProjectCommand::RenameEntry {
                target: crate::ProjectEntryRef::Asset { id: fixture.asset },
                name: "rejected.bin".into(),
            },
        );
        let result = fixture.session.execute(&request).await;
        assert_eq!(
            result.status,
            ProjectCommandStatus::Unsupported,
            "{result:?}"
        );
        assert_eq!(fixture.session.state(), &before);
        assert_eq!(head(&fixture.session).await, initial);
        assert_eq!(fixture.session.storage().writes.load(Ordering::SeqCst), 0);
    });
}

#[test]
fn undo_revalidates_the_restored_v2_candidate_on_epoch_four() {
    pollster::block_on(async {
        let mut fixture = fixture(b"v1 saved", Some(b"v1 draft"), None).await;
        let current = fixture.session.state.clone();
        let mut historical = current.clone();
        let copy = historical.working_copies.get_mut(&fixture.asset).unwrap();
        copy.bytes = b"v2 historical draft".to_vec().into();
        copy.dirty = true;
        let change = ProjectChangeSet::from_states(
            SystemIdGenerator.generate(),
            "Previously retained author history",
            None,
            &historical,
            &current,
            vec![],
            vec![],
            "project.domain.edit",
            Default::default(),
        );
        // Seed only historical information; the live state and its published Head remain v1.
        fixture
            .session
            .history
            .execute(&mut historical, change)
            .unwrap();
        assert_eq!(historical, current);
        let initial = head(&fixture.session).await;
        let history = fixture.session.history_state();
        assert!(history.can_undo);
        for dry_run in [true, false] {
            let mut request = request(&fixture, ProjectCommand::Undo);
            request.dry_run = dry_run;
            let result = fixture.session.execute(&request).await;
            assert_eq!(
                result.status,
                ProjectCommandStatus::Unsupported,
                "{result:?}"
            );
            assert!(
                result
                    .diagnostics
                    .iter()
                    .any(|diagnostic| diagnostic.code == ProjectErrorCode::Unsupported)
            );
            assert_eq!(fixture.session.state(), &current);
            assert_eq!(fixture.session.history_state(), history);
            assert_eq!(head(&fixture.session).await, initial);
            assert_eq!(fixture.session.storage().writes.load(Ordering::SeqCst), 0);
        }
    });
}

#[test]
fn candidate_epoch_includes_a_loaded_historical_descriptor() {
    pollster::block_on(async {
        let mut fixture = fixture(b"v1 saved", Some(b"v1 draft"), Some(b"v2 pinned")).await;
        fixture.session.domain_adapters.clear();
        fixture
            .session
            .register_domain_adapter(Arc::new(EpochAdapter(Some((
                fixture.asset,
                fixture.historical_revision.unwrap(),
            )))))
            .unwrap();
        let before = fixture.session.state().clone();
        let initial = head(&fixture.session).await;
        let request = request(
            &fixture,
            ProjectCommand::RenameEntry {
                target: crate::ProjectEntryRef::Asset { id: fixture.asset },
                name: "rejected.bin".into(),
            },
        );
        let error = fixture
            .session
            .prepare_command(&request)
            .await
            .err()
            .unwrap();
        assert_eq!(error.code, ProjectErrorCode::Unsupported, "{error}");
        assert_eq!(fixture.session.state(), &before);
        assert_eq!(head(&fixture.session).await, initial);
        assert_eq!(fixture.session.storage().writes.load(Ordering::SeqCst), 0);
    });
}

#[test]
fn unchanged_v2_images_still_require_an_explicit_barrier() {
    pollster::block_on(async {
        let mut fixture = fixture(b"v2 saved", Some(b"v2 draft"), None).await;
        assert_eq!(head(&fixture.session).await.schema_version, 4);
        let plan = fixture
            .session
            .prepare_domain_migration(fixture.principal.clone(), &[fixture.asset])
            .await
            .unwrap();
        assert!(plan.entries().is_empty());
        assert_eq!(plan.target_epoch(), 5);
        assert!(plan.needs_migration());
        let result = fixture.session.apply_domain_migration(plan).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        assert_eq!(head(&fixture.session).await.schema_version, 5);
        assert_eq!(
            fixture
                .session
                .read_domain_document(&fixture.principal, fixture.asset)
                .await
                .unwrap()
                .bytes
                .as_slice(),
            b"v2 draft"
        );
    });
}

#[test]
fn exact_historical_content_reads_use_the_pinned_images_epoch() {
    pollster::block_on(async {
        let mut fixture = fixture(b"v1 saved", None, Some(b"v2 pinned")).await;
        let current = fixture.session.state().catalog.assets[&fixture.asset]
            .current_revision
            .unwrap();
        let mut request = crate::ProjectResourceBlobRequest {
            project: fixture.session.state().catalog.project_id,
            asset: fixture.asset,
            revision: current,
            role: "content".into(),
            max_bytes: 128,
            expected_project_revision: Some(fixture.session.revision()),
        };
        assert_eq!(
            fixture
                .session
                .read_resource_blob(&fixture.principal, &request, &OperationContext::default())
                .await
                .unwrap()
                .bytes,
            b"v1 saved"
        );
        request.revision = fixture.historical_revision.unwrap();
        let error = fixture
            .session
            .read_resource_blob(&fixture.principal, &request, &OperationContext::default())
            .await
            .unwrap_err();
        assert_eq!(
            error.code(),
            crate::ProjectSessionErrorCode::Unsupported,
            "{error}"
        );
        let plan = fixture
            .session
            .prepare_domain_migration(fixture.principal.clone(), &[fixture.asset])
            .await
            .unwrap();
        let result = fixture.session.apply_domain_migration(plan).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        request.expected_project_revision = Some(fixture.session.revision());
        assert_eq!(
            fixture
                .session
                .read_resource_blob(&fixture.principal, &request, &OperationContext::default())
                .await
                .unwrap()
                .bytes,
            b"v2 pinned"
        );
    });
}

struct EpochOnlyAdapter;
impl ProjectDomainAdapter for EpochOnlyAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        EpochAdapter(None).domain()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        EpochAdapter(None).supports(kind)
    }
    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        EpochAdapter(None).create_document(asset)
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        EpochAdapter(None).validate_document(bytes)
    }
    fn minimum_document_epoch(&self, bytes: &[u8]) -> Result<u32, ProjectCommandError> {
        EpochAdapter(None).minimum_document_epoch(bytes)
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

#[test]
fn raw_content_epoch_does_not_require_relation_opt_in() {
    pollster::block_on(async {
        let mut f = fixture(b"v1 saved", None, Some(b"v2 pinned")).await;
        f.session.domain_adapters = vec![Arc::new(EpochOnlyAdapter)];
        let state = f.session.state().clone();
        let before = head(&f.session).await;
        let request = crate::ProjectResourceBlobRequest {
            project: state.catalog.project_id,
            asset: f.asset,
            revision: f.historical_revision.unwrap(),
            role: "content".into(),
            max_bytes: 128,
            expected_project_revision: Some(f.session.revision()),
        };
        let result = f
            .session
            .read_resource_blob(&f.principal, &request, &OperationContext::default())
            .await;
        assert!(
            result.is_err(),
            "an epoch-only domain's newer pinned image must not bypass the raw reader"
        );
        assert_eq!(
            result.unwrap_err().code(),
            crate::ProjectSessionErrorCode::Unsupported
        );
        assert_eq!(head(&f.session).await, before);
        assert_eq!(f.session.state(), &state);
    });
}

struct EpochEightAdapter;
impl ProjectDomainAdapter for EpochEightAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        EpochAdapter(None).domain()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        EpochAdapter(None).supports(kind)
    }
    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        EpochAdapter(None).create_document(asset)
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
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        EpochAdapter(None).validate_document(bytes)
    }
    fn minimum_document_epoch(&self, bytes: &[u8]) -> Result<u32, ProjectCommandError> {
        self.validate_document(bytes)?;
        Ok(if bytes.starts_with(b"v2 ") { 8 } else { 2 })
    }
    fn migrate_document(
        &self,
        asset: AssetId,
        bytes: &[u8],
    ) -> Result<Option<ProjectDomainMigration>, ProjectCommandError> {
        EpochAdapter(None).migrate_document(asset, bytes)
    }
}

async fn epoch_eight_fixture() -> Fixture {
    let mut f = migration_fixture().await;
    f.session.domain_adapters.clear();
    f.session
        .register_domain_adapter(Arc::new(EpochEightAdapter))
        .unwrap();
    f
}

struct EpochNineAdapter;
impl ProjectDomainAdapter for EpochNineAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        EpochEightAdapter.domain()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        EpochEightAdapter.supports(kind)
    }
    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        EpochEightAdapter.create_document(asset)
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
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        EpochEightAdapter.validate_document(bytes)
    }
    fn minimum_document_epoch(&self, bytes: &[u8]) -> Result<u32, ProjectCommandError> {
        self.validate_document(bytes)?;
        Ok(if bytes.starts_with(b"v2 ") { 9 } else { 2 })
    }
    fn migrate_document(
        &self,
        asset: AssetId,
        bytes: &[u8],
    ) -> Result<Option<ProjectDomainMigration>, ProjectCommandError> {
        EpochEightAdapter.migrate_document(asset, bytes)
    }
}
async fn epoch_nine_fixture() -> Fixture {
    let mut f = migration_fixture().await;
    f.session.domain_adapters.clear();
    f.session
        .register_domain_adapter(Arc::new(EpochNineAdapter))
        .unwrap();
    f
}

#[test]
fn epoch_nine_barrier_rejects_writer_eight_and_recovers_intent_seven_at_every_boundary() {
    pollster::block_on(async {
        let mut successful = epoch_nine_fixture().await;
        let before = head(&successful.session).await;
        let plan = successful
            .session
            .prepare_domain_migration(successful.principal.clone(), &[successful.asset])
            .await
            .unwrap();
        assert_eq!(plan.target_epoch(), 9);
        assert_eq!(head(&successful.session).await, before);
        assert_eq!(
            successful.session.apply_domain_migration(plan).await.status,
            ProjectCommandStatus::Applied
        );
        let boundaries = successful.session.storage().writes.load(Ordering::SeqCst);
        let mut seen_intent = false;
        let mut seen_barrier = false;
        for fail_at in 1..=boundaries {
            let mut f = epoch_nine_fixture().await;
            let plan = f
                .session
                .prepare_domain_migration(f.principal.clone(), &[f.asset])
                .await
                .unwrap();
            let barrier: crate::ProjectCommitId =
                NamespacedIdGenerator::new(*plan.id.as_raw()).derive("domain-migration/barrier");
            f.session.storage().fail_at.store(fail_at, Ordering::SeqCst);
            let _ = f.session.apply_domain_migration(plan).await;
            f.session.storage().fail_at.store(0, Ordering::SeqCst);
            if let Some(intent) = read_json(f.session.storage(), ACTIVE) {
                seen_intent = true;
                assert_eq!(intent["schema"], 7);
                assert_eq!(intent["target_epoch"], 9);
                // Compatibility predicates of the epoch-8 writer: this does
                // not claim execution of a historical client binary.
                assert!(!matches!(intent["schema"].as_u64(), Some(1..=6)));
            }
            for directory in ["journal", "archive"] {
                if let Some(journal) = read_json(
                    f.session.storage(),
                    &format!(".cell/publication/{directory}/{}.json", barrier.as_raw()),
                ) {
                    seen_barrier = true;
                    assert_eq!(journal["after"]["schema_version"], 9);
                    assert!(!matches!(
                        journal["after"]["schema_version"].as_u64(),
                        Some(2..=8)
                    ));
                }
            }
            let mut reopened = Session::open(
                f.session.into_storage(),
                ProjectAccessMode::Writable,
                SequenceIdGenerator::new(3_800_000),
                HistoryLimits::default(),
            )
            .await
            .unwrap_or_else(|error| panic!("boundary {fail_at}: {error}"));
            reopened
                .register_domain_adapter(Arc::new(EpochNineAdapter))
                .unwrap();
            let retry = reopened
                .prepare_domain_migration(f.principal.clone(), &[f.asset])
                .await
                .unwrap();
            assert_eq!(retry.target_epoch(), 9);
            if retry.needs_migration() {
                let result = reopened.apply_domain_migration(retry).await;
                assert_eq!(
                    result.status,
                    ProjectCommandStatus::Applied,
                    "boundary {fail_at}: {result:?}"
                );
            }
            assert_eq!(head(&reopened).await.schema_version, 9);
            assert_eq!(
                reopened.state().working_copies[&f.asset].bytes.as_ref(),
                b"v2 draft"
            );
            assert!(reopened.state().working_copies[&f.asset].dirty);
            assert!(!reopened.history_state().can_undo);
            let revision = reopened.revision();
            let noop = reopened
                .prepare_domain_migration(f.principal, &[f.asset])
                .await
                .unwrap();
            assert!(!noop.needs_migration());
            assert_eq!(
                reopened.apply_domain_migration(noop).await.status,
                ProjectCommandStatus::Validated
            );
            assert_eq!(reopened.revision(), revision);
        }
        assert!(seen_intent && seen_barrier);
    });
}

struct EpochTenAdapter;
impl ProjectDomainAdapter for EpochTenAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        EpochEightAdapter.domain()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        EpochEightAdapter.supports(kind)
    }
    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        EpochEightAdapter.create_document(asset)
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
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        EpochEightAdapter.validate_document(bytes)
    }
    fn minimum_document_epoch(&self, bytes: &[u8]) -> Result<u32, ProjectCommandError> {
        self.validate_document(bytes)?;
        Ok(if bytes.starts_with(b"v2 ") { 10 } else { 2 })
    }
    fn migrate_document(
        &self,
        asset: AssetId,
        bytes: &[u8],
    ) -> Result<Option<ProjectDomainMigration>, ProjectCommandError> {
        EpochEightAdapter.migrate_document(asset, bytes)
    }
}
async fn epoch_ten_fixture() -> Fixture {
    let mut f = migration_fixture().await;
    f.session.domain_adapters.clear();
    f.session
        .register_domain_adapter(Arc::new(EpochTenAdapter))
        .unwrap();
    f
}

#[test]
fn epoch_ten_barrier_rejects_writer_nine_and_recovers_intent_eight_at_every_boundary() {
    pollster::block_on(async {
        let mut successful = epoch_ten_fixture().await;
        let before = head(&successful.session).await;
        let plan = successful
            .session
            .prepare_domain_migration(successful.principal.clone(), &[successful.asset])
            .await
            .unwrap();
        assert_eq!(plan.target_epoch(), 10);
        assert_eq!(head(&successful.session).await, before);
        assert_eq!(
            successful.session.apply_domain_migration(plan).await.status,
            ProjectCommandStatus::Applied
        );
        let boundaries = successful.session.storage().writes.load(Ordering::SeqCst);
        let mut seen_intent = false;
        let mut seen_barrier = false;
        for fail_at in 1..=boundaries {
            let mut f = epoch_ten_fixture().await;
            let plan = f
                .session
                .prepare_domain_migration(f.principal.clone(), &[f.asset])
                .await
                .unwrap();
            let barrier: crate::ProjectCommitId =
                NamespacedIdGenerator::new(*plan.id.as_raw()).derive("domain-migration/barrier");
            f.session.storage().fail_at.store(fail_at, Ordering::SeqCst);
            let _ = f.session.apply_domain_migration(plan).await;
            f.session.storage().fail_at.store(0, Ordering::SeqCst);
            if let Some(intent) = read_json(f.session.storage(), ACTIVE) {
                seen_intent = true;
                assert_eq!(intent["schema"], 8);
                assert_eq!(intent["target_epoch"], 10);
                // Compatibility predicates of the epoch-9 writer: this does
                // not claim execution of a historical client binary.
                assert!(!matches!(intent["schema"].as_u64(), Some(1..=7)));
            }
            for directory in ["journal", "archive"] {
                if let Some(journal) = read_json(
                    f.session.storage(),
                    &format!(".cell/publication/{directory}/{}.json", barrier.as_raw()),
                ) {
                    seen_barrier = true;
                    assert_eq!(journal["after"]["schema_version"], 10);
                    assert!(!matches!(
                        journal["after"]["schema_version"].as_u64(),
                        Some(2..=9)
                    ));
                }
            }
            let mut reopened = Session::open(
                f.session.into_storage(),
                ProjectAccessMode::Writable,
                SequenceIdGenerator::new(3_800_000),
                HistoryLimits::default(),
            )
            .await
            .unwrap_or_else(|error| panic!("boundary {fail_at}: {error}"));
            reopened
                .register_domain_adapter(Arc::new(EpochTenAdapter))
                .unwrap();
            let retry = reopened
                .prepare_domain_migration(f.principal.clone(), &[f.asset])
                .await
                .unwrap();
            assert_eq!(retry.target_epoch(), 10);
            if retry.needs_migration() {
                let result = reopened.apply_domain_migration(retry).await;
                assert_eq!(
                    result.status,
                    ProjectCommandStatus::Applied,
                    "boundary {fail_at}: {result:?}"
                );
            }
            assert_eq!(head(&reopened).await.schema_version, 10);
            assert_eq!(
                reopened.state().working_copies[&f.asset].bytes.as_ref(),
                b"v2 draft"
            );
            assert!(reopened.state().working_copies[&f.asset].dirty);
            assert!(!reopened.history_state().can_undo);
            let revision = reopened.revision();
            let noop = reopened
                .prepare_domain_migration(f.principal, &[f.asset])
                .await
                .unwrap();
            assert!(!noop.needs_migration());
            assert_eq!(
                reopened.apply_domain_migration(noop).await.status,
                ProjectCommandStatus::Validated
            );
            assert_eq!(reopened.revision(), revision);
        }
        assert!(seen_intent && seen_barrier);
    });
}

#[test]
fn epoch_eight_barrier_rejects_previous_writer_and_recovers_each_write_boundary() {
    pollster::block_on(async {
        let mut successful = epoch_eight_fixture().await;
        let before = head(&successful.session).await;
        assert_eq!(before.schema_version, 4);
        let plan = successful
            .session
            .prepare_domain_migration(successful.principal.clone(), &[successful.asset])
            .await
            .unwrap();
        assert_eq!(plan.target_epoch(), 8);
        assert_eq!(head(&successful.session).await, before);
        assert_eq!(
            successful.session.apply_domain_migration(plan).await.status,
            ProjectCommandStatus::Applied
        );
        let boundaries = successful.session.storage().writes.load(Ordering::SeqCst);
        let mut seen_intent = false;
        let mut seen_barrier = false;
        for fail_at in 1..=boundaries {
            let mut f = epoch_eight_fixture().await;
            let plan = f
                .session
                .prepare_domain_migration(f.principal.clone(), &[f.asset])
                .await
                .unwrap();
            let barrier: crate::ProjectCommitId =
                NamespacedIdGenerator::new(*plan.id.as_raw()).derive("domain-migration/barrier");
            f.session.storage().fail_at.store(fail_at, Ordering::SeqCst);
            let _ = f.session.apply_domain_migration(plan).await;
            f.session.storage().fail_at.store(0, Ordering::SeqCst);
            if let Some(intent) = read_json(f.session.storage(), ACTIVE) {
                seen_intent = true;
                assert_eq!(intent["schema"], 6);
                assert_eq!(intent["target_epoch"], 8);
                // Exact version acceptance range in baseline 8dd812f6.
                assert!(!matches!(intent["schema"].as_u64(), Some(1..=5)));
            }
            for directory in ["journal", "archive"] {
                if let Some(journal) = read_json(
                    f.session.storage(),
                    &format!(".cell/publication/{directory}/{}.json", barrier.as_raw()),
                ) {
                    seen_barrier = true;
                    assert_eq!(journal["after"]["schema_version"], 8);
                    assert!(!matches!(
                        journal["after"]["schema_version"].as_u64(),
                        Some(2..=7)
                    ));
                }
            }
            let mut reopened = Session::open(
                f.session.into_storage(),
                ProjectAccessMode::Writable,
                SequenceIdGenerator::new(2_800_000),
                HistoryLimits::default(),
            )
            .await
            .unwrap_or_else(|error| panic!("boundary {fail_at}: {error}"));
            reopened
                .register_domain_adapter(Arc::new(EpochEightAdapter))
                .unwrap();
            let retry = reopened
                .prepare_domain_migration(f.principal.clone(), &[f.asset])
                .await
                .unwrap();
            assert_eq!(retry.target_epoch(), 8);
            if retry.needs_migration() {
                let result = reopened.apply_domain_migration(retry).await;
                assert_eq!(
                    result.status,
                    ProjectCommandStatus::Applied,
                    "boundary {fail_at}: {result:?}"
                );
            }
            assert_eq!(head(&reopened).await.schema_version, 8);
            assert!(
                reopened.state().working_copies[&f.asset]
                    .bytes
                    .starts_with(b"v2 ")
            );
            assert!(reopened.state().working_copies[&f.asset].dirty);
        }
        assert!(seen_intent && seen_barrier);
    });
}

#[test]
fn prepared_noop_domain_migration_rejects_external_head_change() {
    pollster::block_on(async {
        let mut fixture = fixture(b"v2 saved", Some(b"v2 draft"), None).await;
        let plan = fixture
            .session
            .prepare_domain_migration(fixture.principal.clone(), &[fixture.asset])
            .await
            .unwrap();
        assert_eq!(
            fixture.session.apply_domain_migration(plan).await.status,
            ProjectCommandStatus::Applied
        );
        let plan = fixture
            .session
            .prepare_domain_migration(fixture.principal.clone(), &[fixture.asset])
            .await
            .unwrap();
        assert!(!plan.needs_migration());
        let revision = fixture.session.revision();
        let before = fixture.session.state().clone();
        let mut external = head(&fixture.session).await;
        external.generation += 1;
        fixture
            .session
            .storage()
            .write_atomic(
                &path(".cell/HEAD.json"),
                &serde_json::to_vec(&external).unwrap(),
                &OperationContext::default(),
            )
            .unwrap();
        let result = fixture.session.apply_domain_migration(plan).await;
        assert_eq!(result.status, ProjectCommandStatus::Conflict, "{result:?}");
        assert_eq!(fixture.session.revision(), revision);
        assert_eq!(fixture.session.state(), &before);
    });
}

struct EpochElevenAdapter;
impl ProjectDomainAdapter for EpochElevenAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        EpochEightAdapter.domain()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        EpochEightAdapter.supports(kind)
    }
    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        EpochEightAdapter.create_document(asset)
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
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        EpochEightAdapter.validate_document(bytes)
    }
    fn minimum_document_epoch(&self, bytes: &[u8]) -> Result<u32, ProjectCommandError> {
        self.validate_document(bytes)?;
        Ok(if bytes.starts_with(b"v2 ") { 11 } else { 2 })
    }
    fn migrate_document(
        &self,
        asset: AssetId,
        bytes: &[u8],
    ) -> Result<Option<ProjectDomainMigration>, ProjectCommandError> {
        EpochEightAdapter.migrate_document(asset, bytes)
    }
}
async fn epoch_eleven_fixture() -> Fixture {
    let mut f = migration_fixture().await;
    f.session.domain_adapters.clear();
    f.session
        .register_domain_adapter(Arc::new(EpochElevenAdapter))
        .unwrap();
    f
}

#[test]
fn epoch_eleven_barrier_rejects_writer_ten_and_recovers_intent_nine_at_every_boundary() {
    pollster::block_on(async {
        let mut successful = epoch_eleven_fixture().await;
        let before = head(&successful.session).await;
        let plan = successful
            .session
            .prepare_domain_migration(successful.principal.clone(), &[successful.asset])
            .await
            .unwrap();
        assert_eq!(plan.target_epoch(), 11);
        assert_eq!(head(&successful.session).await, before);
        assert_eq!(
            successful.session.apply_domain_migration(plan).await.status,
            ProjectCommandStatus::Applied
        );
        let boundaries = successful.session.storage().writes.load(Ordering::SeqCst);
        let mut seen_intent = false;
        let mut seen_barrier = false;
        for fail_at in 1..=boundaries {
            let mut f = epoch_eleven_fixture().await;
            let plan = f
                .session
                .prepare_domain_migration(f.principal.clone(), &[f.asset])
                .await
                .unwrap();
            let barrier: crate::ProjectCommitId =
                NamespacedIdGenerator::new(*plan.id.as_raw()).derive("domain-migration/barrier");
            f.session.storage().fail_at.store(fail_at, Ordering::SeqCst);
            let _ = f.session.apply_domain_migration(plan).await;
            f.session.storage().fail_at.store(0, Ordering::SeqCst);
            if let Some(intent) = read_json(f.session.storage(), ACTIVE) {
                seen_intent = true;
                assert_eq!(intent["schema"], 9);
                assert_eq!(intent["target_epoch"], 11);
                // Compatibility predicates of the epoch-10 writer: this does
                // not claim execution of a historical client binary.
                assert!(!matches!(intent["schema"].as_u64(), Some(1..=8)));
            }
            for directory in ["journal", "archive"] {
                if let Some(journal) = read_json(
                    f.session.storage(),
                    &format!(".cell/publication/{directory}/{}.json", barrier.as_raw()),
                ) {
                    seen_barrier = true;
                    assert_eq!(journal["after"]["schema_version"], 11);
                    assert!(!matches!(
                        journal["after"]["schema_version"].as_u64(),
                        Some(2..=10)
                    ));
                }
            }
            let mut reopened = Session::open(
                f.session.into_storage(),
                ProjectAccessMode::Writable,
                SequenceIdGenerator::new(3_800_000),
                HistoryLimits::default(),
            )
            .await
            .unwrap_or_else(|error| panic!("boundary {fail_at}: {error}"));
            reopened
                .register_domain_adapter(Arc::new(EpochElevenAdapter))
                .unwrap();
            let retry = reopened
                .prepare_domain_migration(f.principal.clone(), &[f.asset])
                .await
                .unwrap();
            assert_eq!(retry.target_epoch(), 11);
            if retry.needs_migration() {
                let result = reopened.apply_domain_migration(retry).await;
                assert_eq!(
                    result.status,
                    ProjectCommandStatus::Applied,
                    "boundary {fail_at}: {result:?}"
                );
            }
            assert_eq!(head(&reopened).await.schema_version, 11);
            assert_eq!(
                reopened.state().working_copies[&f.asset].bytes.as_ref(),
                b"v2 draft"
            );
            assert!(reopened.state().working_copies[&f.asset].dirty);
            assert!(!reopened.history_state().can_undo);
            let revision = reopened.revision();
            let noop = reopened
                .prepare_domain_migration(f.principal, &[f.asset])
                .await
                .unwrap();
            assert!(!noop.needs_migration());
            assert_eq!(
                reopened.apply_domain_migration(noop).await.status,
                ProjectCommandStatus::Validated
            );
            assert_eq!(reopened.revision(), revision);
        }
        assert!(seen_intent && seen_barrier);
    });
}

struct EpochTwelveAdapter;
impl ProjectDomainAdapter for EpochTwelveAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        EpochEightAdapter.domain()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        EpochEightAdapter.supports(kind)
    }
    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        EpochEightAdapter.create_document(asset)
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
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        EpochEightAdapter.validate_document(bytes)
    }
    fn minimum_document_epoch(&self, bytes: &[u8]) -> Result<u32, ProjectCommandError> {
        self.validate_document(bytes)?;
        Ok(if bytes.starts_with(b"v2 ") { 12 } else { 2 })
    }
    fn migrate_document(
        &self,
        asset: AssetId,
        bytes: &[u8],
    ) -> Result<Option<ProjectDomainMigration>, ProjectCommandError> {
        EpochEightAdapter.migrate_document(asset, bytes)
    }
}
async fn epoch_twelve_fixture() -> Fixture {
    let mut f = migration_fixture().await;
    f.session.domain_adapters.clear();
    f.session
        .register_domain_adapter(Arc::new(EpochTwelveAdapter))
        .unwrap();
    f
}
#[test]
fn epoch_twelve_barrier_rejects_writer_eleven_and_recovers_intent_ten_at_every_boundary() {
    pollster::block_on(async {
        let mut successful = epoch_twelve_fixture().await;
        let before = head(&successful.session).await;
        let plan = successful
            .session
            .prepare_domain_migration(successful.principal.clone(), &[successful.asset])
            .await
            .unwrap();
        assert_eq!(plan.target_epoch(), 12);
        assert_eq!(head(&successful.session).await, before);
        assert_eq!(
            successful.session.apply_domain_migration(plan).await.status,
            ProjectCommandStatus::Applied
        );
        let boundaries = successful.session.storage().writes.load(Ordering::SeqCst);
        let mut seen_intent = false;
        let mut seen_barrier = false;
        for fail_at in 1..=boundaries {
            let mut f = epoch_twelve_fixture().await;
            let plan = f
                .session
                .prepare_domain_migration(f.principal.clone(), &[f.asset])
                .await
                .unwrap();
            let barrier: crate::ProjectCommitId =
                NamespacedIdGenerator::new(*plan.id.as_raw()).derive("domain-migration/barrier");
            f.session.storage().fail_at.store(fail_at, Ordering::SeqCst);
            let _ = f.session.apply_domain_migration(plan).await;
            f.session.storage().fail_at.store(0, Ordering::SeqCst);
            if let Some(intent) = read_json(f.session.storage(), ACTIVE) {
                seen_intent = true;
                assert_eq!(intent["schema"], 10);
                assert_eq!(intent["target_epoch"], 12);
                // Compatibility predicates of the epoch-11 writer: this does
                // not claim execution of a historical client binary.
                assert!(!matches!(intent["schema"].as_u64(), Some(1..=9)));
            }
            for directory in ["journal", "archive"] {
                if let Some(journal) = read_json(
                    f.session.storage(),
                    &format!(".cell/publication/{directory}/{}.json", barrier.as_raw()),
                ) {
                    seen_barrier = true;
                    assert_eq!(journal["after"]["schema_version"], 12);
                    assert!(!matches!(
                        journal["after"]["schema_version"].as_u64(),
                        Some(2..=11)
                    ));
                }
            }
            let mut reopened = Session::open(
                f.session.into_storage(),
                ProjectAccessMode::Writable,
                SequenceIdGenerator::new(3_800_000),
                HistoryLimits::default(),
            )
            .await
            .unwrap_or_else(|error| panic!("boundary {fail_at}: {error}"));
            reopened
                .register_domain_adapter(Arc::new(EpochTwelveAdapter))
                .unwrap();
            let retry = reopened
                .prepare_domain_migration(f.principal.clone(), &[f.asset])
                .await
                .unwrap();
            assert_eq!(retry.target_epoch(), 12);
            if retry.needs_migration() {
                let result = reopened.apply_domain_migration(retry).await;
                assert_eq!(
                    result.status,
                    ProjectCommandStatus::Applied,
                    "boundary {fail_at}: {result:?}"
                );
            }
            assert_eq!(head(&reopened).await.schema_version, 12);
            assert_eq!(
                reopened.state().working_copies[&f.asset].bytes.as_ref(),
                b"v2 draft"
            );
            assert!(reopened.state().working_copies[&f.asset].dirty);
            assert!(!reopened.history_state().can_undo);
            let revision = reopened.revision();
            let noop = reopened
                .prepare_domain_migration(f.principal, &[f.asset])
                .await
                .unwrap();
            assert!(!noop.needs_migration());
            assert_eq!(
                reopened.apply_domain_migration(noop).await.status,
                ProjectCommandStatus::Validated
            );
            assert_eq!(reopened.revision(), revision);
        }
        assert!(seen_intent && seen_barrier);
    });
}

struct EpochThirteenAdapter;
impl ProjectDomainAdapter for EpochThirteenAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        EpochEightAdapter.domain()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        EpochEightAdapter.supports(kind)
    }
    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        EpochEightAdapter.create_document(asset)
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
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        EpochEightAdapter.validate_document(bytes)
    }
    fn minimum_document_epoch(&self, bytes: &[u8]) -> Result<u32, ProjectCommandError> {
        self.validate_document(bytes)?;
        Ok(if bytes.starts_with(b"v2 ") { 13 } else { 2 })
    }
    fn migrate_document(
        &self,
        asset: AssetId,
        bytes: &[u8],
    ) -> Result<Option<ProjectDomainMigration>, ProjectCommandError> {
        EpochEightAdapter.migrate_document(asset, bytes)
    }
}
async fn epoch_thirteen_fixture() -> Fixture {
    let mut f = migration_fixture().await;
    f.session.domain_adapters.clear();
    f.session
        .register_domain_adapter(Arc::new(EpochThirteenAdapter))
        .unwrap();
    f
}
#[test]
fn epoch_thirteen_barrier_rejects_writer_twelve_and_recovers_intent_eleven_at_every_boundary() {
    pollster::block_on(async {
        let mut successful = epoch_thirteen_fixture().await;
        let before = head(&successful.session).await;
        let plan = successful
            .session
            .prepare_domain_migration(successful.principal.clone(), &[successful.asset])
            .await
            .unwrap();
        assert_eq!(plan.target_epoch(), 13);
        assert_eq!(head(&successful.session).await, before);
        assert_eq!(
            successful.session.apply_domain_migration(plan).await.status,
            ProjectCommandStatus::Applied
        );
        let boundaries = successful.session.storage().writes.load(Ordering::SeqCst);
        let mut seen_intent = false;
        let mut seen_barrier = false;
        for fail_at in 1..=boundaries {
            let mut f = epoch_thirteen_fixture().await;
            let plan = f
                .session
                .prepare_domain_migration(f.principal.clone(), &[f.asset])
                .await
                .unwrap();
            let barrier: crate::ProjectCommitId =
                NamespacedIdGenerator::new(*plan.id.as_raw()).derive("domain-migration/barrier");
            f.session.storage().fail_at.store(fail_at, Ordering::SeqCst);
            let _ = f.session.apply_domain_migration(plan).await;
            f.session.storage().fail_at.store(0, Ordering::SeqCst);
            if let Some(intent) = read_json(f.session.storage(), ACTIVE) {
                seen_intent = true;
                assert_eq!(intent["schema"], 11);
                assert_eq!(intent["target_epoch"], 13);
                // Compatibility predicates of the epoch-12 writer: this does
                // not claim execution of a historical client binary.
                assert!(!matches!(intent["schema"].as_u64(), Some(1..=10)));
            }
            for directory in ["journal", "archive"] {
                if let Some(journal) = read_json(
                    f.session.storage(),
                    &format!(".cell/publication/{directory}/{}.json", barrier.as_raw()),
                ) {
                    seen_barrier = true;
                    assert_eq!(journal["after"]["schema_version"], 13);
                    assert!(!matches!(
                        journal["after"]["schema_version"].as_u64(),
                        Some(2..=12)
                    ));
                }
            }
            let mut reopened = Session::open(
                f.session.into_storage(),
                ProjectAccessMode::Writable,
                SequenceIdGenerator::new(3_900_000),
                HistoryLimits::default(),
            )
            .await
            .unwrap_or_else(|error| panic!("boundary {fail_at}: {error}"));
            reopened
                .register_domain_adapter(Arc::new(EpochThirteenAdapter))
                .unwrap();
            let retry = reopened
                .prepare_domain_migration(f.principal.clone(), &[f.asset])
                .await
                .unwrap();
            assert_eq!(retry.target_epoch(), 13);
            if retry.needs_migration() {
                let result = reopened.apply_domain_migration(retry).await;
                assert_eq!(
                    result.status,
                    ProjectCommandStatus::Applied,
                    "boundary {fail_at}: {result:?}"
                );
            }
            assert_eq!(head(&reopened).await.schema_version, 13);
            assert_eq!(
                reopened.state().working_copies[&f.asset].bytes.as_ref(),
                b"v2 draft"
            );
            assert!(reopened.state().working_copies[&f.asset].dirty);
            assert!(!reopened.history_state().can_undo);
            let revision = reopened.revision();
            let noop = reopened
                .prepare_domain_migration(f.principal, &[f.asset])
                .await
                .unwrap();
            assert!(!noop.needs_migration());
            assert_eq!(
                reopened.apply_domain_migration(noop).await.status,
                ProjectCommandStatus::Validated
            );
            assert_eq!(reopened.revision(), revision);
        }
        assert!(seen_intent && seen_barrier);
    });
}
