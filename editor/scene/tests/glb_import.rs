#![cfg(not(target_arch = "wasm32"))]

#[path = "support/current_project.rs"]
mod current_project;

use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
    sync::Arc,
};

use cell_3d::{
    document::{PrefabDocument, SceneComponentKind},
    import_record::{ImportRecord, SourceFileKind},
};
use cell_3d_tools::{DependencyRequest, ImportError, ImportFuture, SourceResolver};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{
    DesktopProjectSession, ImportBudget, ImportCandidateGraph, ImportRun, ProjectAccessMode,
    ProjectCommand, ProjectCommandResult, ProjectCommandStatus, ProjectDiff, ProjectDomainAdapter,
    ProjectEntryRef, ProjectExplorerSnapshot, ProjectHistoryState, ProjectPreparedCommand,
    ProjectResourceBlobRequest, ProjectRevision, ProjectSessionAdapterPort,
    ProjectSessionCommandPort, ProjectSessionErrorCode as Code, ProjectSessionExternalPort,
    ProjectSessionFuture, ProjectSessionPort, ProjectSessionPortError as Error,
    ProjectSessionQueryPort, SealedImport, StagedBlob,
};
use cell_storage::{DesktopFsStorage, OperationContext, StorageScheme};
use db::{
    AssetId, AssetKind, AssetPath, BlobId, ProjectManifest, ProjectWorkspace, ResourceCatalog,
    ResourceRepository,
};
use scene_editor::{
    GltfImportError, ImportRecordAdapter, ImportedScenePrefab, MAX_SELF_CONTAINED_GLB_BYTES,
    PrefabProjectAdapter, ThreeDResourceAdapter, import_self_contained_glb,
};
use serde_json::{Value, json};

struct Fixture {
    _temp: tempfile::TempDir,
    session: DesktopProjectSession,
    ids: SequenceIdGenerator,
}

impl Fixture {
    async fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("GlbImport.cell");
        let project = SequenceIdGenerator::default().generate();
        let workspace =
            ProjectWorkspace::create(&root, ProjectManifest::new(project, "GLB import")).unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(
                StorageScheme::Project,
                workspace.layout().resource_storage_root(),
            )
            .build()
            .unwrap();
        let repository =
            ResourceRepository::create(storage, SequenceIdGenerator::default(), "GLB import")
                .await
                .unwrap();
        assert_eq!(repository.catalog().project_id, project);
        let catalog = repository.catalog().clone();
        drop(repository);
        current_project::initialize_current(&root, catalog).await;
        let session = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        session
            .register_domain_adapter(Arc::new(ThreeDResourceAdapter::new()))
            .unwrap();
        session
            .register_domain_adapter(Arc::new(ImportRecordAdapter::new()))
            .unwrap();
        session
            .register_domain_adapter(Arc::new(PrefabProjectAdapter::new()))
            .unwrap();
        Self {
            _temp: temp,
            session,
            ids: SequenceIdGenerator::new(49_000_000),
        }
    }
}

fn triangle() -> (Value, Vec<u8>) {
    let mut bytes: Vec<u8> = [0_f32, 0., 0., 1., 0., 0., 0., 1., 0.]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect();
    bytes.extend([0_u16, 1, 2].into_iter().flat_map(u16::to_le_bytes));
    let document = json!({
        "asset": { "version": "2.0" }, "scene": 0,
        "scenes": [{ "nodes": [0] }], "nodes": [{ "name": "Triangle", "mesh": 0 }],
        "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 }, "indices": 1 }] }],
        "buffers": [{ "byteLength": bytes.len() }],
        "bufferViews": [
            { "buffer": 0, "byteOffset": 0, "byteLength": 36 },
            { "buffer": 0, "byteOffset": 36, "byteLength": 6 }
        ],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0] },
            { "bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR" }
        ]
    });
    (document, bytes)
}

