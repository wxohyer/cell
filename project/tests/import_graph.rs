#![cfg(not(target_arch = "wasm32"))]

#[path = "support/import_graph.rs"]
mod graph_support;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, ScopePath, SubjectSelector};
use cell_project::{
    ImportAssetIdentity, ImportAssetTarget, ImportBudget, ImportCandidateGraph, ImportRun,
    PreparedProjectCommand, ProjectAccessMode, ProjectChange, ProjectCommand,
    ProjectCommandRequest, ProjectCommandStatus, ProjectEntryRef, ProjectErrorCode,
    ProjectResourceSession, ProjectResourceState, SealedImport, StagedBlob,
};
use cell_storage::{
    ByteRange, MemoryStorage, OperationContext, Storage, StorageCapabilities, StorageError,
    StorageMetadata, StorageMutation, StorageScheme, VirtualPath,
};
use db::{AssetId, AssetKind, AssetPath, BlobId, BlobReference, HistoryLimits, ResourceCatalog};
use graph_support::{BLOCK_BYTE, TestAdapter, TestDocument, adapter, candidate, graph, key};

#[derive(Default)]
struct ProbeInner {
    storage: MemoryStorage,
    mutations: AtomicUsize,
    head_writes: AtomicUsize,
    max_read: AtomicUsize,
    max_batch: AtomicUsize,
    fail_head: AtomicBool,
    paths: Mutex<BTreeMap<VirtualPath, usize>>,
    reads: Mutex<BTreeMap<VirtualPath, usize>>,
    bounded_blocks: Mutex<BTreeSet<VirtualPath>>,
}

#[derive(Clone, Default)]
struct ProbeStorage(Arc<ProbeInner>);

fn path(value: &str) -> VirtualPath {
    VirtualPath::new(StorageScheme::Project, value).unwrap()
}

fn canonical(hash: BlobId) -> VirtualPath {
    let hex = hash.hex();
    path(&format!(".cell/objects/{}/{hex}", &hex[..2]))
}

fn staged(hash: BlobId) -> VirtualPath {
    path(&format!(".cell/publication/objects/{}", hash.hex()))
}

impl ProbeStorage {
    fn mutations(&self) -> usize {
        self.0.mutations.load(Ordering::SeqCst)
    }

    fn head(&self) -> Vec<u8> {
        self.read(&path(".cell/HEAD.json"), &OperationContext::default())
            .unwrap()
    }

