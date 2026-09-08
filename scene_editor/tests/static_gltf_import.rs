#![cfg(not(target_arch = "wasm32"))]
use cell_3d::{
    asset::AssetDocument,
    import_record::{ImportRecord, SourceFileKind},
};
use cell_3d_tools::{DependencyRequest, ImportFuture, ImportOptions, SourceResolver};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{
    DesktopProjectSession, ProjectAccessMode, ProjectCommand, ProjectCommandStatus,
    ProjectEntryRef, ProjectResourceBlobRequest, ProjectSessionCommandPort,
    ProjectSessionQueryPort,
};
use cell_storage::{DesktopFsStorage, OperationContext, StorageScheme};
use db::{BlobId, ProjectManifest, ProjectWorkspace, ResourceRepository};
use scene_editor::{ImportRecordAdapter, StaticGltfImport, ThreeDResourceAdapter};
use std::{collections::BTreeMap, sync::Arc};

struct Resolver {
    bytes: Arc<[u8]>,
    calls: usize,
}
impl SourceResolver for Resolver {
    fn resolve<'a>(&'a mut self, request: &'a DependencyRequest) -> ImportFuture<'a, Arc<[u8]>> {
        Box::pin(async move {
            assert_eq!(request.path, "triangle.bin");
            assert!(self.bytes.len() as u64 <= request.max_bytes);
            self.calls += 1;
            Ok(self.bytes.clone())
        })
    }
}
fn triangle() -> (Vec<u8>, Resolver) {
    let mut bytes = Vec::new();
    for value in [0_f32, 0., 0., 1., 0., 0., 0., 1., 0.] {
        bytes.extend(value.to_le_bytes());
    }
    let json = serde_json::json!({"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0,1]}],"nodes":[{"mesh":0},{"mesh":0,"translation":[2,0,0]}],"meshes":[{"primitives":[{"attributes":{"POSITION":0},"material":0}]}],"materials":[{"name":"Copper","pbrMetallicRoughness":{"baseColorFactor":[0.8,0.4,0.2,1],"metallicFactor":0.2,"roughnessFactor":0.7}}],"buffers":[{"byteLength":36,"uri":"triangle.bin"}],"bufferViews":[{"buffer":0,"byteLength":36}],"accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}]});
    (
        serde_json::to_vec(&json).unwrap(),
        Resolver {
            bytes: bytes.into(),
            calls: 0,
        },
    )
}
async fn fixture() -> (tempfile::TempDir, DesktopProjectSession) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Import.cell");
    let mut ids = SequenceIdGenerator::default();
    let project = ids.generate();
    let workspace =
        ProjectWorkspace::create(&root, ProjectManifest::new(project, "Import")).unwrap();
    let storage = DesktopFsStorage::builder()
        .mount(
            StorageScheme::Project,
            workspace.layout().resource_storage_root(),
        )
        .build()
        .unwrap();
    let repository = ResourceRepository::create(storage, SequenceIdGenerator::default(), "Import")
        .await
        .unwrap();
    assert_eq!(repository.catalog().project_id, project);
    let session = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
        .await
        .unwrap();
    session
        .register_domain_adapter(Arc::new(ThreeDResourceAdapter::new()))
        .unwrap();
    session
        .register_domain_adapter(Arc::new(ImportRecordAdapter::new()))
        .unwrap();
    (temp, session)
}
async fn read_all(session: &DesktopProjectSession) -> BTreeMap<db::AssetId, Vec<u8>> {
    let catalog = session.current_catalog();
    let mut content = BTreeMap::new();
    for asset in catalog.assets.values() {
        let revision = asset.current_revision.unwrap();
        for block in &catalog.revisions[&revision].blobs {
            let result = session
                .read_resource_blob(
                    ProjectResourceBlobRequest {
                        project: catalog.project_id,
                        asset: asset.id,
                        revision,
                        role: block.role.clone(),
                        max_bytes: block.len,
                        expected_project_revision: Some(session.revision()),
                    },
                    OperationContext::default(),
                )
                .await
                .unwrap();
            assert_eq!(BlobId::for_bytes(&result.bytes), block.blob);
            if block.role == "content" {
                content.insert(asset.id, result.bytes);
            }
        }
    }
    content
}
#[test]
fn conversion_publishes_atomic_resources_and_pinned_sources_undo_redo_reopen() {
    pollster::block_on(async {
        let (_temp, session) = fixture().await;
        let (root, mut resolver) = triangle();
        let mut ids = SequenceIdGenerator::new(9_000_000);
        let revision = session.revision();
        let job = StaticGltfImport::begin(
            &session,
            ImportOptions::new("fixture", "triangle.gltf"),
            revision,
            OperationContext::default(),
        )
        .await
        .unwrap();
        let plan = job
            .prepare(
                &session,
                &root,
                &mut resolver,
                &mut ids,
                ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
            )
            .await
            .unwrap();
        assert_eq!(resolver.calls, 1);
        assert_eq!(session.revision(), revision);
        assert!(session.current_catalog().assets.is_empty());
        let imported = plan.preview().imported_assets.clone();
        assert_eq!(imported.len(), 3);
        assert_eq!(
            session.apply_prepared(plan).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        let contents = read_all(&session).await;
        let catalog = session.current_catalog();
        let record_id = imported
            .iter()
            .find(|(key, _)| key.as_str() == "import-record")
            .unwrap()
            .1
            .asset;
        let record = ImportRecord::decode(&contents[&record_id]).unwrap();
        assert_eq!(record.recipe.selected_scene, 0);
        assert_eq!(record.sources.len(), 3);
        assert!(
            record
                .sources
                .iter()
                .any(|source| source.kind == SourceFileKind::Dependency
                    && source.digest == BlobId::for_bytes(&resolver.bytes))
        );
        for target in &record.source_map.mappings {
            assert_eq!(
                target.target.baseline_revision,
                catalog.assets[&target.target.asset].current_revision
            );
        }
        for (asset, bytes) in &contents {
            if *asset != record_id {
                AssetDocument::decode(bytes).unwrap();
            }
        }
        assert_eq!(
            session
                .execute_command(ProjectCommand::Undo, "Undo import")
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        assert!(session.current_catalog().assets.is_empty());
        assert_eq!(
            session
                .execute_command(ProjectCommand::Redo, "Redo import")
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(read_all(&session).await, contents);
        let path = session.root().to_owned();
        drop(session);
        let reopened = DesktopProjectSession::open(&path, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        assert_eq!(read_all(&reopened).await, contents);
    });
}
#[test]
fn failed_conversion_and_cancelled_work_leave_project_and_run_capacity_unchanged() {
    pollster::block_on(async {
        let (_temp, session) = fixture().await;
        let initial = session.revision();
        let (root, mut resolver) = triangle();
        for index in 0..10 {
            let context = OperationContext::default();
            let job = StaticGltfImport::begin(
                &session,
                ImportOptions::new("fixture", "triangle.gltf"),
                initial,
                context.clone(),
            )
            .await
            .unwrap();
            if index % 2 == 0 {
                context.cancellation.cancel();
            }
            let source = if index % 2 == 0 {
                root.as_slice()
            } else {
                b"invalid"
            };
            let result = job
                .prepare(
                    &session,
                    source,
                    &mut resolver,
                    &mut SequenceIdGenerator::new(1_000_000 + index),
                    ProjectEntryRef::Project {
                        id: session.manifest().project_id,
                    },
                )
                .await;
            assert!(result.is_err());
            assert_eq!(session.revision(), initial);
            assert!(session.current_catalog().assets.is_empty());
        }
    });
}

#[test]
fn maximum_source_path_prepares_with_bounded_display_labels_and_full_recipe() {
    pollster::block_on(async {
        let (_temp, session) = fixture().await;
        let (root, mut resolver) = triangle();
        let name = format!("{}.gltf", "a".repeat(1019));
        let job = StaticGltfImport::begin(
            &session,
            ImportOptions::new("fixture", &name),
            session.revision(),
            OperationContext::default(),
        )
        .await
        .unwrap();
        let prepared = job
            .prepare(
                &session,
                &root,
                &mut resolver,
                &mut SequenceIdGenerator::new(15_000_000),
                ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
            )
            .await
            .unwrap();
        let record = prepared
            .preview()
            .imported_assets
            .iter()
            .find(|(key, _)| key.as_str() == "import-record")
            .unwrap()
            .1
            .asset;
        assert_eq!(
            session.apply_prepared(prepared).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        let content = read_all(&session).await;
        assert_eq!(
            ImportRecord::decode(&content[&record])
                .unwrap()
                .recipe
                .root_name,
            name
        );
        assert!(session.current_catalog().assets[&record].display_name.len() <= 263);
    });
}

#[test]
fn dropped_prepare_after_a_staged_block_can_be_cancelled_without_exhausting_runs() {
    use cell_project::{
        ImportBudget, ImportRun, ProjectRevision, ProjectSessionFuture, StagedBlob,
    };
    use std::{
        future::Future,
        task::{Context, Poll, Wake, Waker},
    };
    struct PendingAfterStage<'a>(&'a DesktopProjectSession);
    impl ProjectSessionCommandPort for PendingAfterStage<'_> {
        fn begin_import(
            &self,
            budget: ImportBudget,
            revision: ProjectRevision,
            context: OperationContext,
        ) -> ProjectSessionFuture<'_, ImportRun> {
            self.0.begin_import(budget, revision, context)
        }
        fn stage_import_blob<'a>(
            &'a self,
            run: &'a ImportRun,
            bytes: &'a [u8],
            context: OperationContext,
        ) -> ProjectSessionFuture<'a, StagedBlob> {
            Box::pin(async move {
                let blob = self.0.stage_import_blob(run, bytes, context).await?;
                std::future::pending::<()>().await;
                Ok(blob)
            })
        }
        fn cancel_import<'a>(
            &'a self,
            run: &'a ImportRun,
            context: OperationContext,
        ) -> ProjectSessionFuture<'a, ()> {
            self.0.cancel_import(run, context)
        }
        fn execute_command<'a>(
            &'a self,
            command: ProjectCommand,
            label: String,
        ) -> ProjectSessionFuture<'a, cell_project::ProjectCommandResult> {
            ProjectSessionCommandPort::execute_command(self.0, command, label)
        }
    }
    struct Noop;
    impl Wake for Noop {
        fn wake(self: Arc<Self>) {}
    }
    pollster::block_on(async {
        let (_temp, session) = fixture().await;
        let port = PendingAfterStage(&session);
        let revision = session.revision();
        let (root, mut resolver) = triangle();
        let mut ids = SequenceIdGenerator::new(16_000_000);
        let waker = Waker::from(Arc::new(Noop));
        for _ in 0..10 {
            let job = StaticGltfImport::begin(
                &port,
                ImportOptions::new("fixture", "triangle.gltf"),
                revision,
                OperationContext::default(),
            )
            .await
            .unwrap();
            let mut future = Box::pin(job.prepare(
                &port,
                &root,
                &mut resolver,
                &mut ids,
                ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
            ));
            assert!(matches!(
                future.as_mut().poll(&mut Context::from_waker(&waker)),
                Poll::Pending
            ));
            drop(future);
            job.cancel(&port).await.unwrap();
            assert_eq!(session.revision(), revision);
            assert!(session.current_catalog().assets.is_empty());
        }
    });
}