fn glb(document: &Value, bin: &[u8]) -> Vec<u8> {
    let mut json = serde_json::to_vec(document).unwrap();
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let padded_bin = (bin.len() + 3) & !3;
    let total = 12 + 8 + json.len() + 8 + padded_bin;
    let mut bytes = Vec::with_capacity(total);
    bytes.extend_from_slice(b"glTF");
    bytes.extend_from_slice(&2_u32.to_le_bytes());
    bytes.extend_from_slice(&(total as u32).to_le_bytes());
    bytes.extend_from_slice(&(json.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&0x4e4f_534a_u32.to_le_bytes());
    bytes.extend_from_slice(&json);
    bytes.extend_from_slice(&(padded_bin as u32).to_le_bytes());
    bytes.extend_from_slice(&0x004e_4942_u32.to_le_bytes());
    bytes.extend_from_slice(bin);
    bytes.resize(total, 0);
    bytes
}

fn triangle_glb() -> Vec<u8> {
    let (document, bin) = triangle();
    glb(&document, &bin)
}

type PublishedState = (
    ProjectRevision,
    ProjectHistoryState,
    ResourceCatalog,
    ProjectExplorerSnapshot,
);

fn published(session: &DesktopProjectSession) -> PublishedState {
    (
        session.revision(),
        session.history_state(),
        session.current_catalog(),
        ProjectSessionQueryPort::current_explorer_snapshot(session).unwrap(),
    )
}

async fn import(
    port: &dyn ProjectSessionPort,
    bytes: &[u8],
    ids: &mut SequenceIdGenerator,
    context: OperationContext,
) -> Result<ImportedScenePrefab, GltfImportError> {
    import_self_contained_glb(
        port,
        port.manifest().project_id,
        ProjectRevision::new(port.current_explorer_snapshot().unwrap().generation),
        bytes,
        "repeat.glb",
        ids,
        context,
    )
    .await
}

async fn content(session: &DesktopProjectSession, asset: AssetId) -> Vec<u8> {
    let catalog = session.current_catalog();
    session
        .read_resource_blob(
            ProjectResourceBlobRequest {
                project: catalog.project_id,
                asset,
                revision: catalog.assets[&asset].current_revision.unwrap(),
                role: "content".into(),
                max_bytes: 1024 * 1024,
                expected_project_revision: Some(session.revision()),
            },
            OperationContext::default(),
        )
        .await
        .unwrap()
        .bytes
}

#[derive(Clone, Copy)]
enum Fault {
    None,
    CancelAfterStage,
    CancelBeforeApply,
    CancelPreparedAndCleanup,
    CancelAfterApply,
    RejectApply,
    RejectApplyAndCleanup,
    TransportAfterApply,
}

/// Only the named fault is synthetic; begin/stage/seal/prepare/apply use the real project.
struct Probe<'a> {
    session: &'a DesktopProjectSession,
    before: PublishedState,
    fault: Fault,
    begin_calls: Cell<usize>,
    stage_calls: Cell<usize>,
    apply_calls: Cell<usize>,
    cancel_calls: Cell<usize>,
    run: RefCell<Option<ImportRun>>,
    context: RefCell<Option<OperationContext>>,
    paths: RefCell<Vec<AssetPath>>,
    expected_prefab: Cell<Option<AssetId>>,
}

impl<'a> Probe<'a> {
    fn new(session: &'a DesktopProjectSession, fault: Fault) -> Self {
        Self {
            session,
            before: published(session),
            fault,
            begin_calls: Cell::new(0),
            stage_calls: Cell::new(0),
            apply_calls: Cell::new(0),
            cancel_calls: Cell::new(0),
            run: RefCell::new(None),
            context: RefCell::new(None),
            paths: RefCell::new(Vec::new()),
            expected_prefab: Cell::new(None),
        }
    }
    fn assert_unpublished(&self) {
        assert_eq!(
            published(self.session),
            self.before,
            "assets, folders, revision and history remain unchanged until successful apply"
        );
    }
    fn cancel_token(&self) {
        self.context
            .borrow()
            .as_ref()
            .unwrap()
            .cancellation
            .cancel();
    }
    async fn assert_run_cancelled(&self) {
        let run = self.run.borrow().as_ref().unwrap().clone();
        assert!(
            self.session
                .stage_import_blob(
                    &run,
                    b"cannot reuse cancelled run",
                    OperationContext::default()
                )
                .await
                .is_err()
        );
    }
}

impl ProjectSessionQueryPort for Probe<'_> {
    fn manifest(&self) -> &ProjectManifest {
        self.session.manifest()
    }
    fn current_catalog(&self) -> Result<ResourceCatalog, Error> {
        Ok(self.session.current_catalog())
    }
    fn history_state(&self) -> Result<ProjectHistoryState, Error> {
        Ok(self.session.history_state())
    }
    fn current_explorer_snapshot(&self) -> Result<ProjectExplorerSnapshot, Error> {
        ProjectSessionQueryPort::current_explorer_snapshot(self.session)
    }
}

impl ProjectSessionAdapterPort for Probe<'_> {
    fn register_domain_adapter(&self, adapter: Arc<dyn ProjectDomainAdapter>) -> Result<(), Error> {
        ProjectSessionAdapterPort::register_domain_adapter(self.session, adapter)
    }
    fn registered_domain_adapter_count(&self) -> Result<usize, Error> {
        ProjectSessionAdapterPort::registered_domain_adapter_count(self.session)
    }
    fn registered_domain_names(&self) -> Result<Vec<String>, Error> {
        ProjectSessionAdapterPort::registered_domain_names(self.session)
    }
}

