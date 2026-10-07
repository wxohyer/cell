#![cfg(not(target_arch = "wasm32"))]

#[path = "support/import_graph.rs"]
mod graph_support;

use std::sync::{Arc, Mutex};

#[path = "current_project_fixture.rs"]
mod current_project_fixture;

use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_project::{
    ProjectAccessMode, ProjectResourceBlobRequest, ProjectResourceSession, ProjectResourceState,
    ProjectRevision, ProjectSessionErrorCode,
};
use cell_storage::{
    ByteRange, MemoryStorage, OperationContext, Storage, StorageCapabilities, StorageError,
    StorageMetadata, StorageMutation, StorageScheme, VirtualPath,
};
use db::{
    AssetId, AssetKind, AssetPath, AssetRecord, AssetRevision, AssetRevisionId, BlobId,
    BlobReference, HistoryLimits, ResourceCatalog,
};

const HEAD: &str = ".cell/HEAD.json";

fn path(value: &str) -> VirtualPath {
    VirtualPath::new(StorageScheme::Project, value).unwrap()
}

fn object_path(blob: BlobId) -> VirtualPath {
    let hex = blob.hex();
    path(&format!(".cell/objects/{}/{hex}", &hex[..2]))
}

enum ReadInjection {
    Grow,
    CancelAfterRead,
    ChangeHead(Vec<u8>),
}

type ReadLog = Arc<Mutex<Vec<(String, Option<u64>)>>>;

/// A real MemoryStorage with observations and one deterministic I/O race injection.
#[derive(Clone, Default)]
struct ProbeStorage {
    inner: Arc<MemoryStorage>,
    reads: ReadLog,
    injection: Arc<Mutex<Option<(VirtualPath, ReadInjection)>>>,
}

impl Storage for ProbeStorage {
    fn capabilities(&self, scheme: StorageScheme) -> Result<StorageCapabilities, StorageError> {
        self.inner.capabilities(scheme)
    }

    fn read(
        &self,
        target: &VirtualPath,
        context: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        self.reads
            .lock()
            .unwrap()
            .push((target.path().into(), context.byte_budget));
        let injection = {
            let mut slot = self.injection.lock().unwrap();
            if slot.as_ref().is_some_and(|(path, _)| path == target) {
                slot.take().map(|(_, injection)| injection)
            } else {
                None
            }
        };
        match &injection {
            Some(ReadInjection::Grow) => {
                let mut bytes = self.inner.read(target, &OperationContext::default())?;
                bytes.push(0);
                self.inner
                    .write_atomic(target, &bytes, &OperationContext::default())?;
            }
            Some(ReadInjection::ChangeHead(bytes)) => {
                self.inner
                    .write_atomic(&path(HEAD), bytes, &OperationContext::default())?;
            }
            _ => {}
        }
        let bytes = self.inner.read(target, context)?;
        if matches!(injection, Some(ReadInjection::CancelAfterRead)) {
            context.cancellation.cancel();
        }
        Ok(bytes)
    }

    fn read_range(
        &self,
        target: &VirtualPath,
        range: ByteRange,
        context: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        self.inner.read_range(target, range, context)
    }

    fn write_atomic(
        &self,
        target: &VirtualPath,
        bytes: &[u8],
        context: &OperationContext,
    ) -> Result<(), StorageError> {
        self.inner.write_atomic(target, bytes, context)
    }

    fn apply_batch_atomic(
        &self,
        mutations: &[StorageMutation],
        context: &OperationContext,
    ) -> Result<(), StorageError> {
        self.inner.apply_batch_atomic(mutations, context)
    }

    fn metadata(&self, target: &VirtualPath) -> Result<StorageMetadata, StorageError> {
        self.inner.metadata(target)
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
        self.inner.copy(source, destination, context)
    }

    fn move_path(
        &self,
        source: &VirtualPath,
        destination: &VirtualPath,
        context: &OperationContext,
    ) -> Result<(), StorageError> {
        self.inner.move_path(source, destination, context)
    }

