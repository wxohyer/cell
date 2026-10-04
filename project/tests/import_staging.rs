#![cfg(not(target_arch = "wasm32"))]
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyId, PolicyRule, PrincipalContext, ScopePath, SubjectSelector};
use cell_project::{
    ImportBudget, ProjectAccessMode, ProjectResourceSession, ProjectResourceState, ProjectRevision,
};
use cell_storage::{MemoryStorage, OperationContext, Storage};
use db::{BlobId, HistoryLimits, ProjectId, ResourceCatalog};

const CAPABILITIES: &[&str] = &[
    "asset.view",
    "project.resource.create",
    "project.resource.rename",
    "project.resource.move",
    "project.resource.duplicate",
    "project.resource.delete",
    "project.resource.restore",
    "project.resource.set_entrypoint",
    "project.resource.import",
    "project.checkpoint",
];

struct Fixture {
    principal: PrincipalContext,
    other_principal: PrincipalContext,
    session: ProjectResourceSession<MemoryStorage, SequenceIdGenerator>,
}

impl Fixture {
    async fn new(limits: HistoryLimits) -> Self {
        let mut ids = SequenceIdGenerator::new(10_000);
        let project = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let other_principal = PrincipalContext::new(ids.generate());
        let mut catalog = ResourceCatalog::new(project, "Transactions");
        let scope = project_scope(project);
        for capability in CAPABILITIES {
            let policy: PolicyId = ids.generate();
            catalog
                .policies
                .insert(PolicyRule::new(
                    policy,
                    SubjectSelector::Principal(principal.principal()),
                    capability.parse().unwrap(),
                    scope.clone(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        catalog
            .policies
            .insert(PolicyRule::new(
                ids.generate(),
                SubjectSelector::Principal(other_principal.principal()),
                "project.resource.import".parse().unwrap(),
                scope,
                Effect::Allow,
            ))
            .unwrap();
        let state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        let session = ProjectResourceSession::create(
            MemoryStorage::default(),
            state,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(100_000),
            limits,
        )
        .await
        .unwrap();
        Self {
            principal,
            other_principal,
            session,
        }
    }
}

fn project_scope(project: ProjectId) -> ScopePath {
    "project"
        .parse::<ScopePath>()
        .unwrap()
        .child(project.to_string())
        .unwrap()
}
fn path(value: &str) -> cell_storage::VirtualPath {
    value.parse().unwrap()
}
fn object_path(blob: BlobId) -> cell_storage::VirtualPath {
    path(&format!(
        "project://.cell/publication/objects/{}",
        blob.hex()
    ))
}
#[test]
fn staging_is_bounded_deduplicated_and_does_not_publish() {
    pollster::block_on(async {
        let mut f = Fixture::new(HistoryLimits::default()).await;
        let context = OperationContext::default();
        let head = f
            .session
            .storage()
            .read(&path("project://.cell/HEAD.json"), &context)
            .unwrap();
        let run = f
            .session
            .begin_import(
                &f.principal,
                ProjectRevision::INITIAL,
                ImportBudget {
                    chunk_bytes: 4,
                    total_bytes: 8,
                    chunks: 2,
                },
                &context,
            )
            .await
            .unwrap();
        let blob = f
            .session
            .stage_import_blob(&run, &f.principal, b"abcd", &context)
            .await
            .unwrap();
        let duplicate = f
            .session
            .stage_import_blob(&run, &f.principal, b"abcd", &context)
            .await
            .unwrap();
        assert_eq!(blob.blob_id(), duplicate.blob_id());
        assert!(
            f.session
                .stage_import_blob(&run, &f.principal, b"", &context)
                .await
                .is_err()
        );
        let stats = f.session.import_stats(&run, &f.principal).unwrap();
        assert_eq!(stats.submitted_bytes, 8);
        assert_eq!(stats.submitted_chunks, 2);
        assert_eq!(stats.unique_bytes, 4);
        assert_eq!(stats.unique_chunks, 1);
        let seal = f
            .session
            .seal_import(&run, &f.principal, &context)
            .await
            .unwrap();
        assert!(seal.contains(&blob));
        assert_eq!(seal.blobs().len(), 1);
        assert!(
            f.session
                .seal_import(&run, &f.principal, &context)
                .await
                .is_err()
        );
        assert!(
            f.session
                .stage_import_blob(&run, &f.principal, b"x", &context)
                .await
                .is_err()
        );
        assert_eq!(
            f.session
                .storage()
                .read(&path("project://.cell/HEAD.json"), &context)
                .unwrap(),
            head
        );
        assert_eq!(f.session.revision(), ProjectRevision::INITIAL);
        assert!(f.session.state().catalog.assets.is_empty());
    });
}
#[test]
fn foreign_session_principal_and_cancelled_runs_cannot_stage() {
    pollster::block_on(async {
        let mut f = Fixture::new(HistoryLimits::default()).await;
        let mut other = Fixture::new(HistoryLimits::default()).await;
        let context = OperationContext::default();
        let run = f
            .session
            .begin_import(
                &f.principal,
                ProjectRevision::INITIAL,
                ImportBudget::default(),
                &context,
            )
            .await
            .unwrap();
        assert!(
            other
                .session
                .stage_import_blob(&run, &other.principal, b"x", &context)
                .await
                .is_err()
        );
        assert!(
            f.session
                .stage_import_blob(&run, &f.other_principal, b"x", &context)
                .await
                .is_err()
        );
        let cancelled = OperationContext::default();
        cancelled.cancellation.cancel();
        assert!(
            f.session
                .stage_import_blob(&run, &f.principal, b"x", &cancelled)
                .await
                .is_err()
        );
        assert_eq!(
            f.session
                .import_stats(&run, &f.principal)
                .unwrap()
                .submitted_chunks,
            0
        );
        f.session
            .cancel_import(&run, &f.principal, &context)
            .await
            .unwrap();
        assert!(
            f.session
                .seal_import(&run, &f.principal, &context)
                .await
                .is_err()
        );
        assert!(
            f.session
                .stage_import_blob(&run, &f.principal, b"x", &context)
                .await
                .is_err()
        );
    });
}
#[test]
fn seal_rejects_missing_corrupt_objects_and_expired_head() {
    pollster::block_on(async {
        let mut f = Fixture::new(HistoryLimits::default()).await;
        let context = OperationContext::default();
        let run = f
            .session
            .begin_import(
                &f.principal,
                ProjectRevision::INITIAL,
                ImportBudget::default(),
                &context,
            )
            .await
            .unwrap();
        let blob = f
            .session
            .stage_import_blob(&run, &f.principal, b"abcd", &context)
            .await
            .unwrap();
        let target = object_path(blob.blob_id());
        f.session
            .storage()
            .write_atomic(&target, b"fake", &context)
            .unwrap();
        assert!(
            f.session
                .seal_import(&run, &f.principal, &context)
                .await
                .is_err()
        );
        f.session.storage().remove(&target).unwrap();
        assert!(
            f.session
                .seal_import(&run, &f.principal, &context)
                .await
                .is_err()
        );
        f.session
            .storage()
            .write_atomic(&target, b"abcd", &context)
            .unwrap();
        let head_path = path("project://.cell/HEAD.json");
        let bytes = f.session.storage().read(&head_path, &context).unwrap();
        let mut head: cell_project::publication::ProjectHead =
            serde_json::from_slice(&bytes).unwrap();
        head.generation += 1;
        f.session
            .storage()
            .write_atomic(&head_path, &serde_json::to_vec(&head).unwrap(), &context)
            .unwrap();
        assert!(
            f.session
                .seal_import(&run, &f.principal, &context)
                .await
                .is_err()
        );
    });
}

#[test]
fn failed_writes_charge_budget_and_cancel_retains_objects_without_publishing() {
    pollster::block_on(async {
        let mut f = Fixture::new(HistoryLimits::default()).await;
        let context = OperationContext::default();
        let run = f
            .session
            .begin_import(
                &f.principal,
                ProjectRevision::INITIAL,
                ImportBudget {
                    chunk_bytes: 4,
                    total_bytes: 8,
                    chunks: 2,
                },
                &context,
            )
            .await
            .unwrap();
        f.session.storage().inject_next_write_failure();
        assert!(
            f.session
                .stage_import_blob(&run, &f.principal, b"abcd", &context)
                .await
                .is_err()
        );
        assert_eq!(
            f.session
                .import_stats(&run, &f.principal)
                .unwrap()
                .submitted_bytes,
            4
        );
        let blob = f
            .session
            .stage_import_blob(&run, &f.principal, b"abcd", &context)
            .await
            .unwrap();
        let _sealed = f
            .session
            .seal_import(&run, &f.principal, &context)
            .await
            .unwrap();
        let report = cell_project::retention::project_retention_report(f.session.storage(), &[])
            .await
            .unwrap();
        assert!(
            report
                .objects
                .iter()
                .any(|object| object.hash == blob.blob_id() && object.reachable)
        );
        assert!(!report.deletion_authorized);
        f.session
            .cancel_import(&run, &f.principal, &context)
            .await
            .unwrap();
        assert_eq!(
            f.session
                .storage()
                .read(&object_path(blob.blob_id()), &context)
                .unwrap(),
            b"abcd"
        );
        assert_eq!(f.session.revision(), ProjectRevision::INITIAL);
        assert!(f.session.state().catalog.assets.is_empty());
    });
}

#[test]
fn advancing_head_releases_expired_import_capacity() {
    pollster::block_on(async {
        let mut f = Fixture::new(HistoryLimits::default()).await;
        let context = OperationContext::default();
        let mut runs = Vec::new();
        for _ in 0..8 {
            runs.push(
                f.session
                    .begin_import(
                        &f.principal,
                        ProjectRevision::INITIAL,
                        ImportBudget::default(),
                        &context,
                    )
                    .await
                    .unwrap(),
            );
        }
        assert!(
            f.session
                .begin_import(
                    &f.principal,
                    ProjectRevision::INITIAL,
                    ImportBudget::default(),
                    &context
                )
                .await
                .is_err()
        );
        let request = cell_project::ProjectCommandRequest {
            command_id: SequenceIdGenerator::new(9_000_000).generate(),
            expected_revision: f.session.revision(),
            principal: f.principal.clone(),
            label: "Advance Head".into(),
            merge_key: None,
            dry_run: false,
            command: cell_project::ProjectCommand::CreateFolder {
                parent: cell_project::ProjectEntryRef::Project {
                    id: f.session.state().catalog.project_id,
                },
                name: "Imported".into(),
            },
        };
        assert_eq!(
            f.session.execute(&request).await.status,
            cell_project::ProjectCommandStatus::Applied
        );
        let run = f
            .session
            .begin_import(
                &f.principal,
                f.session.revision(),
                ImportBudget::default(),
                &context,
            )
            .await
            .unwrap();
        assert!(
            f.session
                .stage_import_blob(&runs[0], &f.principal, b"old", &context)
                .await
                .is_err()
        );
        f.session
            .stage_import_blob(&run, &f.principal, b"new", &context)
            .await
            .unwrap();
    });
}

#[test]
fn manifest_failures_preserve_retry_cancel_and_reopen_boundaries() {
    pollster::block_on(async {
        let mut f = Fixture::new(HistoryLimits::default()).await;
        let context = OperationContext::default();
        let run = f
            .session
            .begin_import(
                &f.principal,
                ProjectRevision::INITIAL,
                ImportBudget::default(),
                &context,
            )
            .await
            .unwrap();
        f.session
            .stage_import_blob(&run, &f.principal, b"kept", &context)
            .await
            .unwrap();
        // A cache hit performs no CAS write, so the failure lands on the manifest.
        f.session.storage().inject_next_write_failure();
        assert!(
            f.session
                .stage_import_blob(&run, &f.principal, b"kept", &context)
                .await
                .is_err()
        );
        assert_eq!(
            f.session
                .import_stats(&run, &f.principal)
                .unwrap()
                .submitted_bytes,
            8
        );
        f.session.storage().inject_next_write_failure();
        assert!(
            f.session
                .seal_import(&run, &f.principal, &context)
                .await
                .is_err()
        );
        let seal = f
            .session
            .seal_import(&run, &f.principal, &context)
            .await
            .unwrap();
        assert_eq!(seal.blobs().len(), 1);
        f.session.storage().inject_next_write_failure();
        assert!(
            f.session
                .cancel_import(&run, &f.principal, &context)
                .await
                .is_err()
        );
        assert!(
            f.session
                .stage_import_blob(&run, &f.principal, b"no", &context)
                .await
                .is_err()
        );
        assert!(
            f.session
                .seal_import(&run, &f.principal, &context)
                .await
                .is_err()
        );
        let storage = f.session.into_storage();
        let mut reopened = ProjectResourceSession::open(
            storage,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(8_000_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        assert_eq!(reopened.revision(), ProjectRevision::INITIAL);
        assert!(reopened.state().catalog.assets.is_empty());
        assert!(
            reopened
                .stage_import_blob(&run, &f.principal, b"no", &context)
                .await
                .is_err()
        );
        reopened
            .begin_import(
                &f.principal,
                reopened.revision(),
                ImportBudget::default(),
                &context,
            )
            .await
            .unwrap();
    });
}