impl ProjectSessionCommandPort for Probe<'_> {
    fn begin_import(
        &self,
        budget: ImportBudget,
        revision: ProjectRevision,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ImportRun> {
        Box::pin(async move {
            self.assert_unpublished();
            self.begin_calls.set(self.begin_calls.get() + 1);
            *self.context.borrow_mut() = Some(context.clone());
            let run = self.session.begin_import(budget, revision, context).await?;
            *self.run.borrow_mut() = Some(run.clone());
            self.assert_unpublished();
            Ok(run)
        })
    }
    fn stage_import_blob<'a>(
        &'a self,
        run: &'a ImportRun,
        bytes: &'a [u8],
        context: OperationContext,
    ) -> ProjectSessionFuture<'a, StagedBlob> {
        Box::pin(async move {
            let blob = self
                .session
                .stage_import_blob(run, bytes, context.clone())
                .await?;
            self.stage_calls.set(self.stage_calls.get() + 1);
            if matches!(self.fault, Fault::CancelAfterStage) && self.stage_calls.get() == 1 {
                context.cancellation.cancel();
            }
            self.assert_unpublished();
            Ok(blob)
        })
    }
    fn seal_import<'a>(
        &'a self,
        run: &'a ImportRun,
        context: OperationContext,
    ) -> ProjectSessionFuture<'a, SealedImport> {
        self.session.seal_import(run, context)
    }
    fn cancel_import<'a>(
        &'a self,
        run: &'a ImportRun,
        context: OperationContext,
    ) -> ProjectSessionFuture<'a, ()> {
        Box::pin(async move {
            self.cancel_calls.set(self.cancel_calls.get() + 1);
            assert!(
                !context.cancellation.is_cancelled(),
                "cleanup must use a live cancellation context"
            );
            if matches!(
                self.fault,
                Fault::RejectApplyAndCleanup | Fault::CancelPreparedAndCleanup
            ) {
                return Err(Error::new(
                    Code::StorageUnavailable,
                    "cancel import",
                    "injected cleanup unavailable",
                ));
            }
            self.session.cancel_import(run, context).await
        })
    }
    fn prepare_import_graph(
        &self,
        seal: SealedImport,
        graph: ImportCandidateGraph,
        destination: ProjectEntryRef,
        label: String,
        revision: ProjectRevision,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectPreparedCommand> {
        Box::pin(async move {
            self.assert_unpublished();
            assert_eq!(
                destination,
                ProjectEntryRef::Project {
                    id: self.session.manifest().project_id
                }
            );
            *self.paths.borrow_mut() = graph
                .assets
                .iter()
                .map(|asset| asset.path.clone())
                .collect();
            let prefab_key = graph
                .assets
                .iter()
                .find(|asset| asset.kind == AssetKind::Prefab)
                .unwrap()
                .key
                .clone();
            let plan = self
                .session
                .prepare_import_graph(seal, graph, destination, label, revision, context)
                .await?;
            self.expected_prefab
                .set(Some(plan.preview().imported_assets[&prefab_key].asset));
            self.assert_unpublished();
            if matches!(self.fault, Fault::CancelPreparedAndCleanup) {
                self.cancel_token();
            }
            Ok(plan)
        })
    }
    fn apply_prepared(
        &self,
        plan: ProjectPreparedCommand,
    ) -> ProjectSessionFuture<'_, ProjectCommandResult> {
        Box::pin(async move {
            self.assert_unpublished();
            self.apply_calls.set(self.apply_calls.get() + 1);
            if matches!(self.fault, Fault::CancelBeforeApply) {
                self.cancel_token();
            }
            if matches!(
                self.fault,
                Fault::RejectApply | Fault::RejectApplyAndCleanup
            ) {
                let revision = self.session.revision();
                let history = self.session.history_state();
                return Ok(ProjectCommandResult {
                    command_id: plan.preview().command_id,
                    status: ProjectCommandStatus::Rejected,
                    revision,
                    diff: ProjectDiff::empty(revision, history),
                    history,
                    diagnostics: Vec::new(),
                });
            }
            let result = self.session.apply_prepared(plan).await?;
            if matches!(self.fault, Fault::TransportAfterApply) {
                assert_eq!(result.status, ProjectCommandStatus::Applied);
                return Err(Error::new(
                    Code::Transport,
                    "apply import",
                    "injected lost applied receipt",
                ));
            }
            if matches!(self.fault, Fault::CancelAfterApply) {
                assert_eq!(result.status, ProjectCommandStatus::Applied);
                self.cancel_token();
            }
            Ok(result)
        })
    }
    fn execute_command<'a>(
        &'a self,
        _command: ProjectCommand,
        _label: String,
    ) -> ProjectSessionFuture<'a, ProjectCommandResult> {
        panic!("GLB import must publish its complete candidate graph as one prepared command")
    }
}

impl ProjectSessionExternalPort for Probe<'_> {
    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
        ProjectSessionExternalPort::reload_external_changes(self.session)
    }
}