    fn recorded(&self, target: &VirtualPath) {
        *self
            .0
            .paths
            .lock()
            .unwrap()
            .entry(target.clone())
            .or_default() += 1;
        if target.path() == ".cell/HEAD.json" {
            self.0.head_writes.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn fail_head_if_requested(
        &self,
        targets: impl Iterator<Item = VirtualPath>,
    ) -> Result<(), StorageError> {
        if targets
            .into_iter()
            .any(|target| target.path() == ".cell/HEAD.json")
            && self.0.fail_head.swap(false, Ordering::SeqCst)
        {
            return Err(StorageError::InjectedFailure("before imported graph Head"));
        }
        Ok(())
    }
}

impl Storage for ProbeStorage {
    fn capabilities(&self, scheme: StorageScheme) -> Result<StorageCapabilities, StorageError> {
        self.0.storage.capabilities(scheme)
    }

    fn read(
        &self,
        target: &VirtualPath,
        context: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        let metadata = self.0.storage.metadata(target)?;
        // Catalogs and historical descriptors can exceed the new block limit.
        // The streaming assertion applies to the staged payloads named by the fixture.
        if metadata.len >= 1024 * 1024 && self.0.bounded_blocks.lock().unwrap().contains(target) {
            assert!(
                context
                    .byte_budget
                    .is_some_and(|limit| limit <= 4 * 1024 * 1024),
                "unbounded large block read: {target}"
            );
        }
        let bytes = self.0.storage.read(target, context)?;
        *self
            .0
            .reads
            .lock()
            .unwrap()
            .entry(target.clone())
            .or_default() += 1;
        self.0.max_read.fetch_max(bytes.len(), Ordering::SeqCst);
        Ok(bytes)
    }

    fn read_range(
        &self,
        target: &VirtualPath,
        range: ByteRange,
        context: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        self.0.storage.read_range(target, range, context)
    }

    fn write_atomic(
        &self,
        target: &VirtualPath,
        bytes: &[u8],
        context: &OperationContext,
    ) -> Result<(), StorageError> {
        self.0.mutations.fetch_add(1, Ordering::SeqCst);
        self.fail_head_if_requested(std::iter::once(target.clone()))?;
        self.0.storage.write_atomic(target, bytes, context)?;
        self.recorded(target);
        Ok(())
    }

    fn apply_batch_atomic(
        &self,
        mutations: &[StorageMutation],
        context: &OperationContext,
    ) -> Result<(), StorageError> {
        self.0.mutations.fetch_add(1, Ordering::SeqCst);
        self.fail_head_if_requested(mutations.iter().map(|mutation| mutation.path().clone()))?;
        self.0.max_batch.fetch_max(
            mutations
                .iter()
                .map(|mutation| match mutation {
                    StorageMutation::Write { bytes, .. } => bytes.len(),
                    StorageMutation::Remove { .. } => 0,
                })
                .sum(),
            Ordering::SeqCst,
        );
        self.0.storage.apply_batch_atomic(mutations, context)?;
        for mutation in mutations {
            self.recorded(mutation.path());
        }
        Ok(())
    }

    fn metadata(&self, target: &VirtualPath) -> Result<StorageMetadata, StorageError> {
        self.0.storage.metadata(target)
    }

    fn list(&self, directory: &VirtualPath) -> Result<Vec<StorageMetadata>, StorageError> {
        self.0.storage.list(directory)
    }

    fn copy(
        &self,
        source: &VirtualPath,
        target: &VirtualPath,
        context: &OperationContext,
    ) -> Result<(), StorageError> {
        self.0.mutations.fetch_add(1, Ordering::SeqCst);
        self.0.storage.copy(source, target, context)
    }

    fn move_path(
        &self,
        source: &VirtualPath,
        target: &VirtualPath,
        context: &OperationContext,
    ) -> Result<(), StorageError> {
        self.0.mutations.fetch_add(1, Ordering::SeqCst);
        self.0.storage.move_path(source, target, context)
    }

    fn remove(&self, target: &VirtualPath) -> Result<(), StorageError> {
        self.0.mutations.fetch_add(1, Ordering::SeqCst);
        self.0.storage.remove(target)
    }

    fn flush(&self, scheme: StorageScheme) -> Result<(), StorageError> {
        self.0.mutations.fetch_add(1, Ordering::SeqCst);
        self.0.storage.flush(scheme)
    }
}

fn catalog() -> (
    ResourceCatalog,
    PrincipalContext,
    PrincipalContext,
    SequenceIdGenerator,
) {
    let mut ids = SequenceIdGenerator::new(510_000);
    let project = ids.generate();
    let principal = PrincipalContext::new(ids.generate());
    let other = PrincipalContext::new(ids.generate());
    let mut catalog = ResourceCatalog::new(project, "Import graph regression");
    let scope = "project"
        .parse::<ScopePath>()
        .unwrap()
        .child(project.to_string())
        .unwrap();
    for subject in [&principal, &other] {
        for capability in [
            "asset.view",
            "project.resource.import",
            "project.resource.create",
            "project.resource.delete",
            "project.resource.restore",
            "project.domain.edit",
            "project.domain.commit",
        ] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(subject.principal()),
                    capability.parse().unwrap(),
                    scope.clone(),
                    Effect::Allow,
                ))
                .unwrap();
        }
    }
    (catalog, principal, other, ids)
}

struct Fixture {
    session: ProjectResourceSession<ProbeStorage, SequenceIdGenerator>,
    principal: PrincipalContext,
    other: PrincipalContext,
    commands: SequenceIdGenerator,
    adapter: Arc<TestAdapter>,
}

impl Fixture {
    async fn new(limits: HistoryLimits) -> Self {
        let (catalog, principal, other, _) = catalog();
        Self::from_state(
            ProjectResourceState::new(catalog, Default::default()).unwrap(),
            principal,
            other,
            ProbeStorage::default(),
            limits,
        )
        .await
    }

    async fn from_state(
        state: ProjectResourceState,
        principal: PrincipalContext,
        other: PrincipalContext,
        storage: ProbeStorage,
        limits: HistoryLimits,
    ) -> Self {
        let mut session = ProjectResourceSession::create(
            storage,
            state,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(610_000),
            limits,
        )
        .await
        .unwrap();
        let adapter = adapter();
        session.register_domain_adapter(adapter.clone()).unwrap();
        Self {
            session,
            principal,
            other,
            commands: SequenceIdGenerator::new(710_000),
            adapter,
        }
    }