    fn remove(&self, target: &VirtualPath) -> Result<(), StorageError> {
        self.inner.remove(target)
    }

    fn flush(&self, scheme: StorageScheme) -> Result<(), StorageError> {
        self.inner.flush(scheme)
    }
}

struct Fixture {
    session: ProjectResourceSession<ProbeStorage, SequenceIdGenerator>,
    storage: ProbeStorage,
    principal: PrincipalContext,
    stranger: PrincipalContext,
    asset: AssetId,
    old: AssetRevisionId,
    current: AssetRevisionId,
    other: AssetRevisionId,
    bytes: Vec<u8>,
}

impl Fixture {
    async fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(610_000);
        let project = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let stranger = PrincipalContext::new(ids.generate());
        let asset = ids.generate();
        let other_asset = ids.generate();
        let old = ids.generate();
        let current = ids.generate();
        let other = ids.generate();
        let mut catalog = ResourceCatalog::new(project, "Resource reads");
        let scope = db::project_scope(&catalog).unwrap();
        catalog
            .policies
            .insert(PolicyRule::new(
                ids.generate(),
                SubjectSelector::Principal(principal.principal()),
                "asset.view".parse().unwrap(),
                scope,
                Effect::Allow,
            ))
            .unwrap();
        let storage = ProbeStorage::default();
        let bytes = vec![17; 64];
        let now = chrono::Utc::now();
        for (id, revision, name) in [
            (asset, current, "Model.bin"),
            (other_asset, other, "Other.bin"),
        ] {
            catalog.assets.insert(
                id,
                AssetRecord {
                    id,
                    kind: AssetKind::Binary,
                    path: AssetPath::new(format!("Assets/{name}")).unwrap(),
                    display_name: name.into(),
                    tags: Default::default(),
                    current_revision: Some(revision),
                    created_at: now,
                    updated_at: now,
                },
            );
        }
        for (id, owner, parent, payload) in [
            (old, asset, None, bytes.clone()),
            (current, asset, Some(old), vec![23; 64]),
            (other, other_asset, None, vec![29; 64]),
        ] {
            let mut blobs = Vec::new();
            for (role, data) in [
                ("content", format!("descriptor:{id}").into_bytes()),
                ("geometry/0", payload),
            ] {
                let blob = BlobId::for_bytes(&data);
                storage
                    .write_atomic(&object_path(blob), &data, &OperationContext::default())
                    .unwrap();
                blobs.push(BlobReference {
                    role: role.into(),
                    blob,
                    len: data.len() as u64,
                });
            }
            catalog.revisions.insert(
                id,
                AssetRevision {
                    id,
                    asset_id: owner,
                    parent,
                    author: principal.principal(),
                    created_at: now,
                    message: "Fixture revision".into(),
                    blobs,
                },
            );
        }
        let session = ProjectResourceSession::create(
            storage.clone(),
            ProjectResourceState::new(catalog, Default::default()).unwrap(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(620_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        storage.reads.lock().unwrap().clear();
        Self {
            session,
            storage,
            principal,
            stranger,
            asset,
            old,
            current,
            other,
            bytes,
        }
    }

    fn request(&self) -> ProjectResourceBlobRequest {
        ProjectResourceBlobRequest {
            project: self.session.state().catalog.project_id,
            asset: self.asset,
            revision: self.old,
            role: "geometry/0".into(),
            max_bytes: self.bytes.len() as u64,
            expected_project_revision: Some(self.session.revision()),
        }
    }
}

#[test]
fn exact_old_revision_reads_one_bounded_payload_without_creating_working_copy_or_history() {
    pollster::block_on(async {
        let fixture = Fixture::new().await;
        let state = fixture.session.state().clone();
        let history = fixture.session.history_state();
        let head = fixture
            .storage
            .inner
            .read(&path(HEAD), &OperationContext::default())
            .unwrap();
        let request = fixture.request();
        assert_ne!(request.revision, fixture.current);
        let response = fixture
            .session
            .read_resource_blob(
                &fixture.principal,
                &request,
                &OperationContext::default().with_budget(64),
            )
            .await
            .unwrap();
        assert_eq!(response.project, request.project);
        assert_eq!(response.project_revision, fixture.session.revision());
        assert_eq!(response.asset, fixture.asset);
        assert_eq!(response.revision, fixture.old);
        assert_eq!(response.role, "geometry/0");
        assert_eq!(response.blob, BlobId::for_bytes(&fixture.bytes));
        assert_eq!(response.bytes, fixture.bytes);
        let reads = fixture.storage.reads.lock().unwrap().clone();
        let payloads: Vec<_> = reads
            .iter()
            .filter(|(path, _)| path.starts_with(".cell/objects/"))
            .cloned()
            .collect();
        assert_eq!(
            payloads,
            vec![(object_path(response.blob).path().into(), Some(64))]
        );
        assert!(
            reads
                .iter()
                .all(|(path, _)| path == HEAD || path.starts_with(".cell/objects/"))
        );
        assert_eq!(fixture.session.state(), &state);
        assert!(fixture.session.state().working_copies.is_empty());
        assert_eq!(fixture.session.history_state(), history);
        assert_eq!(
            fixture
                .storage
                .inner
                .read(&path(HEAD), &OperationContext::default())
                .unwrap(),
            head
        );
    });
}

#[test]
fn permissions_identity_roles_and_budgets_are_checked_before_payload_io() {
    pollster::block_on(async {
        let fixture = Fixture::new().await;
        let mut ids = SequenceIdGenerator::new(630_000);
        let mut wrong_project = fixture.request();
        wrong_project.project = ids.generate();
        let mut missing_asset = fixture.request();
        missing_asset.asset = ids.generate();
        let mut missing_revision = fixture.request();
        missing_revision.revision = ids.generate();
        let mut wrong_owner = fixture.request();
        wrong_owner.revision = fixture.other;
        let mut missing_role = fixture.request();
        missing_role.role = "geometry/1".into();
        let mut invalid_role = fixture.request();
        invalid_role.role = "geometry\n0".into();
        let mut small_request = fixture.request();
        small_request.max_bytes = 63;
        let mut stale = fixture.request();
        stale.expected_project_revision = Some(ProjectRevision::new(1));
        let cancelled = OperationContext::default();
        cancelled.cancellation.cancel();
        for (request, context, expected) in [
            (
                wrong_project,
                OperationContext::default(),
                ProjectSessionErrorCode::InvalidTarget,
            ),
            (
                missing_asset.clone(),
                OperationContext::default(),
                ProjectSessionErrorCode::NotFound,
            ),
            (
                missing_revision,
                OperationContext::default(),
                ProjectSessionErrorCode::NotFound,
            ),
            (
                wrong_owner,
                OperationContext::default(),
                ProjectSessionErrorCode::InvalidTarget,
            ),
            (
                missing_role,
                OperationContext::default(),
                ProjectSessionErrorCode::NotFound,
            ),
            (
                invalid_role,
                OperationContext::default(),
                ProjectSessionErrorCode::InvalidRequest,
            ),
            (
                small_request,
                OperationContext::default(),
                ProjectSessionErrorCode::BudgetExceeded,
            ),
            (
                fixture.request(),
                OperationContext::default().with_budget(63),
                ProjectSessionErrorCode::BudgetExceeded,
            ),
            (
                fixture.request(),
                cancelled,
                ProjectSessionErrorCode::Cancelled,
            ),
            (
                stale,
                OperationContext::default(),
                ProjectSessionErrorCode::RevisionConflict,
            ),
        ] {
            let error = fixture
                .session
                .read_resource_blob(&fixture.principal, &request, &context)
                .await
                .unwrap_err();
            assert_eq!(error.code(), expected, "{error}");
        }
        for request in [fixture.request(), missing_asset] {
            let error = fixture
                .session
                .read_resource_blob(&fixture.stranger, &request, &OperationContext::default())
                .await
                .unwrap_err();
            assert_eq!(error.code(), ProjectSessionErrorCode::PermissionDenied);
        }
        assert!(fixture.storage.reads.lock().unwrap().is_empty());
        let mut unpinned = fixture.request();
        unpinned.expected_project_revision = None;
        assert_eq!(
            fixture
                .session
                .read_resource_blob(&fixture.principal, &unpinned, &OperationContext::default())
                .await
                .unwrap()
                .bytes,
            fixture.bytes
        );
    });
}

#[test]
fn damaged_missing_and_oversized_blocks_do_not_return_payload_or_mutate_session() {
    pollster::block_on(async {
        let fixture = Fixture::new().await;
        let state = fixture.session.state().clone();
        let history = fixture.session.history_state();
        let target = object_path(BlobId::for_bytes(&fixture.bytes));
        for replacement in [
            Some(vec![99; 64]),
            Some(vec![17; 63]),
            Some(vec![17; 65]),
            None,
        ] {
            if let Some(bytes) = replacement {
                fixture
                    .storage
                    .write_atomic(&target, &bytes, &OperationContext::default())
                    .unwrap();
            } else {
                fixture.storage.remove(&target).unwrap();
            }
            let error = fixture
                .session
                .read_resource_blob(
                    &fixture.principal,
                    &fixture.request(),
                    &OperationContext::default(),
                )
                .await
                .unwrap_err();
            assert_eq!(
                error.code(),
                ProjectSessionErrorCode::StorageUnavailable,
                "{error}"
            );
            assert_eq!(fixture.session.state(), &state);
            assert_eq!(fixture.session.history_state(), history);
        }
        fixture
            .storage
            .write_atomic(&target, &fixture.bytes, &OperationContext::default())
            .unwrap();
        assert_eq!(
            fixture
                .session
                .read_resource_blob(
                    &fixture.principal,
                    &fixture.request(),
                    &OperationContext::default()
                )
                .await
                .unwrap()
                .bytes,
            fixture.bytes
        );
    });
}

#[test]
fn read_races_preserve_allocation_bound_cancellation_and_project_generation() {
    pollster::block_on(async {
        for case in 0..3 {
            let fixture = Fixture::new().await;
            let state = fixture.session.state().clone();
            let target = object_path(BlobId::for_bytes(&fixture.bytes));
            let (injection, expected) = match case {
                0 => (ReadInjection::Grow, ProjectSessionErrorCode::BudgetExceeded),
                1 => (
                    ReadInjection::CancelAfterRead,
                    ProjectSessionErrorCode::Cancelled,
                ),
                _ => {
                    let bytes = fixture
                        .storage
                        .inner
                        .read(&path(HEAD), &OperationContext::default())
                        .unwrap();
                    let mut head: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                    head["generation"] = serde_json::json!(fixture.session.revision().value() + 1);
                    (
                        ReadInjection::ChangeHead(serde_json::to_vec(&head).unwrap()),
                        ProjectSessionErrorCode::RevisionConflict,
                    )
                }
            };
            *fixture.storage.injection.lock().unwrap() = Some((target, injection));
            let error = fixture
                .session
                .read_resource_blob(
                    &fixture.principal,
                    &fixture.request(),
                    &OperationContext::default(),
                )
                .await
                .unwrap_err();
            assert_eq!(error.code(), expected, "{error}");
            assert_eq!(fixture.session.state(), &state);
            assert_eq!(fixture.session.revision(), ProjectRevision::INITIAL);
            assert!(
                fixture
                    .storage
                    .reads
                    .lock()
                    .unwrap()
                    .iter()
                    .filter(|(path, _)| path.starts_with(".cell/objects/"))
                    .all(|(_, budget)| *budget == Some(64))
            );
        }
    });
}

#[test]
fn read_only_reopen_accepts_equivalent_head_json_and_reads_the_same_exact_revision() {
    pollster::block_on(async {
        let fixture = Fixture::new().await;
        let request = fixture.request();
        let state = fixture.session.state().clone();
        let bytes = fixture
            .storage
            .inner
            .read(&path(HEAD), &OperationContext::default())
            .unwrap();
        let head: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        fixture
            .storage
            .write_atomic(
                &path(HEAD),
                &serde_json::to_vec_pretty(&head).unwrap(),
                &OperationContext::default(),
            )
            .unwrap();
        let reopened = ProjectResourceSession::open(
            fixture.session.into_storage(),
            ProjectAccessMode::ReadOnly,
            SequenceIdGenerator::new(640_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        assert_eq!(reopened.access_mode(), ProjectAccessMode::ReadOnly);
        assert_eq!(reopened.state(), &state);
        let history = reopened.history_state();
        let response = reopened
            .read_resource_blob(&fixture.principal, &request, &OperationContext::default())
            .await
            .unwrap();
        assert_eq!(response.bytes, fixture.bytes);
        assert_eq!(response.revision, fixture.old);
        assert_eq!(reopened.state(), &state);
        assert_eq!(reopened.history_state(), history);
    });
}
#[cfg(not(target_arch = "wasm32"))]
mod desktop_query_port_tests {
    use std::path::PathBuf;

    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_project::{
        DesktopProjectSession, ImportBudget, ProjectAccessMode, ProjectCommand,
        ProjectCommandStatus, ProjectEntryRef, ProjectResourceBlobRequest, ProjectRevision,
        ProjectSessionCommandPort, ProjectSessionErrorCode, ProjectSessionQueryPort,
    };
    use cell_storage::{DesktopFsStorage, OperationContext, StorageScheme};
    use db::{BlobId, ProjectManifest, ProjectWorkspace, ResourceCatalog, ResourceRepository};

    use super::graph_support;

    async fn imported_project(
        first_id: u128,
    ) -> (tempfile::TempDir, PathBuf, DesktopProjectSession, Vec<u8>) {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("ResourceRead.cell");
        let mut ids = SequenceIdGenerator::new(first_id);
        let project = ids.generate();
        let workspace = ProjectWorkspace::create(
            &root,
            ProjectManifest::new(project, "Desktop resource read"),
        )
        .unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(
                StorageScheme::Project,
                workspace.layout().resource_storage_root(),
            )
            .build()
            .unwrap();
        let repository = ResourceRepository::create(
            storage,
            SequenceIdGenerator::new(first_id),
            "Desktop resource read",
        )
        .await
        .unwrap();
        assert_eq!(repository.catalog().project_id, project);
        crate::current_project_fixture::initialize(&root);
        let session = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        session
            .register_domain_adapter(graph_support::adapter())
            .unwrap();
        let revision = session.revision();
        let context = OperationContext::default();
        let run = session
            .begin_import(ImportBudget::default(), revision, context.clone())
            .await
            .unwrap();
        let bytes = vec![graph_support::BLOCK_BYTE; 64 * 1024];
        let blob = session
            .stage_import_blob(&run, &bytes, context.clone())
            .await
            .unwrap();
        let seal = session.seal_import(&run, context.clone()).await.unwrap();
        let plan = session
            .prepare_import_graph(
                seal,
                graph_support::graph(blob),
                ProjectEntryRef::Project { id: project },
                "Import desktop resource read fixture".into(),
                revision,
                context,
            )
            .await
            .unwrap();
        let result = session.apply_prepared(plan).await.unwrap();
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        assert_eq!(session.revision().value(), revision.value() + 1);
        (temporary, root, session, bytes)
    }

    fn model_request(
        catalog: &ResourceCatalog,
        project_revision: ProjectRevision,
        max_bytes: u64,
    ) -> ProjectResourceBlobRequest {
        let model = catalog
            .assets
            .values()
            .find(|asset| asset.display_name == "model")
            .unwrap();
        ProjectResourceBlobRequest {
            project: catalog.project_id,
            asset: model.id,
            revision: model.current_revision.unwrap(),
            role: "geometry/0".into(),
            max_bytes,
            expected_project_revision: Some(project_revision),
        }
    }

    async fn assert_all_roles(
        port: &dyn ProjectSessionQueryPort,
        catalog: &ResourceCatalog,
        project_revision: ProjectRevision,
        block_bytes: &[u8],
    ) {
        assert_eq!(catalog.assets.len(), 4);
        let mut content_reads = 0;
        let mut block_reads = 0;
        for asset in catalog.assets.values() {
            let asset_revision = asset.current_revision.unwrap();
            for reference in &catalog.revisions[&asset_revision].blobs {
                let result = port
                    .read_resource_blob(
                        ProjectResourceBlobRequest {
                            project: catalog.project_id,
                            asset: asset.id,
                            revision: asset_revision,
                            role: reference.role.clone(),
                            max_bytes: reference.len,
                            expected_project_revision: Some(project_revision),
                        },
                        OperationContext::default().with_budget(reference.len),
                    )
                    .await
                    .unwrap();
                assert_eq!(result.project, catalog.project_id);
                assert_eq!(result.project_revision, project_revision);
                assert_eq!(result.asset, asset.id);
                assert_eq!(result.revision, asset_revision);
                assert_eq!(result.role, reference.role);
                assert_eq!(result.blob, reference.blob);
                assert_eq!(result.bytes.len() as u64, reference.len);
                assert_eq!(BlobId::for_bytes(&result.bytes), reference.blob);
                if reference.role == "content" {
                    content_reads += 1;
                    let document: graph_support::TestDocument =
                        serde_json::from_slice(&result.bytes).unwrap();
                    assert_eq!(document.asset, Some(asset.id));
                    assert_eq!(document.kind, asset.kind);
                } else {
                    block_reads += 1;
                    assert!(matches!(reference.role.as_str(), "geometry/0" | "pixels/0"));
                    assert_eq!(result.bytes, block_bytes);
                }
            }
        }
        assert_eq!(content_reads, 4);
        assert_eq!(block_reads, 2);
    }

    #[test]
    fn desktop_query_port_reads_published_roles_and_read_only_reopen_without_mutation() {
        pollster::block_on(async {
            let (_temporary, root, session, bytes) = imported_project(200_001).await;
            let revision = session.revision();
            let port: &dyn ProjectSessionQueryPort = &session;
            let catalog = port.current_catalog().unwrap();
            let history = port.history_state().unwrap();
            let snapshot = port.current_explorer_snapshot().unwrap();
            let head = std::fs::read(root.join(".cell/HEAD.json")).unwrap();

            assert_all_roles(port, &catalog, revision, &bytes).await;
            assert_eq!(port.current_catalog().unwrap(), catalog);
            assert_eq!(port.history_state().unwrap(), history);
            assert_eq!(port.current_explorer_snapshot().unwrap(), snapshot);
            assert_eq!(session.revision(), revision);
            assert_eq!(std::fs::read(root.join(".cell/HEAD.json")).unwrap(), head);

            drop(session);
            let reopened = DesktopProjectSession::open(&root, ProjectAccessMode::ReadOnly)
                .await
                .unwrap();
            let port: &dyn ProjectSessionQueryPort = &reopened;
            assert_eq!(port.access_mode().unwrap(), ProjectAccessMode::ReadOnly);
            assert_eq!(port.current_catalog().unwrap(), catalog);
            let history = port.history_state().unwrap();
            let snapshot = port.current_explorer_snapshot().unwrap();
            assert_all_roles(port, &catalog, revision, &bytes).await;
            assert_eq!(port.current_catalog().unwrap(), catalog);
            assert_eq!(port.history_state().unwrap(), history);
            assert_eq!(port.current_explorer_snapshot().unwrap(), snapshot);
            assert_eq!(reopened.revision(), revision);
            assert_eq!(std::fs::read(root.join(".cell/HEAD.json")).unwrap(), head);
        });
    }

    #[test]
    fn desktop_query_port_rejects_other_project_and_stale_read_only_session() {
        pollster::block_on(async {
            let (_temporary, root, writer, bytes) = imported_project(400_001).await;
            let (_other_temporary, _other_root, other, _) = imported_project(600_001).await;
            assert_ne!(writer.manifest().project_id, other.manifest().project_id);
            let catalog = writer.current_catalog();
            let before_revision = writer.revision();
            let before_head = std::fs::read(root.join(".cell/HEAD.json")).unwrap();
            let other_catalog = other.current_catalog();
            let other_history = other.history_state();
            let request = model_request(&catalog, before_revision, bytes.len() as u64);
            let error = ProjectSessionQueryPort::read_resource_blob(
                &other,
                request.clone(),
                OperationContext::default(),
            )
            .await
            .err()
            .unwrap();
            assert_eq!(
                error.code(),
                ProjectSessionErrorCode::InvalidTarget,
                "{error}"
            );
            assert_eq!(other.current_catalog(), other_catalog);
            assert_eq!(other.history_state(), other_history);
            assert_eq!(
                std::fs::read(root.join(".cell/HEAD.json")).unwrap(),
                before_head
            );

            let observer = DesktopProjectSession::open(&root, ProjectAccessMode::ReadOnly)
                .await
                .unwrap();
            let observer_catalog = observer.current_catalog();
            let observer_history = observer.history_state();
            let result = ProjectSessionQueryPort::read_resource_blob(
                &observer,
                request.clone(),
                OperationContext::default(),
            )
            .await
            .unwrap();
            assert_eq!(result.bytes, bytes);
            let published = writer
                .execute_command(
                    ProjectCommand::CreateFolder {
                        parent: ProjectEntryRef::Project {
                            id: writer.manifest().project_id,
                        },
                        name: "After observer opened".into(),
                    },
                    "Advance writer Head",
                )
                .unwrap();
            assert_eq!(
                published.status,
                ProjectCommandStatus::Applied,
                "{published:?}"
            );
            let current_revision = writer.revision();
            assert_eq!(current_revision.value(), before_revision.value() + 1);
            let current_head = std::fs::read(root.join(".cell/HEAD.json")).unwrap();
            assert_ne!(current_head, before_head);

            // The observer's expected revision still matches its in-memory revision;
            // the disk Head check must detect the other session's later publication.
            let error = ProjectSessionQueryPort::read_resource_blob(
                &observer,
                request,
                OperationContext::default(),
            )
            .await
            .err()
            .unwrap();
            assert_eq!(
                error.code(),
                ProjectSessionErrorCode::RevisionConflict,
                "{error}"
            );
            assert_eq!(observer.revision(), before_revision);
            assert_eq!(observer.current_catalog(), observer_catalog);
            assert_eq!(observer.history_state(), observer_history);
            assert_eq!(
                std::fs::read(root.join(".cell/HEAD.json")).unwrap(),
                current_head
            );
            drop(observer);

            let reopened = DesktopProjectSession::open(&root, ProjectAccessMode::ReadOnly)
                .await
                .unwrap();
            let current_catalog = reopened.current_catalog();
            let result = ProjectSessionQueryPort::read_resource_blob(
                &reopened,
                model_request(&current_catalog, current_revision, bytes.len() as u64),
                OperationContext::default(),
            )
            .await
            .unwrap();
            assert_eq!(result.project_revision, current_revision);
            assert_eq!(result.bytes, bytes);
            assert_eq!(
                std::fs::read(root.join(".cell/HEAD.json")).unwrap(),
                current_head
            );
        });
    }
}