#[test]
fn repeated_source_names_publish_independent_prefabs_and_folders_in_one_transaction_each() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let bytes = triangle_glb();
        let mut previous_ids = BTreeSet::new();
        let mut previous_folder = None;
        let mut previous_records: Vec<db::AssetRecord> = Vec::new();
        for _ in 0..2 {
            let probe = Probe::new(&f.session, Fault::None);
            let imported = import(&probe, &bytes, &mut f.ids, OperationContext::default())
                .await
                .unwrap();
            assert_eq!(imported.applied.status, ProjectCommandStatus::Applied);
            assert_eq!(Some(imported.prefab), probe.expected_prefab.get());
            assert_eq!(probe.apply_calls.get(), 1);
            assert_eq!(probe.cancel_calls.get(), 0);
            assert_eq!(f.session.revision().value(), probe.before.0.value() + 1);
            assert_eq!(
                f.session.history_state().undo_len,
                probe.before.1.undo_len + 1
            );
            let catalog = f.session.current_catalog();
            let new_ids: BTreeSet<_> = catalog
                .assets
                .keys()
                .copied()
                .filter(|id| !previous_ids.contains(id))
                .collect();
            assert!(new_ids.contains(&imported.prefab));
            assert!(new_ids.is_disjoint(&previous_ids));
            assert_eq!(catalog.assets[&imported.prefab].kind, AssetKind::Prefab);
            let parents: BTreeSet<_> = new_ids
                .iter()
                .map(|id| {
                    catalog.assets[id]
                        .path
                        .as_str()
                        .rsplit_once('/')
                        .expect("all assets must be inside their import folder")
                        .0
                        .to_owned()
                })
                .collect();
            assert_eq!(parents.len(), 1);
            let folder = parents.into_iter().next().unwrap();
            assert_ne!(Some(&folder), previous_folder.as_ref());
            assert!(
                probe
                    .paths
                    .borrow()
                    .iter()
                    .all(|path| path.as_str().starts_with(&format!("{folder}/")))
            );
            assert!(
                ProjectSessionQueryPort::current_explorer_snapshot(&f.session)
                    .unwrap()
                    .entries
                    .iter()
                    .any(|entry| {
                        entry.key
                            == ProjectEntryRef::Folder {
                                path: AssetPath::new(&folder).unwrap(),
                            }
                    })
            );
            let prefab: PrefabDocument =
                serde_json::from_slice(&content(&f.session, imported.prefab).await).unwrap();
            prefab.validate().unwrap();
            let model = prefab
                .scene
                .components
                .values()
                .find_map(|component| match component.kind {
                    SceneComponentKind::MeshRenderer { model, .. } => Some(model),
                    _ => None,
                })
                .unwrap();
            assert!(new_ids.contains(&model));
            assert_eq!(catalog.assets[&model].kind, AssetKind::Model);
            let record_id = new_ids
                .iter()
                .find(|id| matches!(catalog.assets[*id].kind, AssetKind::Custom(_)))
                .copied()
                .unwrap();
            let record = ImportRecord::decode(&content(&f.session, record_id).await).unwrap();
            assert_eq!(record.recipe.root_name, "repeat.glb");
            let source = record
                .sources
                .iter()
                .find(|source| source.kind == SourceFileKind::Root)
                .unwrap();
            assert_eq!(source.digest, BlobId::for_bytes(&bytes));
            assert_eq!(source.len, bytes.len() as u64);
            for old in &previous_records {
                assert_eq!(&catalog.assets[&old.id], old);
            }
            previous_records.extend(new_ids.iter().map(|id| catalog.assets[id].clone()));
            previous_ids.extend(new_ids);
            previous_folder = Some(folder);
        }
    });
}

struct TriangleSource {
    bytes: Arc<[u8]>,
    calls: usize,
    missing: bool,
}
impl SourceResolver for TriangleSource {
    fn resolve<'a>(&'a mut self, request: &'a DependencyRequest) -> ImportFuture<'a, Arc<[u8]>> {
        Box::pin(async move {
            self.calls += 1;
            assert_eq!(request.path, "geometry/triangle.bin");
            assert!(request.max_bytes >= self.bytes.len() as u64);
            if self.missing {
                return Err(ImportError::Resolver("missing triangle.bin".into()));
            }
            Ok(self.bytes.clone())
        })
    }
}

#[test]
fn external_gltf_retains_sources_and_publishes_once_then_reopens() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let (mut document, bytes) = triangle();
        document["buffers"][0]["uri"] = json!("geometry/triangle.bin");
        let json = serde_json::to_vec(&document).unwrap();
        let mut source = TriangleSource {
            bytes: Arc::from(bytes.clone()),
            calls: 0,
            missing: false,
        };
        let probe = Probe::new(&f.session, Fault::None);
        let imported = scene_editor::import_gltf_source(
            &probe,
            f.session.manifest().project_id,
            f.session.revision(),
            &json,
            "triangle.gltf",
            &mut source,
            &mut f.ids,
            OperationContext::default(),
        )
        .await
        .unwrap();
        assert_eq!(source.calls, 1);
        assert_eq!(probe.apply_calls.get(), 1);
        assert_eq!(
            f.session.history_state().undo_len,
            probe.before.1.undo_len + 1
        );
        let catalog = f.session.current_catalog();
        let record_id = catalog
            .assets
            .values()
            .find(|a| matches!(a.kind, AssetKind::Custom(_)))
            .unwrap()
            .id;
        let record = ImportRecord::decode(&content(&f.session, record_id).await).unwrap();
        assert_eq!(record.recipe.root_name, "triangle.gltf");
        let dependency = record
            .sources
            .iter()
            .find(|s| s.kind == SourceFileKind::Dependency)
            .unwrap();
        assert_eq!(dependency.name, "geometry/triangle.bin");
        assert_eq!(dependency.digest, BlobId::for_bytes(&bytes));
        let before = content(&f.session, imported.prefab).await;
        drop(probe);
        let root = f._temp.path().join("GlbImport.cell");
        drop(f.session);
        let reopened = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        assert_eq!(content(&reopened, imported.prefab).await, before);
        assert_eq!(reopened.current_catalog().assets, catalog.assets);
    });
}