    fn request(&mut self, command: ProjectCommand) -> ProjectCommandRequest {
        ProjectCommandRequest {
            command_id: self.commands.generate(),
            expected_revision: self.session.revision(),
            principal: self.principal.clone(),
            label: "Import graph test".into(),
            merge_key: None,
            dry_run: false,
            command,
        }
    }

    fn import_request(&mut self) -> ProjectCommandRequest {
        self.request(ProjectCommand::ImportResourceGraph {
            destination: ProjectEntryRef::Project {
                id: self.session.state().catalog.project_id,
            },
        })
    }

    async fn sealed(
        &mut self,
        bytes: Option<&[u8]>,
    ) -> (ImportRun, SealedImport, Option<StagedBlob>) {
        let context = OperationContext::default();
        let run = self
            .session
            .begin_import(
                &self.principal,
                self.session.revision(),
                ImportBudget::default(),
                &context,
            )
            .await
            .unwrap();
        let blob = match bytes {
            Some(bytes) => Some(
                self.session
                    .stage_import_blob(&run, &self.principal, bytes, &context)
                    .await
                    .unwrap(),
            ),
            None => None,
        };
        if let Some(blob) = &blob {
            self.session
                .storage()
                .0
                .bounded_blocks
                .lock()
                .unwrap()
                .extend([canonical(blob.blob_id()), staged(blob.blob_id())]);
        }
        let seal = self
            .session
            .seal_import(&run, &self.principal, &context)
            .await
            .unwrap();
        (run, seal, blob)
    }

    async fn prepare(
        &mut self,
        seal: SealedImport,
        graph: ImportCandidateGraph,
        context: &OperationContext,
    ) -> Result<PreparedProjectCommand<SequenceIdGenerator>, cell_project::ProjectCommandError>
    {
        let request = self.import_request();
        self.session
            .prepare_import_graph(&request, seal, graph, context)
            .await
    }
}

fn assert_blobs(session: &ProjectResourceSession<ProbeStorage, SequenceIdGenerator>) {
    for revision in session.state().catalog.revisions.values() {
        for blob in &revision.blobs {
            let bytes = session
                .storage()
                .read(
                    &canonical(blob.blob),
                    &OperationContext::default().with_budget(blob.len),
                )
                .unwrap();
            assert_eq!(bytes.len() as u64, blob.len);
            assert_eq!(BlobId::for_bytes(&bytes), blob.blob);
        }
    }
}