#[test]
fn missing_or_outside_gltf_dependency_preserves_previous_success() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        import(
            &f.session,
            &triangle_glb(),
            &mut f.ids,
            OperationContext::default(),
        )
        .await
        .unwrap();
        let (mut document, bytes) = triangle();
        for uri in [
            "geometry/triangle.bin",
            "../private.bin",
            "https://example.com/model.bin",
            "%2e%2e/private.bin",
        ] {
            document["buffers"][0]["uri"] = json!(uri);
            let mut source = TriangleSource {
                bytes: Arc::from(bytes.clone()),
                calls: 0,
                missing: true,
            };
            let probe = Probe::new(&f.session, Fault::None);
            assert!(
                scene_editor::import_gltf_source(
                    &probe,
                    f.session.manifest().project_id,
                    f.session.revision(),
                    &serde_json::to_vec(&document).unwrap(),
                    "triangle.gltf",
                    &mut source,
                    &mut f.ids,
                    OperationContext::default(),
                )
                .await
                .is_err()
            );
            probe.assert_unpublished();
            assert_eq!(probe.apply_calls.get(), 0);
            assert_eq!(source.calls, usize::from(uri == "geometry/triangle.bin"));
        }
    });
}

#[test]
fn invalid_oversized_and_external_inputs_never_publish_assets_folders_or_history() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let valid = triangle_glb();
        let mut bad_version = valid.clone();
        bad_version[4..8].copy_from_slice(&1_u32.to_le_bytes());
        let invalid = [
            Vec::new(),
            b"not glb".to_vec(),
            serde_json::to_vec(&triangle().0).unwrap(),
            bad_version,
            valid[..valid.len() - 4].to_vec(),
        ];
        for bytes in invalid {
            let probe = Probe::new(&f.session, Fault::None);
            assert!(
                import(&probe, &bytes, &mut f.ids, OperationContext::default())
                    .await
                    .is_err()
            );
            probe.assert_unpublished();
            assert_eq!(
                probe.begin_calls.get(),
                0,
                "invalid GLB envelopes are rejected before staging"
            );
        }
        for source_name in [
            "",
            "mesh.gltf",
            "../mesh.glb",
            "folder/mesh.glb",
            "mesh%20.glb",
        ] {
            let probe = Probe::new(&f.session, Fault::None);
            assert!(matches!(
                import_self_contained_glb(
                    &probe,
                    f.session.manifest().project_id,
                    f.session.revision(),
                    &valid,
                    source_name,
                    &mut f.ids,
                    OperationContext::default(),
                )
                .await,
                Err(GltfImportError::InvalidInput(_))
            ));
            assert_eq!(probe.begin_calls.get(), 0);
            probe.assert_unpublished();
        }
        assert_eq!(MAX_SELF_CONTAINED_GLB_BYTES, 64 * 1024 * 1024);
        let mut oversized = vec![0; MAX_SELF_CONTAINED_GLB_BYTES as usize + 1];
        oversized[..4].copy_from_slice(b"glTF");
        let probe = Probe::new(&f.session, Fault::None);
        assert!(matches!(
            import(&probe, &oversized, &mut f.ids, OperationContext::default()).await,
            Err(GltfImportError::InvalidInput(_))
        ));
        assert_eq!(probe.begin_calls.get(), 0);
        probe.assert_unpublished();
        drop(oversized);
        let (mut document, bin) = triangle();
        document["buffers"][0]["uri"] = json!("external.bin");
        let probe = Probe::new(&f.session, Fault::None);
        assert!(
            import(
                &probe,
                &glb(&document, &bin),
                &mut f.ids,
                OperationContext::default()
            )
            .await
            .is_err()
        );
        assert_eq!(probe.apply_calls.get(), 0);
        probe.assert_unpublished();
        if probe.begin_calls.get() > 0 {
            assert!(probe.cancel_calls.get() > 0);
            probe.assert_run_cancelled().await;
        }
    });
}

#[test]
fn stale_revision_and_cancelled_input_are_rejected_before_begin_import() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let bytes = triangle_glb();
        let stale = f.session.revision();
        import(&f.session, &bytes, &mut f.ids, OperationContext::default())
            .await
            .unwrap();
        let probe = Probe::new(&f.session, Fault::None);
        let wrong_project = f.ids.generate();
        let error = import_self_contained_glb(
            &probe,
            wrong_project,
            f.session.revision(),
            &bytes,
            "repeat.glb",
            &mut f.ids,
            OperationContext::default(),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(error, GltfImportError::Session(error) if error.code() == Code::InvalidTarget)
        );
        assert_eq!(probe.begin_calls.get(), 0);
        probe.assert_unpublished();
        let error = import_self_contained_glb(
            &probe,
            f.session.manifest().project_id,
            stale,
            &bytes,
            "repeat.glb",
            &mut f.ids,
            OperationContext::default(),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(error, GltfImportError::Session(error) if error.code() == Code::RevisionConflict)
        );
        assert_eq!(probe.begin_calls.get(), 0);
        probe.assert_unpublished();
        let context = OperationContext::default();
        context.cancellation.cancel();
        let error = import(&probe, &bytes, &mut f.ids, context)
            .await
            .unwrap_err();
        assert!(
            matches!(error, GltfImportError::Session(error) if error.code() == Code::Cancelled)
        );
        assert_eq!(probe.begin_calls.get(), 0);
        probe.assert_unpublished();
    });
}

#[test]
fn cancellation_after_staging_cleans_every_failed_run_without_exhausting_capacity() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let bytes = triangle_glb();
        // The real project allows only eight active runs; every failed run must release its slot.
        for _ in 0..10 {
            let probe = Probe::new(&f.session, Fault::CancelAfterStage);
            assert!(
                import(&probe, &bytes, &mut f.ids, OperationContext::default())
                    .await
                    .is_err()
            );
            assert_eq!(probe.begin_calls.get(), 1);
            assert_eq!(probe.stage_calls.get(), 1);
            assert_eq!(probe.apply_calls.get(), 0);
            assert!(probe.cancel_calls.get() > 0);
            probe.assert_unpublished();
            probe.assert_run_cancelled().await;
        }
        let imported = import(&f.session, &bytes, &mut f.ids, OperationContext::default())
            .await
            .unwrap();
        assert_eq!(imported.applied.status, ProjectCommandStatus::Applied);
    });
}

#[test]
fn cancellation_at_apply_rejects_publication_and_cleans_the_prepared_run() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let probe = Probe::new(&f.session, Fault::CancelBeforeApply);
        let error = import(
            &probe,
            &triangle_glb(),
            &mut f.ids,
            OperationContext::default(),
        )
        .await
        .unwrap_err();
        let GltfImportError::NotApplied(result) = error else {
            panic!("expected a rejected apply result: {error:?}")
        };
        assert_ne!(result.status, ProjectCommandStatus::Applied);
        assert_eq!(probe.apply_calls.get(), 1);
        assert!(probe.cancel_calls.get() > 0);
        probe.assert_unpublished();
        probe.assert_run_cancelled().await;
    });
}

#[test]
fn cancellation_after_successful_apply_still_returns_the_published_prefab() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let probe = Probe::new(&f.session, Fault::CancelAfterApply);
        let context = OperationContext::default();
        let imported = import(&probe, &triangle_glb(), &mut f.ids, context.clone())
            .await
            .unwrap();
        assert!(context.cancellation.is_cancelled());
        assert_eq!(imported.applied.status, ProjectCommandStatus::Applied);
        assert_eq!(Some(imported.prefab), probe.expected_prefab.get());
        assert_eq!(
            probe.cancel_calls.get(),
            0,
            "published imports must not be treated as cancelled work"
        );
        assert_eq!(
            f.session.current_catalog().assets[&imported.prefab].kind,
            AssetKind::Prefab
        );
        let prefab: PrefabDocument =
            serde_json::from_slice(&content(&f.session, imported.prefab).await).unwrap();
        prefab.validate().unwrap();
    });
}

#[test]
fn rejected_apply_cleans_staging_and_cleanup_failure_preserves_both_errors() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let bytes = triangle_glb();
        let probe = Probe::new(&f.session, Fault::RejectApply);
        let error = import(&probe, &bytes, &mut f.ids, OperationContext::default())
            .await
            .unwrap_err();
        assert!(
            matches!(error, GltfImportError::NotApplied(result) if result.status == ProjectCommandStatus::Rejected)
        );
        assert!(probe.cancel_calls.get() > 0);
        probe.assert_unpublished();
        probe.assert_run_cancelled().await;
        let probe = Probe::new(&f.session, Fault::RejectApplyAndCleanup);
        let error = import(&probe, &bytes, &mut f.ids, OperationContext::default())
            .await
            .unwrap_err();
        let GltfImportError::Cleanup { error, cleanup } = error else {
            panic!("both errors must remain visible: {error:?}")
        };
        assert!(
            matches!(*error, GltfImportError::NotApplied(result) if result.status == ProjectCommandStatus::Rejected)
        );
        assert!(
            matches!(cleanup, ImportError::Sink(message) if message.contains("injected cleanup unavailable"))
        );
        assert!(probe.cancel_calls.get() > 0);
        probe.assert_unpublished();
        let run = probe.run.borrow().as_ref().unwrap().clone();
        f.session
            .cancel_import(&run, OperationContext::default())
            .await
            .unwrap();
        probe.assert_run_cancelled().await;
    });
}