#[test]
fn four_node_graph_prepares_without_writes_and_publishes_one_history_entry() {
    pollster::block_on(async {
        let mut f = Fixture::new(HistoryLimits::new(8, 64 * 1024).unwrap()).await;
        let bytes = vec![BLOCK_BYTE; 4 * 1024 * 1024];
        let (_, seal, blob) = f.sealed(Some(&bytes)).await;
        let blob = blob.unwrap();
        let hash = blob.blob_id();
        assert_eq!(seal.stats().unique_chunks, 1);
        let writes = f.session.storage().mutations();
        let old_head = f.session.storage().head();
        let old_state = f.session.state().clone();
        let prepared = f
            .prepare(seal, graph(blob), &OperationContext::default())
            .await
            .unwrap();
        let identities = prepared.imported_assets();
        let reviewed = prepared.changes().to_vec();
        assert_eq!(identities.len(), 4);
        assert!(prepared.estimated_size_bytes() < 64 * 1024);
        assert_eq!(
            f.session.storage().mutations(),
            writes,
            "prepare wrote durable state"
        );
        assert_eq!(f.session.storage().head(), old_head);
        assert_eq!(*f.session.state(), old_state);
        assert_eq!(f.session.history_state().undo_len, 0);
        assert!(matches!(
            f.session.storage().metadata(&canonical(hash)),
            Err(StorageError::NotFound(_))
        ));
        let roles = f.adapter.validated_roles.lock().unwrap().clone();
        assert_eq!(
            roles.len(),
            2,
            "a shared block must be domain-validated for each owner/role"
        );
        assert!(roles.iter().any(
            |(asset, role, seen)| *asset == identities[&key("model")].asset
                && role == "geometry/0"
                && *seen == hash
        ));
        assert!(roles.iter().any(|(asset, role, seen)| *asset
            == identities[&key("texture")].asset
            && role == "pixels/0"
            && *seen == hash));
        assert_eq!(
            reviewed
                .iter()
                .filter(|change| matches!(change, ProjectChange::AssetDependenciesChanged { .. }))
                .count(),
            3
        );
        let heads = f.session.storage().0.head_writes.load(Ordering::SeqCst);
        let result = f.session.apply_prepared(prepared).await;
        assert_eq!(
            result.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            result.diagnostics
        );
        assert_eq!(result.diff.changes, reviewed);
        assert_eq!(result.revision.value(), 1);
        assert_eq!(result.history.undo_len, 1);
        assert_eq!(
            f.session.storage().0.head_writes.load(Ordering::SeqCst),
            heads + 1
        );
        assert_eq!(
            f.session.storage().0.paths.lock().unwrap()[&canonical(hash)],
            1
        );
        assert_eq!(
            f.session.storage().0.max_read.load(Ordering::SeqCst),
            bytes.len()
        );
        assert!(f.session.storage().0.max_batch.load(Ordering::SeqCst) < 64 * 1024);
        assert_eq!(f.session.state().catalog.assets.len(), 4);
        assert_eq!(f.session.state().catalog.dependencies.len(), 3);
        for (source, target, pinned) in [
            ("source", "model", true),
            ("model", "material", false),
            ("material", "texture", true),
        ] {
            assert!(f.session.state().catalog.dependencies.iter().any(|edge| {
                edge.source == identities[&key(source)].asset
                    && edge.target == identities[&key(target)].asset
                    && edge.pinned_revision
                        == if pinned {
                            identities[&key(target)].revision
                        } else {
                            None
                        }
            }));
        }
        assert!(
            f.session
                .state()
                .working_copies
                .values()
                .all(|copy| !copy.dirty && copy.bytes.len() < 4096)
        );
        assert_blobs(&f.session);
        let imported_catalog = f.session.state().catalog.clone();
        let undo = f.request(ProjectCommand::Undo);
        let result = f.session.execute(&undo).await;
        assert_eq!(
            result.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            result.diagnostics
        );
        assert_eq!(result.revision.value(), 2);
        assert!(f.session.state().catalog.assets.is_empty());
        assert_eq!(f.session.state().catalog.retired_assets.len(), 4);
        assert!(f.session.state().catalog.dependencies.is_empty());
        assert_eq!(result.history.redo_len, 1);
        let redo = f.request(ProjectCommand::Redo);
        let result = f.session.execute(&redo).await;
        assert_eq!(
            result.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            result.diagnostics
        );
        assert_eq!(result.revision.value(), 3);
        assert_eq!(f.session.state().catalog.assets, imported_catalog.assets);
        assert_eq!(
            f.session.state().catalog.dependencies,
            imported_catalog.dependencies
        );
        assert_eq!(
            f.session.storage().0.paths.lock().unwrap()[&canonical(hash)],
            1,
            "redo rewrote a retained block"
        );
        let expected = f.session.state().clone();
        let storage = f.session.into_storage();
        let reopened = ProjectResourceSession::open(
            storage,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(810_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        assert_eq!(reopened.revision().value(), 3);
        assert_eq!(*reopened.state(), expected);
        assert_blobs(&reopened);
    });
}

#[test]
fn cancelled_foreign_and_stale_prepared_graphs_never_publish() {
    pollster::block_on(async {
        for scenario in [
            "cancel_run",
            "cancel_context",
            "foreign_session",
            "foreign_principal",
            "stale_head",
        ] {
            let mut f = Fixture::new(HistoryLimits::default()).await;
            let (run, seal, blob) = f.sealed(Some(&[BLOCK_BYTE; 64])).await;
            let context = OperationContext::default();
            if scenario == "foreign_principal" {
                let mut request = f.import_request();
                request.principal = f.other.clone();
                let writes = f.session.storage().mutations();
                let error = f
                    .session
                    .prepare_import_graph(&request, seal, graph(blob.unwrap()), &context)
                    .await
                    .err()
                    .unwrap();
                assert_eq!(error.code, ProjectErrorCode::PermissionDenied);
                assert_eq!(f.session.storage().mutations(), writes);
                continue;
            }
            let prepared = f
                .prepare(seal, graph(blob.unwrap()), &context)
                .await
                .unwrap();
            if scenario == "cancel_run" {
                f.session
                    .cancel_import(&run, &f.principal, &context)
                    .await
                    .unwrap();
            } else if scenario == "cancel_context" {
                context.cancellation.cancel();
            } else if scenario == "stale_head" {
                let request = f.request(ProjectCommand::CreateFolder {
                    parent: ProjectEntryRef::Project {
                        id: f.session.state().catalog.project_id,
                    },
                    name: "Later".into(),
                });
                assert_eq!(
                    f.session.execute(&request).await.status,
                    ProjectCommandStatus::Applied
                );
            }
            let head = f.session.storage().head();
            let state = f.session.state().clone();
            let writes = f.session.storage().mutations();
            let result = if scenario == "foreign_session" {
                let mut other = ProjectResourceSession::open(
                    f.session.storage().clone(),
                    ProjectAccessMode::Writable,
                    SequenceIdGenerator::new(910_000),
                    HistoryLimits::default(),
                )
                .await
                .unwrap();
                other.register_domain_adapter(adapter()).unwrap();
                other.apply_prepared(prepared).await
            } else {
                f.session.apply_prepared(prepared).await
            };
            assert_ne!(result.status, ProjectCommandStatus::Applied, "{scenario}");
            if scenario == "cancel_context" {
                assert_eq!(result.diagnostics[0].code, ProjectErrorCode::Cancelled);
            }
            assert_eq!(f.session.storage().head(), head, "{scenario}");
            assert_eq!(*f.session.state(), state, "{scenario}");
            assert_eq!(f.session.storage().mutations(), writes, "{scenario}");
        }
    });
}

#[test]
fn missing_or_same_length_corrupt_staging_is_rejected_before_and_after_prepare() {
    pollster::block_on(async {
        for after_prepare in [false, true] {
            for missing in [false, true] {
                let mut f = Fixture::new(HistoryLimits::default()).await;
                let (_, seal, blob) = f.sealed(Some(&[BLOCK_BYTE; 64])).await;
                let blob = blob.unwrap();
                let target = staged(blob.blob_id());
                let graph = graph(blob);
                let head = f.session.storage().head();
                if after_prepare {
                    let prepared = f
                        .prepare(seal, graph, &OperationContext::default())
                        .await
                        .unwrap();
                    damage(f.session.storage(), &target, missing, 64);
                    let writes = f.session.storage().mutations();
                    assert_ne!(
                        f.session.apply_prepared(prepared).await.status,
                        ProjectCommandStatus::Applied
                    );
                    assert_eq!(f.session.storage().mutations(), writes);
                } else {
                    damage(f.session.storage(), &target, missing, 64);
                    let writes = f.session.storage().mutations();
                    assert!(
                        f.prepare(seal, graph, &OperationContext::default())
                            .await
                            .is_err()
                    );
                    assert_eq!(f.session.storage().mutations(), writes);
                }
                assert_eq!(f.session.storage().head(), head);
                assert_eq!(f.session.revision().value(), 0);
                assert!(f.session.state().catalog.assets.is_empty());
                assert_eq!(f.session.history_state().undo_len, 0);
            }
        }
    });
}

fn damage(storage: &ProbeStorage, target: &VirtualPath, missing: bool, len: usize) {
    if missing {
        storage.remove(target).unwrap();
    } else {
        storage
            .write_atomic(target, &vec![99; len], &OperationContext::default())
            .unwrap();
    }
}

#[test]
fn invalid_graphs_fail_without_writes_or_author_changes() {
    pollster::block_on(async {
        for scenario in [
            "duplicate_key",
            "duplicate_path",
            "file_parent",
            "cycle",
            "absent_candidate",
            "wrong_kind",
            "primary_role",
            "duplicate_role",
            "unused_block",
            "invalid_descriptor",
            "invalid_block",
            "foreign_blob",
        ] {
            let mut f = Fixture::new(HistoryLimits::default()).await;
            let bytes = if scenario == "invalid_block" {
                [99; 64]
            } else {
                [BLOCK_BYTE; 64]
            };
            let (_, seal, blob) = f.sealed(Some(&bytes)).await;
            let mut graph = graph(blob.unwrap());
            match scenario {
                "duplicate_key" => graph.assets[1].key = graph.assets[0].key.clone(),
                "duplicate_path" => graph.assets[1].path = graph.assets[0].path.clone(),
                "file_parent" => {
                    graph.assets[0].path = AssetPath::new("parent").unwrap();
                    graph.assets[1].path = AssetPath::new("parent/child").unwrap();
                }
                "cycle" => {
                    graph.assets[3]
                        .bindings
                        .insert("link".into(), ImportAssetTarget::candidate(key("source")));
                }
                "absent_candidate" => {
                    graph.assets[1].bindings.insert(
                        "material".into(),
                        ImportAssetTarget::candidate(key("missing")),
                    );
                }
                "wrong_kind" => {
                    graph.assets[1].bindings.insert(
                        "material".into(),
                        ImportAssetTarget::candidate(key("texture")),
                    );
                }
                "primary_role" => graph.assets[1].blobs[0].role = "content".into(),
                "duplicate_role" => {
                    let duplicate = graph.assets[1].blobs[0].clone();
                    graph.assets[1].blobs.push(duplicate);
                }
                "unused_block" => {
                    graph.assets[1].blobs.clear();
                    graph.assets[3].blobs.clear();
                }
                "invalid_descriptor" => graph.assets[0].document = b"invalid json".to_vec(),
                "foreign_blob" => {
                    let (_, _, foreign) = f.sealed(Some(&[BLOCK_BYTE; 64])).await;
                    graph.assets[1].blobs[0].blob = foreign.unwrap();
                }
                "invalid_block" => {}
                _ => unreachable!(),
            }
            let writes = f.session.storage().mutations();
            let head = f.session.storage().head();
            assert!(
                f.prepare(seal, graph, &OperationContext::default())
                    .await
                    .is_err(),
                "{scenario}"
            );
            assert_eq!(f.session.storage().mutations(), writes, "{scenario}");
            assert_eq!(f.session.storage().head(), head, "{scenario}");
            assert!(f.session.state().catalog.assets.is_empty(), "{scenario}");
            assert_eq!(f.session.history_state().undo_len, 0);
        }
    });
}

#[test]
fn graph_budgets_cover_expanded_metadata_actual_references_and_history() {
    pollster::block_on(async {
        for scenario in [
            "descriptor",
            "assets",
            "path_depth",
            "folder_count",
            "metadata",
            "references",
            "label",
            "history",
        ] {
            let limits = if scenario == "history" {
                HistoryLimits::new(4, 1).unwrap()
            } else {
                HistoryLimits::default()
            };
            let mut f = Fixture::new(limits).await;
            let (_, seal, _) = f.sealed(None).await;
            let mut graph = ImportCandidateGraph {
                assets: vec![candidate("plain", AssetKind::Material)],
                ..Default::default()
            };
            let mut request = f.import_request();
            match scenario {
                "descriptor" => {
                    graph.assets[0].document = vec![0; cell_project::IMPORT_DESCRIPTOR_BYTES + 1]
                }
                "assets" => {
                    graph.assets =
                        vec![graph.assets[0].clone(); cell_project::IMPORT_GRAPH_ASSETS + 1]
                }
                "path_depth" => {
                    graph.assets[0].path = AssetPath::new(vec!["a"; 33].join("/")).unwrap()
                }
                "folder_count" => {
                    graph.assets = (0..137)
                        .map(|i| {
                            let mut node = candidate(&format!("node{i}"), AssetKind::Material);
                            node.path = AssetPath::new(format!(
                                "root{i}/{}/asset",
                                vec!["a"; 30].join("/")
                            ))
                            .unwrap();
                            node
                        })
                        .collect()
                }
                "metadata" => {
                    graph.assets = (0..270)
                        .map(|i| {
                            let mut node = candidate(&format!("node{i}"), AssetKind::Material);
                            node.tags = (0..64)
                                .map(|tag| format!("{tag:02}{}", "x".repeat(250)))
                                .collect();
                            node
                        })
                        .collect()
                }
                "references" => {
                    let mut document = TestDocument::seed(AssetKind::Material);
                    let mut ids = SequenceIdGenerator::new(1_100_000);
                    document.direct_assets = (0..cell_project::IMPORT_GRAPH_REFERENCES + 1)
                        .map(|_| ids.generate())
                        .collect();
                    graph.assets[0].document = document.bytes();
                    assert!(graph.assets[0].document.len() < cell_project::IMPORT_DESCRIPTOR_BYTES);
                }
                "label" => request.label = "x".repeat(1025),
                "history" => {}
                _ => unreachable!(),
            }
            let writes = f.session.storage().mutations();
            let head = f.session.storage().head();
            let error = f
                .session
                .prepare_import_graph(&request, seal, graph, &OperationContext::default())
                .await
                .err()
                .unwrap_or_else(|| panic!("accepted {scenario}"));
            assert_eq!(
                error.code,
                ProjectErrorCode::BudgetExceeded,
                "{scenario}: {error}"
            );
            assert_eq!(f.session.storage().mutations(), writes, "{scenario}");
            assert_eq!(f.session.storage().head(), head, "{scenario}");
            assert!(f.session.state().catalog.assets.is_empty());
        }
    });
}

#[test]
fn interrupted_head_publication_recovers_the_whole_graph_once() {
    pollster::block_on(async {
        let mut f = Fixture::new(HistoryLimits::default()).await;
        let (_, seal, blob) = f.sealed(Some(&[BLOCK_BYTE; 64])).await;
        let prepared = f
            .prepare(seal, graph(blob.unwrap()), &OperationContext::default())
            .await
            .unwrap();
        let identities = prepared.imported_assets();
        let old_head = f.session.storage().head();
        let old_state = f.session.state().clone();
        let storage = f.session.storage().clone();
        storage.0.fail_head.store(true, Ordering::SeqCst);
        let result = f.session.apply_prepared(prepared).await;
        assert_ne!(result.status, ProjectCommandStatus::Applied);
        assert_eq!(
            result.diagnostics[0].code,
            ProjectErrorCode::RecoveryRequired
        );
        assert_eq!(storage.head(), old_head);
        assert_eq!(*f.session.state(), old_state);
        assert_eq!(f.session.history_state().undo_len, 0);
        assert!(f.session.recovery_required());
        drop(f.session);
        let reopened = ProjectResourceSession::open(
            storage.clone(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(1_200_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        assert_eq!(reopened.revision().value(), 1);
        assert_eq!(reopened.state().catalog.assets.len(), identities.len());
        assert_eq!(reopened.state().catalog.dependencies.len(), 3);
        for identity in identities.values() {
            assert_eq!(
                reopened.state().catalog.assets[&identity.asset].current_revision,
                identity.revision
            );
        }
        assert_blobs(&reopened);
        let head = storage.head();
        let writes = storage.0.head_writes.load(Ordering::SeqCst);
        drop(reopened);
        let again = ProjectResourceSession::open(
            storage.clone(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(1_300_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        assert_eq!(again.revision().value(), 1);
        assert_eq!(storage.head(), head);
        assert_eq!(storage.0.head_writes.load(Ordering::SeqCst), writes);
    });
}

async fn historical_pin_fixture() -> (Fixture, ImportAssetIdentity, BlobId) {
    historical_pin_fixture_with_roles(1).await
}

async fn historical_pin_fixture_with_roles(
    old_role_count: usize,
) -> (Fixture, ImportAssetIdentity, BlobId) {
    let (mut catalog, principal, other, mut ids) = catalog();
    let asset: AssetId = ids.generate();
    let old = ids.generate();
    let current = ids.generate();
    let now = chrono::Utc::now();
    let storage = ProbeStorage::default();
    let mut old_hash = None;
    for (revision, parent, size, note) in
        [(old, None, 64, "old"), (current, Some(old), 128, "current")]
    {
        let bytes = vec![BLOCK_BYTE; size];
        let hash = BlobId::for_bytes(&bytes);
        storage
            .write_atomic(&canonical(hash), &bytes, &OperationContext::default())
            .unwrap();
        if revision == old {
            old_hash = Some(hash);
        }
        let role_count = if revision == old { old_role_count } else { 1 };
        let geometry: Vec<_> = (0..role_count)
            .map(|index| BlobReference {
                role: format!("geometry/{index}"),
                blob: hash,
                len: size as u64,
            })
            .collect();
        let mut document = TestDocument::seed(AssetKind::Model);
        document.asset = Some(asset);
        document.note = note.into();
        document.blobs = geometry.clone();
        let bytes = document.bytes();
        let hash = BlobId::for_bytes(&bytes);
        storage
            .write_atomic(&canonical(hash), &bytes, &OperationContext::default())
            .unwrap();
        let mut blobs = vec![BlobReference {
            role: "content".into(),
            blob: hash,
            len: bytes.len() as u64,
        }];
        blobs.extend(geometry);
        catalog.revisions.insert(
            revision,
            db::AssetRevision {
                id: revision,
                asset_id: asset,
                parent,
                author: principal.principal(),
                created_at: now,
                message: note.into(),
                blobs,
            },
        );
    }
    catalog.assets.insert(
        asset,
        db::AssetRecord {
            id: asset,
            kind: AssetKind::Model,
            path: AssetPath::new("existing.cellmodel").unwrap(),
            display_name: "Existing model".into(),
            tags: Default::default(),
            current_revision: Some(current),
            created_at: now,
            updated_at: now,
        },
    );
    let state = ProjectResourceState::new(catalog, Default::default()).unwrap();
    let f = Fixture::from_state(state, principal, other, storage, HistoryLimits::default()).await;
    (
        f,
        ImportAssetIdentity {
            asset,
            revision: Some(old),
        },
        old_hash.unwrap(),
    )
}

#[test]
fn historical_pin_counts_logical_blob_roles_before_deduplication_or_reads() {
    pollster::block_on(async {
        let roles = cell_project::IMPORT_GRAPH_REFERENCES + 1;
        let (mut f, pinned, shared_hash) = historical_pin_fixture_with_roles(roles).await;
        f.session.state().validate().unwrap();
        let revision = &f.session.state().catalog.revisions[&pinned.revision.unwrap()];
        assert_eq!(revision.blobs.len(), roles + 1);
        assert_eq!(
            revision
                .blobs
                .iter()
                .map(|blob| &blob.role)
                .collect::<BTreeSet<_>>()
                .len(),
            roles + 1,
        );
        assert!(
            revision
                .blobs
                .iter()
                .skip(1)
                .all(|blob| blob.blob == shared_hash && blob.len == 64)
        );
        let (_, seal, _) = f.sealed(None).await;
        let mut source = candidate("many-role-pin", AssetKind::Custom("source-map".into()));
        source
            .bindings
            .insert("model".into(), ImportAssetTarget::Existing(pinned));
        let writes = f.session.storage().mutations();
        let head = f.session.storage().head();
        let state = f.session.state().clone();
        let canonical_reads = f.session.storage().0.reads.lock().unwrap().clone();
        let error = f
            .prepare(
                seal,
                ImportCandidateGraph {
                    assets: vec![source],
                    ..Default::default()
                },
                &OperationContext::default(),
            )
            .await
            .err()
            .expect("many roles sharing one hash must exceed the logical reference budget");
        assert_eq!(error.code, ProjectErrorCode::BudgetExceeded);
        assert!(
            error.message.contains("block reference budget"),
            "{}",
            error.message
        );
        assert_eq!(f.session.storage().mutations(), writes);
        assert_eq!(f.session.storage().head(), head);
        assert_eq!(*f.session.state(), state);
        assert_eq!(f.session.history_state().undo_len, 0);
        let reads = f.session.storage().0.reads.lock().unwrap();
        for blob in &state.catalog.revisions[&pinned.revision.unwrap()].blobs {
            let target = canonical(blob.blob);
            assert_eq!(
                reads.get(&target),
                canonical_reads.get(&target),
                "read a rejected version block: {target}"
            );
        }
    });
}

#[test]
fn existing_historical_pin_checks_old_blocks_at_prepare_and_apply() {
    pollster::block_on(async {
        for after_prepare in [false, true] {
            for missing in [false, true] {
                let (mut f, pinned, old_hash) = historical_pin_fixture().await;
                let (_, seal, _) = f.sealed(None).await;
                let mut source = candidate("new-source", AssetKind::Custom("source-map".into()));
                source
                    .bindings
                    .insert("model".into(), ImportAssetTarget::Existing(pinned));
                let graph = ImportCandidateGraph {
                    assets: vec![source],
                    ..Default::default()
                };
                let old_head = f.session.storage().head();
                let old_state = f.session.state().clone();
                if after_prepare {
                    let prepared = f
                        .prepare(seal, graph, &OperationContext::default())
                        .await
                        .unwrap();
                    damage(f.session.storage(), &canonical(old_hash), missing, 64);
                    let result = f.session.apply_prepared(prepared).await;
                    assert_ne!(result.status, ProjectCommandStatus::Applied);
                } else {
                    damage(f.session.storage(), &canonical(old_hash), missing, 64);
                    let writes = f.session.storage().mutations();
                    assert!(
                        f.prepare(seal, graph, &OperationContext::default())
                            .await
                            .is_err()
                    );
                    assert_eq!(f.session.storage().mutations(), writes);
                }
                assert_eq!(f.session.storage().head(), old_head);
                assert_eq!(*f.session.state(), old_state);
                assert_eq!(f.session.history_state().undo_len, 0);
                let current = old_state.catalog.assets[&pinned.asset]
                    .current_revision
                    .unwrap();
                for blob in &old_state.catalog.revisions[&current].blobs {
                    let bytes = f
                        .session
                        .storage()
                        .read(
                            &canonical(blob.blob),
                            &OperationContext::default().with_budget(blob.len),
                        )
                        .unwrap();
                    assert_eq!(
                        BlobId::for_bytes(&bytes),
                        blob.blob,
                        "current revision must remain complete"
                    );
                }
            }
        }
    });
}