async fn prepare_only(
    probe: &Probe<'_>,
    ids: &mut SequenceIdGenerator,
) -> scene_editor::PreparedGltfImport {
    let mut resolver = TriangleSource {
        bytes: Arc::from(Vec::<u8>::new()),
        calls: 0,
        missing: true,
    };
    scene_editor::prepare_gltf_source_auto_into(
        probe,
        probe.manifest().project_id,
        probe.session.revision(),
        &triangle_glb(),
        "prepared.glb",
        &mut resolver,
        ids,
        OperationContext::default(),
        ProjectEntryRef::Project {
            id: probe.manifest().project_id,
        },
        scene_editor::GltfImportProfile::Standard,
    )
    .await
    .unwrap()
}

#[test]
fn prepare_auto_import_is_reviewable_and_cancel_preserves_head_history_and_author() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let probe = Probe::new(&f.session, Fault::None);
        let prepared = prepare_only(&probe, &mut f.ids).await;
        assert_eq!(prepared.prefab(), probe.expected_prefab.get().unwrap());
        assert!(!prepared.preview().changes.is_empty());
        assert_eq!(probe.apply_calls.get(), 0);
        probe.assert_unpublished();
        let (command, cleanup, prefab) = prepared.into_parts();
        assert_eq!(cleanup.output_budget_bytes(), 128 * 1024 * 1024);
        assert!(!probe.session.current_catalog().assets.contains_key(&prefab));
        cleanup.cancel(&probe).await.unwrap();
        probe.assert_run_cancelled().await;
        // A cancelled lease cannot be published by retaining its reviewed command.
        let result = probe.apply_prepared(command).await.unwrap();
        assert_ne!(result.status, ProjectCommandStatus::Applied);
        probe.assert_unpublished();
    });
}

#[test]
fn prepare_auto_import_then_formal_apply_publishes_once_and_reopens() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let probe = Probe::new(&f.session, Fault::None);
        let prepared = prepare_only(&probe, &mut f.ids).await;
        let (command, cleanup, prefab) = prepared.into_parts();
        probe.assert_unpublished();
        let result = probe.apply_prepared(command).await.unwrap();
        assert_eq!(result.status, ProjectCommandStatus::Applied);
        assert_eq!(probe.apply_calls.get(), 1);
        assert_eq!(probe.cancel_calls.get(), 0);
        assert_eq!(
            f.session.history_state().undo_len,
            probe.before.1.undo_len + 1
        );
        let before = content(&f.session, prefab).await;
        drop(cleanup); // Applied receipt retires the lease without cancellation.
        drop(probe);
        let root = f._temp.path().join("GlbImport.cell");
        drop(f.session);
        let reopened = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        assert_eq!(content(&reopened, prefab).await, before);
    });
}

#[test]
fn unknown_import_apply_never_cancels_a_real_published_result_or_retries() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let probe = Probe::new(&f.session, Fault::TransportAfterApply);
        let error = import(
            &probe,
            &triangle_glb(),
            &mut f.ids,
            OperationContext::default(),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(error, GltfImportError::Session(ref error) if error.code() == Code::Transport)
        );
        assert_eq!(probe.apply_calls.get(), 1);
        assert_eq!(probe.cancel_calls.get(), 0);
        let prefab = probe.expected_prefab.get().unwrap();
        assert!(f.session.current_catalog().assets.contains_key(&prefab));
        assert_eq!(
            f.session.history_state().undo_len,
            probe.before.1.undo_len + 1
        );
        assert!(!content(&f.session, prefab).await.is_empty());
    });
}

#[test]
fn teaching_four_stroke_glb_formally_prepares_applies_and_reopens_real_animation_prefab() {
    pollster::block_on(async {
        const SOURCE: &[u8] =
            include_bytes!("../../../app/cell_editor/fixtures/four-stroke-engine.glb");
        let mut f = Fixture::new().await;
        let probe = Probe::new(&f.session, Fault::None);
        let mut resolver = TriangleSource {
            bytes: Arc::from(Vec::<u8>::new()),
            calls: 0,
            missing: true,
        };
        let prepared = scene_editor::prepare_gltf_source_auto_into(
            &probe,
            f.session.manifest().project_id,
            f.session.revision(),
            SOURCE,
            "four-stroke-engine.glb",
            &mut resolver,
            &mut f.ids,
            OperationContext::default(),
            ProjectEntryRef::Project {
                id: f.session.manifest().project_id,
            },
            scene_editor::GltfImportProfile::Standard,
        )
        .await
        .unwrap();
        probe.assert_unpublished();
        assert_eq!(probe.apply_calls.get(), 0);
        let (command, cleanup, prefab_id) = prepared.into_parts();
        let result = probe.apply_prepared(command).await.unwrap();
        assert_eq!(result.status, ProjectCommandStatus::Applied);
        assert_eq!(probe.apply_calls.get(), 1);
        assert_eq!(probe.cancel_calls.get(), 0);
        let catalog = f.session.current_catalog();
        let model_id = catalog
            .assets
            .values()
            .find(|asset| asset.kind == AssetKind::Model)
            .unwrap()
            .id;
        let animation_id = catalog
            .assets
            .values()
            .find(|asset| asset.kind == AssetKind::Animation)
            .unwrap()
            .id;
        let model_bytes = content(&f.session, model_id).await;
        let animation_bytes = content(&f.session, animation_id).await;
        let prefab_bytes = content(&f.session, prefab_id).await;
        let cell_3d::asset::AssetData::Model(model) =
            cell_3d::asset::AssetDocument::decode(&model_bytes)
                .unwrap()
                .data
        else {
            panic!("actual Model resource required");
        };
        let cell_3d::asset::AssetData::Animation(animation) =
            cell_3d::asset::AssetDocument::decode(&animation_bytes)
                .unwrap()
                .data
        else {
            panic!("actual Animation resource required");
        };
        model.validate().unwrap();
        animation.validate().unwrap();
        assert!(model.nodes.len() >= 10);
        assert_eq!(animation.clip.name, "Cycle_720");
        assert_eq!(animation.clip.duration, 8.);
        assert!(
            animation.clip.tracks.len() >= 4,
            "multiple moving parts must survive canonical conversion"
        );
        for track in &animation.clip.tracks {
            assert!(
                model.nodes.iter().any(|node| node.id == track.node),
                "clip targets must belong to the imported Model"
            );
            for channel in [&track.translation, &track.rotation, &track.scale]
                .into_iter()
                .flatten()
            {
                assert_eq!(channel.times.len(), 129);
                assert_eq!(channel.times.first(), Some(&0.));
                assert_eq!(channel.times.last(), Some(&8.));
            }
        }
        let prefab = PrefabProjectAdapter::new().decode(&prefab_bytes).unwrap();
        let animator = prefab
            .scene
            .components
            .values()
            .find(|component| {
                matches!(&component.kind,
            SceneComponentKind::Animator { clips, .. } if clips.contains(&animation_id))
            })
            .unwrap();
        let renderers: Vec<_> = prefab
            .scene
            .components
            .values()
            .filter(|component| {
                matches!(component.kind,
            SceneComponentKind::MeshRenderer { model, .. } if model == model_id)
            })
            .collect();
        assert_eq!(
            renderers.len(),
            1,
            "Animator must address the real unique Model renderer"
        );
        let mut ancestor = Some(renderers[0].entity);
        while let Some(entity) = ancestor {
            if entity == animator.entity {
                break;
            }
            ancestor = prefab.scene.entities[&entity].parent;
        }
        assert_eq!(ancestor, Some(animator.entity));
        assert_eq!(
            f.session.history_state().undo_len,
            probe.before.1.undo_len + 1
        );
        drop(cleanup);
        drop(probe);
        let root = f._temp.path().join("GlbImport.cell");
        drop(f.session);
        let reopened = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        assert_eq!(content(&reopened, prefab_id).await, prefab_bytes);
        assert_eq!(content(&reopened, model_id).await, model_bytes);
        assert_eq!(content(&reopened, animation_id).await, animation_bytes);
    });
}

#[test]
fn retained_prepare_failure_keeps_exact_gltf_job_until_cleanup_is_confirmed() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let probe = Probe::new(&f.session, Fault::CancelPreparedAndCleanup);
        let mut resolver = TriangleSource {
            bytes: Arc::from(Vec::<u8>::new()),
            calls: 0,
            missing: true,
        };
        let failure = scene_editor::prepare_gltf_source_auto_into_retained(
            &probe,
            probe.manifest().project_id,
            probe.session.revision(),
            &triangle_glb(),
            "retained.glb",
            &mut resolver,
            &mut f.ids,
            OperationContext::default(),
            ProjectEntryRef::Project {
                id: probe.manifest().project_id,
            },
            scene_editor::GltfImportProfile::Standard,
        )
        .await
        .unwrap_err();
        assert!(matches!(failure.error, GltfImportError::Cleanup { .. }));
        let cleanup = failure
            .cleanup
            .expect("cleanup failure must retain original job");
        assert_eq!(cleanup.output_budget_bytes(), 128 * 1024 * 1024);
        assert_eq!(probe.apply_calls.get(), 0);
        probe.assert_unpublished();
        cleanup.cancel(&f.session).await.unwrap();
        probe.assert_run_cancelled().await;
    });
}
