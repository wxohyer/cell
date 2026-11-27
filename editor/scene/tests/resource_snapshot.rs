#![cfg(not(target_arch = "wasm32"))]

#[path = "support/current_project.rs"]
mod current_project;

use std::{cell::Cell, sync::Arc};

use cell_3d::{asset::*, document::SceneDocument};
use cell_3d_tools::{DependencyRequest, ImportFuture, ImportOptions, SourceResolver};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{
    DesktopProjectSession, ProjectAccessMode, ProjectAuthorDocument, ProjectAuthorDocumentRequest,
    ProjectCommand, ProjectCommandStatus, ProjectEntryRef, ProjectExplorerSnapshot,
    ProjectHistoryState, ProjectResourceBlob, ProjectResourceBlobRequest, ProjectRevision,
    ProjectSessionCommandPort, ProjectSessionErrorCode as Code, ProjectSessionFuture,
    ProjectSessionPortError as Error, ProjectSessionQueryPort,
};
use cell_semantics::{SemanticActionRequest, SemanticName, SemanticRef, SemanticValue};
use cell_storage::{DesktopFsStorage, OperationContext, StorageScheme};
use db::{
    AssetId, AssetKind, AssetPath, BlobId, ProjectManifest, ProjectWorkspace, ResourceCatalog,
    ResourceRepository,
};
use scene_editor::{
    ImportRecordAdapter, PrefabProjectAdapter, SceneProjectAdapter, SceneResourceSnapshot,
    SceneSnapshotLimits, StaticGltfImport, ThreeDResourceAdapter, entity_ref, scene_root_ref,
};

struct Resolver(Arc<[u8]>);
impl SourceResolver for Resolver {
    fn resolve<'a>(&'a mut self, request: &'a DependencyRequest) -> ImportFuture<'a, Arc<[u8]>> {
        Box::pin(async move {
            assert_eq!(request.path, "triangle.bin");
            assert!(self.0.len() as u64 <= request.max_bytes);
            Ok(self.0.clone())
        })
    }
}

struct Fixture {
    _temp: tempfile::TempDir,
    session: DesktopProjectSession,
    scene: AssetId,
    model: AssetId,
    material: AssetId,
    ids: SequenceIdGenerator,
}
impl Fixture {
    async fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Snapshot.cell");
        let project = SequenceIdGenerator::default().generate();
        let workspace =
            ProjectWorkspace::create(&root, ProjectManifest::new(project, "Snapshot")).unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(
                StorageScheme::Project,
                workspace.layout().resource_storage_root(),
            )
            .build()
            .unwrap();
        let repository =
            ResourceRepository::create(storage, SequenceIdGenerator::default(), "Snapshot")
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
            .register_domain_adapter(Arc::new(SceneProjectAdapter::new()))
            .unwrap();
        session
            .register_domain_adapter(Arc::new(PrefabProjectAdapter::new()))
            .unwrap();
        let mut bytes = Vec::new();
        for value in [0_f32, 0., 0., 1., 0., 0., 0., 1., 0.] {
            bytes.extend(value.to_le_bytes());
        }
        let source = serde_json::to_vec(&serde_json::json!({
            "asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0,1]}],
            "nodes":[{"mesh":0},{"mesh":0,"translation":[2,0,0]}],
            "meshes":[{"primitives":[{"attributes":{"POSITION":0},"material":0}]}],
            "materials":[{"name":"Copper","pbrMetallicRoughness":{"baseColorFactor":[0.8,0.4,0.2,1],"metallicFactor":0.2,"roughnessFactor":0.7}}],
            "buffers":[{"byteLength":36,"uri":"triangle.bin"}],"bufferViews":[{"buffer":0,"byteLength":36}],
            "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}]
        })).unwrap();
        let job = StaticGltfImport::begin(
            &session,
            ImportOptions::new("snapshot", "triangle.gltf"),
            session.revision(),
            OperationContext::default(),
        )
        .await
        .unwrap();
        let mut ids = SequenceIdGenerator::new(28_000_000);
        let prepared = job
            .prepare(
                &session,
                &source,
                &mut Resolver(bytes.into()),
                &mut ids,
                ProjectEntryRef::Project { id: project },
            )
            .await
            .unwrap();
        assert_eq!(
            session.apply_prepared(prepared).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        let catalog = session.current_catalog();
        let model = catalog
            .assets
            .values()
            .find(|asset| asset.kind == AssetKind::Model)
            .unwrap()
            .id;
        let material = catalog
            .assets
            .values()
            .find(|asset| asset.kind == AssetKind::Material)
            .unwrap()
            .id;
        execute(
            &session,
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project { id: project },
                name: "Main.scene".into(),
                kind: AssetKind::Scene,
            },
        );
        let scene = session
            .current_catalog()
            .asset_by_path(&AssetPath::new("Main.scene").unwrap())
            .unwrap()
            .id;
        let mut f = Self {
            _temp: temp,
            session,
            scene,
            model,
            material,
            ids,
        };
        f.action(
            scene_root_ref(scene),
            "scene.entity_create",
            [(
                "scene.name",
                SemanticValue::Text("Triangle instances".into()),
            )],
        );
        let entity = f.document().roots[0];
        f.action(
            entity_ref(scene, entity),
            "scene.component_add",
            [
                (
                    "scene.component_kind",
                    SemanticValue::Text("mesh_renderer".into()),
                ),
                ("scene.model", SemanticValue::Text(model.to_string())),
            ],
        );
        f
    }
    fn document(&self) -> SceneDocument {
        serde_json::from_slice(&self.session.working_copy(self.scene).unwrap().bytes).unwrap()
    }
    fn action<const N: usize>(
        &mut self,
        target: SemanticRef,
        operation: &str,
        arguments: [(&str, SemanticValue); N],
    ) {
        execute(
            &self.session,
            ProjectCommand::ApplySemanticAction {
                asset: self.scene,
                request: SemanticActionRequest {
                    request_id: self.ids.generate(),
                    target,
                    operation: operation.parse().unwrap(),
                    arguments: arguments
                        .into_iter()
                        .map(|(key, value)| (SemanticName::new(key).unwrap(), value))
                        .collect(),
                    expected_revision: self
                        .session
                        .working_copy(self.scene)
                        .map(|copy| copy.revision),
                    dry_run: false,
                },
            },
        );
    }
    fn translate(&mut self, x: f64) {
        self.action(
            entity_ref(self.scene, self.document().roots[0]),
            "scene.transform_set",
            [
                ("scene.translation_x", SemanticValue::Number(x)),
                ("scene.translation_y", SemanticValue::Number(0.)),
                ("scene.translation_z", SemanticValue::Number(0.)),
                ("scene.rotation_x", SemanticValue::Number(0.)),
                ("scene.rotation_y", SemanticValue::Number(0.)),
                ("scene.rotation_z", SemanticValue::Number(0.)),
                ("scene.rotation_w", SemanticValue::Number(1.)),
                ("scene.scale_x", SemanticValue::Number(1.)),
                ("scene.scale_y", SemanticValue::Number(1.)),
                ("scene.scale_z", SemanticValue::Number(1.)),
            ],
        );
    }
    async fn load(&self, previous: Option<&SceneResourceSnapshot>) -> SceneResourceSnapshot {
        load(
            &self.session,
            self.scene,
            self.session.revision(),
            SceneSnapshotLimits::default(),
            OperationContext::default(),
            previous,
        )
        .await
        .unwrap()
    }
}
fn execute(session: &DesktopProjectSession, command: ProjectCommand) {
    let result = session
        .execute_command(command, "Snapshot fixture")
        .unwrap();
    assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
}
async fn load(
    port: &dyn ProjectSessionQueryPort,
    scene: AssetId,
    revision: ProjectRevision,
    limits: SceneSnapshotLimits,
    context: OperationContext,
    previous: Option<&SceneResourceSnapshot>,
) -> Result<SceneResourceSnapshot, Error> {
    SceneResourceSnapshot::load(
        port,
        scene,
        scene_editor::SceneSnapshotRequest {
            project: port.manifest().project_id,
            revision,
            limits,
            context,
        },
        previous,
    )
    .await
}

#[test]
fn prefab_root_loads_as_read_only_scene_projection_without_author_changes() {
    pollster::block_on(async {
        let fixture = Fixture::new().await;
        let project = fixture.session.manifest().project_id;
        execute(
            &fixture.session,
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project { id: project },
                name: "Preview.prefab".into(),
                kind: AssetKind::Prefab,
            },
        );
        let catalog = fixture.session.current_catalog();
        let prefab = catalog
            .assets
            .values()
            .find(|asset| asset.kind == AssetKind::Prefab)
            .unwrap()
            .id;
        let revision = fixture.session.revision();
        let history = fixture.session.history_state();
        let snapshot = load(
            &fixture.session,
            prefab,
            revision,
            SceneSnapshotLimits::default(),
            OperationContext::default(),
            None,
        )
        .await
        .unwrap();
        assert_eq!(snapshot.scene.roots.len(), 1);
        assert!(snapshot.projection.draws.is_empty());
        assert_eq!(fixture.session.revision(), revision);
        assert_eq!(fixture.session.history_state(), history);
    });
}

#[test]
fn real_import_author_edits_reuse_geometry_and_read_only_reopen_preserves_draws() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let history = f.session.history_state();
        let revision = f.session.revision();
        let original = f.load(None).await;
        assert!(original.author_dirty);
        assert_eq!(original.projection.draws.len(), 2);
        assert_eq!(original.projection.unique_primitives, 1);
        assert_eq!(original.resources.models.len(), 1);
        assert_eq!(original.materials.len(), 1);
        assert!(!original.blocks.is_empty());
        assert!(original.stats.resource_bytes_read > 0);
        assert_eq!(
            original.stats.resource_bytes_read,
            original.stats.unique_resource_bytes
        );
        assert_eq!(original.stats.reused_resource_bytes, 0);
        assert_eq!(f.session.revision(), revision);
        assert_eq!(f.session.history_state(), history);
        let bytes = original.blocks.clone();
        let mut prior = original.clone();
        for x in [3., 7., -2.] {
            f.translate(x);
            let next = f.load(Some(&prior)).await;
            assert!(next.author_dirty);
            assert!(next.author_revision > prior.author_revision);
            assert_eq!(
                next.scene
                    .transform(next.scene.roots[0])
                    .unwrap()
                    .translation[0],
                x
            );
            assert_ne!(
                next.projection.draws[0].world,
                prior.projection.draws[0].world
            );
            assert_eq!(
                next.projection.draws[0].geometry,
                original.projection.draws[0].geometry
            );
            assert_eq!(next.stats.resource_bytes_read, 0);
            assert_eq!(
                next.stats.reused_resource_bytes,
                original.stats.unique_resource_bytes
            );
            assert!(next.stats.descriptor_bytes_read > 0);
            for (blob, data) in &bytes {
                assert!(Arc::ptr_eq(data, &next.blocks[blob]));
            }
            prior = next;
        }
        assert_eq!(
            original
                .scene
                .transform(original.scene.roots[0])
                .unwrap()
                .translation[0],
            0.
        );
        execute(
            &f.session,
            ProjectCommand::CommitWorkingCopy {
                asset: f.scene,
                message: "Save scene".into(),
            },
        );
        let saved = f.load(Some(&prior)).await;
        assert!(!saved.author_dirty);
        assert_eq!(saved.projection, prior.projection);
        let root = f.session.root().to_owned();
        let scene = f.scene;
        drop(f.session);
        let reopened = DesktopProjectSession::open(&root, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        reopened
            .register_domain_adapter(Arc::new(SceneProjectAdapter::new()))
            .unwrap();
        let history = reopened.history_state();
        let snapshot = load(
            &reopened,
            scene,
            reopened.revision(),
            SceneSnapshotLimits::default(),
            OperationContext::default(),
            None,
        )
        .await
        .unwrap();
        assert!(!snapshot.author_dirty);
        assert_eq!(snapshot.projection, saved.projection);
        assert_eq!(reopened.history_state(), history);
    });
}

#[test]
fn budgets_cancellation_and_stale_revision_leave_prior_snapshot_intact() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let previous = f.load(None).await;
        let before = previous.projection.clone();
        let history = f.session.history_state();
        let revision = f.session.revision();
        let mut limits = vec![];
        for mode in 0..6 {
            let mut limit = SceneSnapshotLimits::default();
            match mode {
                0 => limit.max_author_bytes = 1,
                1 => limit.max_descriptor_bytes = 1,
                2 => limit.max_resource_bytes = previous.stats.unique_resource_bytes - 1,
                3 => limit.max_resources = 0,
                4 => limit.max_blocks = 0,
                _ => limit.projection.max_draws = 1,
            }
            limits.push(limit);
        }
        for limit in limits {
            let error = load(
                &f.session,
                f.scene,
                revision,
                limit,
                OperationContext::default(),
                Some(&previous),
            )
            .await
            .unwrap_err();
            assert_eq!(error.code(), Code::BudgetExceeded, "{error}");
        }
        for budget in [0, 1] {
            let error = load(
                &f.session,
                f.scene,
                revision,
                SceneSnapshotLimits::default(),
                OperationContext::default().with_budget(budget),
                Some(&previous),
            )
            .await
            .unwrap_err();
            assert_eq!(error.code(), Code::BudgetExceeded, "{error}");
        }
        let context = OperationContext::default();
        context.cancellation.cancel();
        assert_eq!(
            load(
                &f.session,
                f.scene,
                revision,
                SceneSnapshotLimits::default(),
                context,
                Some(&previous)
            )
            .await
            .unwrap_err()
            .code(),
            Code::Cancelled
        );
        assert_eq!(
            load(
                &f.session,
                f.scene,
                ProjectRevision::new(revision.value() + 1),
                SceneSnapshotLimits::default(),
                OperationContext::default(),
                Some(&previous)
            )
            .await
            .unwrap_err()
            .code(),
            Code::RevisionConflict
        );
        assert_eq!(previous.projection, before);
        assert_eq!(f.session.history_state(), history);
        assert_eq!(f.session.revision(), revision);
        let restored = f.load(Some(&previous)).await;
        assert_eq!(restored.projection, before);
        assert_eq!(restored.stats.resource_bytes_read, 0);
    });
}

#[derive(Clone, Copy)]
enum Fault {
    None,
    DenyResource,
    WrongResourceIdentity,
    ChangedAuthor,
    ChangedGeneration,
    MissingMaterial,
    WrongPinOwner,
}
/// Keep all normal reads on the actual authorized desktop port; inject only the named boundary fault.
struct Probe<'a> {
    session: &'a DesktopProjectSession,
    fault: Fault,
    catalog: ResourceCatalog,
    replacement_header: Option<(AssetId, Vec<u8>)>,
    author_reads: Cell<usize>,
    resource_reads: Cell<usize>,
    generation_reads: Cell<usize>,
}
impl<'a> Probe<'a> {
    async fn new(f: &'a Fixture, fault: Fault) -> Self {
        let mut catalog = f.session.current_catalog();
        let mut replacement_header = None;
        if matches!(fault, Fault::MissingMaterial) {
            catalog.assets.remove(&f.material);
        }
        if matches!(fault, Fault::WrongPinOwner) {
            let revision = catalog.assets[&f.model].current_revision.unwrap();
            let response = f
                .session
                .read_resource_blob(
                    ProjectResourceBlobRequest {
                        project: catalog.project_id,
                        asset: f.model,
                        revision,
                        role: "content".into(),
                        max_bytes: MAX_DESCRIPTOR_BYTES as u64,
                        expected_project_revision: Some(f.session.revision()),
                    },
                    OperationContext::default(),
                )
                .await
                .unwrap();
            let mut document = AssetDocument::decode(&response.bytes).unwrap();
            let AssetData::Model(model) = &mut document.data else {
                panic!("expected model")
            };
            model.material_slots[0].material = Some(AssetRef {
                asset: f.material,
                revision: Some(revision),
            });
            let bytes = document.encode().unwrap();
            let block = catalog
                .revisions
                .get_mut(&revision)
                .unwrap()
                .blobs
                .iter_mut()
                .find(|block| block.role == "content")
                .unwrap();
            block.blob = BlobId::for_bytes(&bytes);
            block.len = bytes.len() as u64;
            replacement_header = Some((f.model, bytes));
        }
        Self {
            session: &f.session,
            fault,
            catalog,
            replacement_header,
            author_reads: Cell::new(0),
            resource_reads: Cell::new(0),
            generation_reads: Cell::new(0),
        }
    }
}
impl ProjectSessionQueryPort for Probe<'_> {
    fn manifest(&self) -> &ProjectManifest {
        self.session.manifest()
    }
    fn current_catalog(&self) -> Result<ResourceCatalog, Error> {
        Ok(self.catalog.clone())
    }
    fn history_state(&self) -> Result<ProjectHistoryState, Error> {
        Ok(self.session.history_state())
    }
    fn current_explorer_snapshot(&self) -> Result<ProjectExplorerSnapshot, Error> {
        self.generation_reads.set(self.generation_reads.get() + 1);
        let mut result = ProjectSessionQueryPort::current_explorer_snapshot(self.session)?;
        if matches!(self.fault, Fault::ChangedGeneration) && self.generation_reads.get() > 1 {
            result.generation += 1;
        }
        Ok(result)
    }
    fn read_author_document(
        &self,
        request: ProjectAuthorDocumentRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectAuthorDocument> {
        Box::pin(async move {
            self.author_reads.set(self.author_reads.get() + 1);
            let mut result = self.session.read_author_document(request, context).await?;
            if matches!(self.fault, Fault::ChangedAuthor) && self.author_reads.get() > 1 {
                result.document.revision += 1;
            }
            Ok(result)
        })
    }
    fn read_resource_blob(
        &self,
        request: ProjectResourceBlobRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectResourceBlob> {
        Box::pin(async move {
            self.resource_reads.set(self.resource_reads.get() + 1);
            if matches!(self.fault, Fault::DenyResource) {
                return Err(Error::new(
                    Code::PermissionDenied,
                    "snapshot probe",
                    "resource access revoked",
                ));
            }
            let mut result = self.session.read_resource_blob(request, context).await?;
            if matches!(self.fault, Fault::WrongResourceIdentity) {
                result.asset = SequenceIdGenerator::new(29_000_000).generate();
            }
            if let Some((asset, bytes)) = &self.replacement_header
                && result.asset == *asset
                && result.role == "content"
            {
                result.bytes = bytes.clone();
                result.blob = BlobId::for_bytes(bytes);
            }
            Ok(result)
        })
    }
}

#[test]
fn cached_blocks_do_not_bypass_authorization_and_recovery_reuses_the_original_bytes() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let prior = f.load(None).await;
        let probe = Probe::new(&f, Fault::DenyResource).await;
        let error = load(
            &probe,
            f.scene,
            f.session.revision(),
            SceneSnapshotLimits::default(),
            OperationContext::default(),
            Some(&prior),
        )
        .await
        .unwrap_err();
        assert_eq!(error.code(), Code::PermissionDenied);
        assert_eq!(
            probe.resource_reads.get(),
            1,
            "cached geometry must still authorize its descriptor"
        );
        let probe = Probe::new(&f, Fault::None).await;
        let recovered = load(
            &probe,
            f.scene,
            f.session.revision(),
            SceneSnapshotLimits::default(),
            OperationContext::default(),
            Some(&prior),
        )
        .await
        .unwrap();
        assert!(probe.resource_reads.get() >= 2);
        assert_eq!(recovered.stats.resource_bytes_read, 0);
        assert_eq!(recovered.projection, prior.projection);
        for (blob, bytes) in &prior.blocks {
            assert!(Arc::ptr_eq(bytes, &recovered.blocks[blob]));
        }
    });
}

#[test]
fn missing_material_bad_pin_provider_identity_and_mid_load_changes_reject_without_replacing_prior()
{
    pollster::block_on(async {
        let f = Fixture::new().await;
        let prior = f.load(None).await;
        let before = prior.projection.clone();
        for (fault, code) in [
            (Fault::MissingMaterial, Code::NotFound),
            (Fault::WrongPinOwner, Code::InvalidRequest),
            (Fault::WrongResourceIdentity, Code::InvalidRequest),
            (Fault::ChangedAuthor, Code::RevisionConflict),
            (Fault::ChangedGeneration, Code::RevisionConflict),
        ] {
            let probe = Probe::new(&f, fault).await;
            let error = load(
                &probe,
                f.scene,
                f.session.revision(),
                SceneSnapshotLimits::default(),
                OperationContext::default(),
                Some(&prior),
            )
            .await
            .unwrap_err();
            assert_eq!(error.code(), code, "{error}");
            assert_eq!(prior.projection, before);
        }
        assert_eq!(f.load(Some(&prior)).await.projection, before);
    });
}

#[test]
fn externally_replaced_cached_bytes_are_verified_before_reuse() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let valid = f.load(None).await;
        let mut poisoned = valid.clone();
        let blob = *poisoned.blocks.keys().next().unwrap();
        let mut bytes = poisoned.blocks[&blob].to_vec();
        bytes[0] ^= 0xff;
        assert_eq!(bytes.len(), valid.blocks[&blob].len());
        poisoned.blocks.insert(blob, bytes.into());
        let error = load(
            &f.session,
            f.scene,
            f.session.revision(),
            SceneSnapshotLimits::default(),
            OperationContext::default(),
            Some(&poisoned),
        )
        .await
        .unwrap_err();
        assert_eq!(error.code(), Code::InvalidRequest, "{error}");
        let recovered = f.load(Some(&valid)).await;
        assert_eq!(recovered.projection, valid.projection);
        assert!(Arc::ptr_eq(&valid.blocks[&blob], &recovered.blocks[&blob]));
    });
}

/// Synthetic version history layered over the real imported model and author session.
/// Resource responses preserve exact version/role/digest identities and bounded byte reads.
struct VersionHistory<'a> {
    session: &'a DesktopProjectSession,
    catalog: ResourceCatalog,
    bytes: std::collections::BTreeMap<(AssetId, db::AssetRevisionId, String), Vec<u8>>,
}
impl VersionHistory<'_> {
    fn insert(
        &mut self,
        asset: AssetId,
        revision: db::AssetRevisionId,
        document: AssetDocument,
        blocks: Vec<(&str, Vec<u8>)>,
    ) {
        let mut record = self.catalog.revisions.values().next().unwrap().clone();
        record.id = revision;
        record.asset_id = asset;
        record.parent = None;
        record.blobs.clear();
        for (role, bytes) in std::iter::once(("content", document.encode().unwrap())).chain(blocks)
        {
            record.blobs.push(db::BlobReference {
                role: role.into(),
                blob: BlobId::for_bytes(&bytes),
                len: bytes.len() as u64,
            });
            self.bytes.insert((asset, revision, role.into()), bytes);
        }
        self.catalog.revisions.insert(revision, record);
    }
}
impl ProjectSessionQueryPort for VersionHistory<'_> {
    fn manifest(&self) -> &ProjectManifest {
        self.session.manifest()
    }
    fn current_catalog(&self) -> Result<ResourceCatalog, Error> {
        Ok(self.catalog.clone())
    }
    fn history_state(&self) -> Result<ProjectHistoryState, Error> {
        Ok(self.session.history_state())
    }
    fn current_explorer_snapshot(&self) -> Result<ProjectExplorerSnapshot, Error> {
        ProjectSessionQueryPort::current_explorer_snapshot(self.session)
    }
    fn read_author_document(
        &self,
        request: ProjectAuthorDocumentRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectAuthorDocument> {
        self.session.read_author_document(request, context)
    }
    fn read_resource_blob(
        &self,
        request: ProjectResourceBlobRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectResourceBlob> {
        Box::pin(async move {
            if let Some(bytes) =
                self.bytes
                    .get(&(request.asset, request.revision, request.role.clone()))
            {
                assert_eq!(request.project, self.catalog.project_id);
                assert_eq!(
                    request.expected_project_revision,
                    Some(self.session.revision())
                );
                if bytes.len() as u64 > request.max_bytes
                    || context.check(bytes.len() as u64).is_err()
                {
                    return Err(Error::new(
                        Code::BudgetExceeded,
                        "version fixture",
                        "resource bytes",
                    ));
                }
                Ok(ProjectResourceBlob {
                    project: request.project,
                    project_revision: self.session.revision(),
                    asset: request.asset,
                    revision: request.revision,
                    role: request.role,
                    blob: BlobId::for_bytes(bytes),
                    bytes: bytes.clone(),
                })
            } else {
                self.session.read_resource_blob(request, context).await
            }
        })
    }
}
fn texture_binding(texture: AssetRef) -> TextureBinding {
    TextureBinding {
        id: LocalId::new("base-color").unwrap(),
        texture,
        usage: TextureUsage::BaseColor,
        color_space: ColorSpace::Srgb,
        channels: TextureChannels::Rgba,
        uv_set: 0,
        transform: TextureTransform {
            offset: [0.; 2],
            scale: [1.; 2],
            rotation: 0.,
        },
        sampler: Sampler {
            wrap_u: WrapMode::Repeat,
            wrap_v: WrapMode::Repeat,
            min: FilterMode::Linear,
            mag: FilterMode::Linear,
            mip: None,
        },
    }
}
fn pixel_texture(bytes: &[u8]) -> AssetDocument {
    AssetDocument::new(AssetData::Texture(TextureAsset {
        encoding: cell_3d::asset::TextureEncoding::Raw,
        format: PixelFormat::Rgba8Unorm,
        origin: PixelOrigin::TopLeft,
        blocks: vec![DataBlock {
            role: "pixels/0".into(),
            blob: BlobId::for_bytes(bytes),
            len: bytes.len() as u64,
        }],
        mips: vec![TextureMip {
            width: 1,
            height: 1,
            chunks: vec![BlobSpan {
                role: "pixels/0".into(),
                offset: 0,
                len: 4,
            }],
        }],
    }))
}

#[test]
fn display_demand_adds_only_missing_texture_and_keeps_verified_geometry() {
    use cell_3d::{display::ResourceDemand, projection::ResourceVersion};
    pollster::block_on(async {
        let f = Fixture::new().await;
        let imported = f.load(None).await;
        let mut ids = SequenceIdGenerator::new(32_000_000);
        let texture: AssetId = ids.generate();
        let revision = ids.generate();
        let material_revision = ids.generate();
        let mut port = VersionHistory {
            session: &f.session,
            catalog: f.session.current_catalog(),
            bytes: Default::default(),
        };
        let mut record = port.catalog.assets[&f.material].clone();
        record.id = texture;
        record.kind = AssetKind::Texture;
        record.path = AssetPath::new("Demand.celltexture").unwrap();
        record.current_revision = Some(revision);
        port.catalog.assets.insert(texture, record);
        port.catalog
            .assets
            .get_mut(&f.material)
            .unwrap()
            .current_revision = Some(material_revision);
        let pixels = vec![255, 0, 0, 255];
        port.insert(
            texture,
            revision,
            pixel_texture(&pixels),
            vec![("pixels/0", pixels)],
        );
        let mut material = imported.materials.values().next().unwrap().as_ref().clone();
        material.textures = vec![texture_binding(AssetRef {
            asset: texture,
            revision: None,
        })];
        port.insert(
            f.material,
            material_revision,
            AssetDocument::new(AssetData::Material(material)),
            vec![],
        );
        let mut plan = scene_editor::SceneLoadPlan::describe(
            &port,
            f.scene,
            scene_editor::SceneSnapshotRequest {
                project: f.session.manifest().project_id,
                revision: f.session.revision(),
                limits: Default::default(),
                context: OperationContext::default(),
            },
            ResourceDemand::FLAT,
            Some(Arc::new(
                editor_resources::resource_cache::ResourceCache::default(),
            )),
        )
        .await
        .unwrap();
        while !plan.is_complete() {
            plan.step(&port, one_job(), None).await.unwrap();
        }
        let before = plan.snapshot().clone();
        let version = ResourceVersion {
            asset: texture,
            revision,
        };
        assert_eq!(
            before.readiness[&version],
            scene_editor::SceneResourceReadiness::NotRequested
        );
        let primitive = before.projection.draws[0].geometry.clone();
        let model = &before.resources.models[&f.model].document;
        let geometry = before
            .prepared
            .primitive(primitive.model().expect("imported Model draw"), model)
            .unwrap();
        assert!(plan.request_demand(ResourceDemand::FULL).unwrap());
        assert!(Arc::ptr_eq(
            &geometry,
            &plan
                .snapshot()
                .prepared
                .primitive(primitive.model().expect("imported Model draw"), model)
                .unwrap()
        ));
        let mut objects = 0;
        while !plan.is_complete() {
            let progress = plan.step(&port, one_job(), None).await.unwrap();
            objects += progress.processed_objects;
        }
        assert_eq!(
            objects, 2,
            "only the texture blob and mip preparation may run"
        );
        assert_eq!(
            plan.snapshot().stats.resource_bytes_read - before.stats.resource_bytes_read,
            4
        );
        let loaded = plan.snapshot().clone();
        assert!(!plan.request_demand(ResourceDemand::FLAT).unwrap());
        assert!(!plan.request_demand(ResourceDemand::FULL).unwrap());
        assert_eq!(
            loaded.residency_generation,
            plan.snapshot().residency_generation
        );
        assert!(Arc::ptr_eq(
            &geometry,
            &plan
                .snapshot()
                .prepared
                .primitive(primitive.model().expect("imported Model draw"), model)
                .unwrap()
        ));
        assert!(Arc::ptr_eq(
            &loaded
                .prepared
                .mips(version, &loaded.textures[&version])
                .unwrap(),
            &plan
                .snapshot()
                .prepared
                .mips(version, &loaded.textures[&version])
                .unwrap()
        ));
    });
}

#[test]
fn floating_material_and_texture_resolve_current_when_older_pins_coexist() {
    use cell_3d::projection::ResourceVersion;
    pollster::block_on(async {
        let f = Fixture::new().await;
        let imported = f.load(None).await;
        let mut ids = SequenceIdGenerator::new(31_000_000);
        let old_material = ids.generate();
        let current_material = ids.generate();
        let texture: AssetId = ids.generate();
        let old_texture = ids.generate();
        let current_texture = ids.generate();
        assert!(old_material < current_material);
        assert!(old_texture < current_texture);
        let mut port = VersionHistory {
            session: &f.session,
            catalog: f.session.current_catalog(),
            bytes: Default::default(),
        };
        port.catalog
            .assets
            .get_mut(&f.material)
            .unwrap()
            .current_revision = Some(current_material);
        let mut record = port.catalog.assets[&f.material].clone();
        record.id = texture;
        record.kind = AssetKind::Texture;
        record.path = AssetPath::new("Versioned.celltexture").unwrap();
        record.current_revision = Some(current_texture);
        port.catalog.assets.insert(texture, record);
        for (version, pixels) in [
            (old_texture, vec![255, 0, 0, 255]),
            (current_texture, vec![0, 255, 0, 255]),
        ] {
            port.insert(
                texture,
                version,
                pixel_texture(&pixels),
                vec![("pixels/0", pixels)],
            );
        }
        for (version, pin, double_sided) in [
            (old_material, Some(old_texture), false),
            (current_material, None, true),
        ] {
            let mut material = imported.materials.values().next().unwrap().as_ref().clone();
            material.double_sided = double_sided;
            material.textures = vec![texture_binding(AssetRef {
                asset: texture,
                revision: pin,
            })];
            port.insert(
                f.material,
                version,
                AssetDocument::new(AssetData::Material(material)),
                vec![],
            );
        }
        let mut model = imported.resources.models[&f.model].document.clone();
        model.material_slots[0].material = Some(AssetRef {
            asset: f.material,
            revision: Some(old_material),
        });
        model.material_slots.push(MaterialSlot {
            id: LocalId::new("current-material").unwrap(),
            material: Some(AssetRef {
                asset: f.material,
                revision: None,
            }),
        });
        // Both slots are used, making the two material versions part of visible draw input.
        let mut primitive = model.meshes[0].primitives[0].clone();
        primitive.id = LocalId::new("current-primitive").unwrap();
        primitive.material_slot = Some(LocalId::new("current-material").unwrap());
        model.meshes[0].primitives.push(primitive);
        let model_revision = port.catalog.assets[&f.model].current_revision.unwrap();
        // Preserve the real imported geometry manifest; only the descriptor changes.
        let payload = port.catalog.revisions[&model_revision]
            .blobs
            .iter()
            .filter(|blob| blob.role != "content")
            .cloned()
            .collect::<Vec<_>>();
        port.insert(
            f.model,
            model_revision,
            AssetDocument::new(AssetData::Model(model)),
            vec![],
        );
        port.catalog
            .revisions
            .get_mut(&model_revision)
            .unwrap()
            .blobs
            .extend(payload);
        let snapshot = load(
            &port,
            f.scene,
            f.session.revision(),
            SceneSnapshotLimits::default(),
            OperationContext::default(),
            Some(&imported),
        )
        .await
        .unwrap();
        assert_eq!(snapshot.materials.len(), 2);
        assert_eq!(snapshot.textures.len(), 2);
        assert_eq!(
            snapshot.material_version(AssetRef {
                asset: f.material,
                revision: None
            }),
            Some(ResourceVersion {
                asset: f.material,
                revision: current_material
            })
        );
        assert_eq!(
            snapshot.material_version(AssetRef {
                asset: f.material,
                revision: Some(old_material)
            }),
            Some(ResourceVersion {
                asset: f.material,
                revision: old_material
            })
        );
        assert_eq!(
            snapshot.texture_version(AssetRef {
                asset: texture,
                revision: None
            }),
            Some(ResourceVersion {
                asset: texture,
                revision: current_texture
            })
        );
        assert_eq!(
            snapshot.texture_version(AssetRef {
                asset: texture,
                revision: Some(old_texture)
            }),
            Some(ResourceVersion {
                asset: texture,
                revision: old_texture
            })
        );
        assert!(
            snapshot.materials[&ResourceVersion {
                asset: f.material,
                revision: current_material
            }]
                .double_sided
        );
        assert!(
            !snapshot.materials[&ResourceVersion {
                asset: f.material,
                revision: old_material
            }]
                .double_sided
        );
        assert_eq!(
            snapshot.stats.resource_bytes_read, 8,
            "both distinct pixel versions must be read"
        );
        assert_eq!(
            snapshot.stats.reused_resource_bytes,
            imported.stats.unique_resource_bytes
        );
        assert_eq!(snapshot.projection.draws.len(), 4);
    });
}

async fn add_independent_model(f: &mut Fixture) -> AssetId {
    let mut bytes = Vec::new();
    for value in [0_f32, 0., 0., 2., 0., 0., 0., 2., 0.] {
        bytes.extend(value.to_le_bytes());
    }
    let source=serde_json::to_vec(&serde_json::json!({
        "asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],
        "buffers":[{"byteLength":36,"uri":"triangle.bin"}],"bufferViews":[{"buffer":0,"byteLength":36}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[2,2,0]}]
    })).unwrap();
    execute(
        &f.session,
        ProjectCommand::CreateFolder {
            parent: ProjectEntryRef::Project {
                id: f.session.manifest().project_id,
            },
            name: "Independent".into(),
        },
    );
    let existing: std::collections::BTreeSet<_> =
        f.session.current_catalog().assets.keys().copied().collect();
    let job = StaticGltfImport::begin(
        &f.session,
        ImportOptions::new("independent", "second.gltf"),
        f.session.revision(),
        OperationContext::default(),
    )
    .await
    .unwrap();
    let prepared = job
        .prepare(
            &f.session,
            &source,
            &mut Resolver(bytes.into()),
            &mut f.ids,
            ProjectEntryRef::Folder {
                path: AssetPath::new("Independent").unwrap(),
            },
        )
        .await
        .unwrap();
    assert_eq!(
        f.session.apply_prepared(prepared).await.unwrap().status,
        ProjectCommandStatus::Applied
    );
    let model = f
        .session
        .current_catalog()
        .assets
        .values()
        .find(|a| a.kind == AssetKind::Model && !existing.contains(&a.id))
        .unwrap()
        .id;
    f.action(
        scene_root_ref(f.scene),
        "scene.entity_create",
        [("scene.name", SemanticValue::Text("Independent".into()))],
    );
    let entity = *f.document().roots.last().unwrap();
    f.action(
        entity_ref(f.scene, entity),
        "scene.component_add",
        [
            (
                "scene.component_kind",
                SemanticValue::Text("mesh_renderer".into()),
            ),
            ("scene.model", SemanticValue::Text(model.to_string())),
        ],
    );
    model
}
#[derive(Clone, Copy)]
enum PayloadFault {
    None,
    Busy,
    Corrupt,
    CorruptHeader,
    Missing,
    Denied,
    WrongIdentity,
    Slow,
}
struct BatchProbe<'a> {
    session: &'a DesktopProjectSession,
    target: AssetId,
    fault: Cell<PayloadFault>,
    payload_reads: Cell<usize>,
    gate: Cell<bool>,
    waiting: Cell<bool>,
}
impl ProjectSessionQueryPort for BatchProbe<'_> {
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
    fn read_author_document(
        &self,
        r: ProjectAuthorDocumentRequest,
        c: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectAuthorDocument> {
        self.session.read_author_document(r, c)
    }
    fn read_resource_blob(
        &self,
        r: ProjectResourceBlobRequest,
        c: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectResourceBlob> {
        Box::pin(async move {
            if r.role == "content" {
                let corrupt = r.asset == self.target
                    && matches!(self.fault.get(), PayloadFault::CorruptHeader);
                let mut result = self.session.read_resource_blob(r, c).await?;
                if corrupt {
                    result.bytes[0] ^= 1;
                }
                return Ok(result);
            }
            self.payload_reads.set(self.payload_reads.get() + 1);
            let fault = if r.asset == self.target {
                self.fault.get()
            } else {
                PayloadFault::None
            };
            match fault {
                PayloadFault::Busy => {
                    return Err(Error::new(Code::Busy, "batch test", "reader is contended"));
                }
                PayloadFault::Missing => {
                    return Err(Error::new(Code::NotFound, "batch test", "payload missing"));
                }
                PayloadFault::Denied => {
                    return Err(Error::new(
                        Code::PermissionDenied,
                        "batch test",
                        "permission revoked",
                    ));
                }
                PayloadFault::Slow => {
                    std::future::poll_fn(|cx| {
                        if self.gate.get() {
                            std::task::Poll::Ready(())
                        } else {
                            self.waiting.set(true);
                            cx.waker().wake_by_ref();
                            std::task::Poll::Pending
                        }
                    })
                    .await
                }
                _ => {}
            }
            let mut result = self.session.read_resource_blob(r, c).await?;
            match fault {
                PayloadFault::Corrupt => result.bytes[0] ^= 1,
                PayloadFault::WrongIdentity => {
                    result.asset = SequenceIdGenerator::new(90_000_000).generate()
                }
                _ => {}
            }
            Ok(result)
        })
    }
}
fn batch_probe(f: &Fixture, target: AssetId, fault: PayloadFault) -> BatchProbe<'_> {
    BatchProbe {
        session: &f.session,
        target,
        fault: Cell::new(fault),
        payload_reads: Cell::new(0),
        gate: Cell::new(false),
        waiting: Cell::new(false),
    }
}
async fn describe_plan(
    f: &Fixture,
    port: &dyn ProjectSessionQueryPort,
    context: OperationContext,
) -> scene_editor::SceneLoadPlan {
    scene_editor::SceneLoadPlan::describe(
        port,
        f.scene,
        scene_editor::SceneSnapshotRequest {
            project: f.session.manifest().project_id,
            revision: f.session.revision(),
            limits: SceneSnapshotLimits::default(),
            context,
        },
        cell_3d::display::ResourceDemand::FULL,
        Some(Arc::new(
            editor_resources::resource_cache::ResourceCache::new(Default::default()),
        )),
    )
    .await
    .unwrap()
}
fn one_job() -> scene_editor::SceneLoadStepBudget {
    scene_editor::SceneLoadStepBudget {
        max_payload_bytes: 1024 * 1024,
        max_objects: 1,
    }
}

#[test]
fn progressive_complete_descriptors_then_bounded_jobs_match_full_snapshot_and_preserve_author() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let probe = batch_probe(&f, f.model, PayloadFault::None);
        let revision = f.session.revision();
        let history = f.session.history_state();
        let author = f.session.working_copy(f.scene).unwrap();
        let mut plan = describe_plan(&f, &probe, OperationContext::default()).await;
        assert_eq!(probe.payload_reads.get(), 0);
        assert_eq!(plan.snapshot().projection.draws.len(), 2);
        assert!(plan.snapshot().ready_projection().draws.is_empty());
        assert!(plan.snapshot().blocks.is_empty());
        let mut previous_generation = 0;
        let yields = Cell::new(0);
        for _ in 0..64 {
            if plan.is_complete() {
                break;
            }
            let result = plan
                .step_with_yield(&probe, one_job(), None, || {
                    yields.set(yields.get() + 1);
                    std::future::ready(())
                })
                .await
                .unwrap();
            assert!(result.processed_objects <= 1);
            assert!(result.admitted_payload_bytes <= one_job().max_payload_bytes);
            assert!(result.payload_bytes_read <= result.admitted_payload_bytes);
            assert!(result.residency_generation > previous_generation);
            previous_generation = result.residency_generation;
        }
        assert!(plan.is_complete());
        assert!(yields.get() > 0);
        let snapshot = plan.into_complete_snapshot().unwrap();
        let full = f.load(None).await;
        assert_eq!(snapshot.projection, full.projection);
        assert_eq!(snapshot.blocks, full.blocks);
        assert_eq!(snapshot.ready_projection(), snapshot.projection);
        let mut evaluated = snapshot.projection.clone();
        evaluated.draws[0].world = snapshot.projection.draws[1].world;
        let expected = evaluated.clone();
        snapshot.retain_ready_draws(&mut evaluated);
        assert_eq!(
            evaluated, expected,
            "readiness must preserve evaluated animation transforms"
        );
        assert!(snapshot.stats.authorization_bytes_read > 0);
        assert_eq!(f.session.revision(), revision);
        assert_eq!(f.session.history_state(), history);
        assert_eq!(f.session.working_copy(f.scene).unwrap(), author);
    });
}
#[test]
fn progressive_oversized_blob_reports_backpressure_without_reading_or_advancing() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let probe = batch_probe(&f, f.model, PayloadFault::None);
        let mut plan = describe_plan(&f, &probe, OperationContext::default()).await;
        let result = plan
            .step(
                &probe,
                scene_editor::SceneLoadStepBudget {
                    max_payload_bytes: 1,
                    max_objects: 32,
                },
                None,
            )
            .await
            .unwrap();
        assert_eq!(result.processed_objects, 0);
        assert_eq!(result.admitted_payload_bytes, 0);
        assert_eq!(probe.payload_reads.get(), 0);
        assert_eq!(result.residency_generation, 0);
        assert!(result.minimum_required_payload_bytes.unwrap() > 1);
        while !plan.is_complete() {
            plan.step(&probe, one_job(), None).await.unwrap();
        }
        assert_eq!(plan.snapshot().ready_projection().draws.len(), 2);
    });
}
#[test]
fn progressive_corrupt_or_missing_payload_isolated_from_independent_model() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let independent = add_independent_model(&mut f).await;
        for fault in [PayloadFault::Corrupt, PayloadFault::Missing] {
            let probe = batch_probe(&f, independent, fault);
            let mut plan = describe_plan(&f, &probe, OperationContext::default()).await;
            while !plan.is_complete() {
                plan.step(&probe, one_job(), None).await.unwrap();
            }
            assert_eq!(plan.snapshot().projection.draws.len(), 3);
            assert_eq!(plan.snapshot().ready_projection().draws.len(), 2);
            assert!(
                plan.snapshot()
                    .readiness
                    .iter()
                    .any(|(version, state)| version.asset == independent
                        && matches!(state, scene_editor::SceneResourceReadiness::Failed(_)))
            );
            assert!(plan.into_complete_snapshot().is_err());
        }
    });
}
#[test]
fn progressive_slow_later_resource_keeps_previously_published_draws_available() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let independent = add_independent_model(&mut f).await;
        let probe = batch_probe(&f, independent, PayloadFault::Slow);
        let mut plan = describe_plan(&f, &probe, OperationContext::default()).await;
        let fast = plan.snapshot().current_versions[&f.model];
        plan.prioritize_resources(&[fast]).unwrap();
        while !plan.snapshot().resource_is_ready(fast) {
            plan.prioritize_resources(&[fast]).unwrap();
            plan.step(&probe, one_job(), None).await.unwrap();
        }
        let published = plan.snapshot().clone();
        assert_eq!(published.ready_projection().draws.len(), 2);
        let mut step = Box::pin(plan.step(&probe, one_job(), None));
        let waker = std::task::Waker::noop();
        let mut cx = std::task::Context::from_waker(waker);
        assert!(std::future::Future::poll(step.as_mut(), &mut cx).is_pending());
        assert!(probe.waiting.get());
        assert_eq!(published.ready_projection().draws.len(), 2);
        probe.gate.set(true);
        step.await.unwrap();
        while !plan.is_complete() {
            plan.step(&probe, one_job(), None).await.unwrap();
        }
        assert_eq!(plan.snapshot().ready_projection().draws.len(), 3);
    });
}

#[test]
fn exact_resource_checkpoint_fallback_checks_content_length_project_and_cancel() {
    use scene_editor::{ProjectSceneReadPort, SceneSnapshotReadPort};
    pollster::block_on(async {
        let f = Fixture::new().await;
        let catalog = f.session.current_catalog();
        let view = cell_3d::projection::ResourceVersion {
            asset: f.model,
            revision: catalog.assets[&f.model].current_revision.unwrap(),
        };
        let content = catalog.revisions[&view.revision]
            .blobs
            .iter()
            .find(|blob| blob.role == "content")
            .unwrap();
        let reader = ProjectSceneReadPort::new(&f.session);
        let project = f.session.manifest().project_id;
        let revision = f.session.revision();
        assert_eq!(
            reader
                .reauthorize_resource(
                    project,
                    view,
                    content.blob,
                    content.len,
                    revision,
                    Default::default()
                )
                .await
                .unwrap(),
            content.len,
            "providers without an immutable proof retain the original full header read"
        );
        assert!(
            reader
                .reauthorize_resource(
                    project,
                    view,
                    BlobId::for_bytes(b"different descriptor"),
                    content.len,
                    revision,
                    Default::default()
                )
                .await
                .is_err()
        );
        let replaced = batch_probe(&f, f.model, PayloadFault::CorruptHeader);
        let changed_reader = ProjectSceneReadPort::new(&replaced);
        assert!(
            changed_reader
                .reauthorize_resource(
                    project,
                    view,
                    content.blob,
                    content.len,
                    revision,
                    Default::default()
                )
                .await
                .is_err(),
            "the same version/hash claim cannot reuse a proof for replacement descriptor bytes"
        );
        assert!(
            reader
                .reauthorize_resource(
                    project,
                    view,
                    content.blob,
                    content.len + 1,
                    revision,
                    Default::default()
                )
                .await
                .is_err()
        );
        assert!(
            reader
                .reauthorize_resource(
                    SequenceIdGenerator::new(99_991_100).generate(),
                    view,
                    content.blob,
                    content.len,
                    revision,
                    Default::default()
                )
                .await
                .is_err()
        );
        let cancelled = OperationContext::default();
        cancelled.cancellation.cancel();
        assert_eq!(
            reader
                .reauthorize_resource(
                    project,
                    view,
                    content.blob,
                    content.len,
                    revision,
                    cancelled
                )
                .await
                .unwrap_err()
                .code(),
            Code::Cancelled
        );
    });
}

#[test]
fn progressive_busy_keeps_completed_batches_and_resumes_the_same_pending_resource() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let independent = add_independent_model(&mut f).await;
        let probe = batch_probe(&f, independent, PayloadFault::Busy);
        let mut plan = describe_plan(&f, &probe, OperationContext::default()).await;
        let fast = plan.snapshot().current_versions[&f.model];
        while !plan.snapshot().resource_is_ready(fast) {
            plan.prioritize_resources(&[fast]).unwrap();
            plan.step(&probe, one_job(), None).await.unwrap();
        }
        let before = plan.snapshot().clone();
        let read_before = probe.payload_reads.get();
        let metadata_before = plan.metadata_proofs_built();
        for _ in 0..12 {
            let error = plan.step(&probe, one_job(), None).await.unwrap_err();
            assert_eq!(error.code(), Code::Busy);
            assert!(error.provider_message().starts_with("[step]"));
            assert!(plan.fatal_error().is_none());
            assert_eq!(plan.snapshot().stats, before.stats);
            assert_eq!(
                plan.metadata_proofs_built(),
                metadata_before + 1,
                "immutable metadata work is retained and reported even when the batch is Busy"
            );
            assert_eq!(
                plan.snapshot().residency_generation,
                before.residency_generation
            );
            assert_eq!(plan.snapshot().readiness, before.readiness);
            assert_eq!(
                plan.snapshot().ready_projection(),
                before.ready_projection()
            );
            for (hash, bytes) in &before.blocks {
                assert!(Arc::ptr_eq(&plan.snapshot().blocks[hash], bytes));
            }
        }
        assert_eq!(probe.payload_reads.get(), read_before + 12);
        probe.fault.set(PayloadFault::None);
        while !plan.is_complete() {
            plan.step(&probe, one_job(), None).await.unwrap();
        }
        assert_eq!(plan.snapshot().ready_projection().draws.len(), 3);
        assert!(plan.snapshot().resource_is_ready(fast));
        for (hash, bytes) in &before.blocks {
            assert!(Arc::ptr_eq(&plan.snapshot().blocks[hash], bytes));
        }
    });
}

#[test]
fn progressive_busy_then_cancellation_or_permission_failure_stays_terminal_and_keeps_prior_batches()
{
    pollster::block_on(async {
        for cancel in [false, true] {
            let mut f = Fixture::new().await;
            let independent = add_independent_model(&mut f).await;
            let probe = batch_probe(&f, independent, PayloadFault::Busy);
            let context = OperationContext::default();
            let mut plan = describe_plan(&f, &probe, context.clone()).await;
            let fast = plan.snapshot().current_versions[&f.model];
            while !plan.snapshot().resource_is_ready(fast) {
                plan.prioritize_resources(&[fast]).unwrap();
                plan.step(&probe, one_job(), None).await.unwrap();
            }
            let before = plan.snapshot().clone();
            assert_eq!(
                plan.step(&probe, one_job(), None).await.unwrap_err().code(),
                Code::Busy
            );
            assert!(plan.fatal_error().is_none());
            let expected = if cancel {
                context.cancellation.cancel();
                Code::Cancelled
            } else {
                probe.fault.set(PayloadFault::Denied);
                Code::PermissionDenied
            };
            assert_eq!(
                plan.step(&probe, one_job(), None).await.unwrap_err().code(),
                expected
            );
            assert_eq!(plan.fatal_error().unwrap().code(), expected);
            let read_after_error = probe.payload_reads.get();
            probe.fault.set(PayloadFault::None);
            assert_eq!(
                plan.step(&probe, one_job(), None).await.unwrap_err().code(),
                expected
            );
            assert_eq!(probe.payload_reads.get(), read_after_error);
            assert_eq!(plan.snapshot().stats, before.stats);
            assert_eq!(
                plan.snapshot().residency_generation,
                before.residency_generation
            );
            assert_eq!(
                plan.snapshot().ready_projection(),
                before.ready_projection()
            );
        }
    });
}
#[test]
fn progressive_permission_identity_cancel_and_changed_author_poison_without_partial_publish() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        for fault in [PayloadFault::Denied, PayloadFault::WrongIdentity] {
            let probe = batch_probe(&f, f.model, fault);
            let mut plan = describe_plan(&f, &probe, OperationContext::default()).await;
            let before = plan.snapshot().clone();
            assert!(plan.step(&probe, one_job(), None).await.is_err());
            assert!(plan.fatal_error().is_some());
            assert_eq!(
                plan.snapshot().residency_generation,
                before.residency_generation
            );
            assert!(plan.snapshot().blocks.is_empty());
            probe.fault.set(PayloadFault::None);
            assert!(plan.step(&probe, one_job(), None).await.is_err());
        }
        let context = OperationContext::default();
        let mut plan = describe_plan(&f, &f.session, context.clone()).await;
        context.cancellation.cancel();
        assert_eq!(
            plan.step(&f.session, one_job(), None)
                .await
                .unwrap_err()
                .code(),
            Code::Cancelled
        );
        let mut plan = describe_plan(&f, &f.session, OperationContext::default()).await;
        f.translate(2.);
        assert_eq!(
            plan.step(&f.session, one_job(), None)
                .await
                .unwrap_err()
                .code(),
            Code::RevisionConflict
        );
        assert_eq!(plan.snapshot().residency_generation, 0);
    });
}

#[test]
fn progressive_metadata_validation_is_lazy_and_once_per_resource_across_batches() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        add_independent_model(&mut f).await;
        let original = f.load(None).await;
        let mut model = original.resources.models[&f.model].document.clone();
        let old_blocks = model.blocks.clone();
        let mut blocks = Vec::new();
        let mut payloads: Vec<(String, Vec<u8>)> = Vec::new();
        for primitive in model.meshes.iter_mut().flat_map(|m| &mut m.primitives) {
            let streams = std::iter::once(&mut primitive.positions)
                .chain(std::iter::once(&mut primitive.indices))
                .chain(primitive.normals.iter_mut())
                .chain(primitive.tangents.iter_mut())
                .chain(primitive.texcoords.iter_mut())
                .chain(primitive.colors.iter_mut())
                .chain(primitive.joints.iter_mut())
                .chain(primitive.weights.iter_mut());
            for stream in streams {
                for span in &mut stream.chunks {
                    let original_block = old_blocks.iter().find(|b| b.role == span.role).unwrap();
                    let source = &original.blocks[&original_block.blob];
                    let bytes =
                        source[span.offset as usize..(span.offset + span.len) as usize].to_vec();
                    let role = format!("split/{}", payloads.len());
                    blocks.push(DataBlock {
                        role: role.clone(),
                        blob: BlobId::for_bytes(&bytes),
                        len: bytes.len() as u64,
                    });
                    span.role = role.clone();
                    span.offset = 0;
                    payloads.push((role, bytes));
                }
            }
        }
        model.blocks = blocks;
        assert!(
            model.blocks.len() >= 2,
            "exercise multiple blocks of one descriptor"
        );
        let mut port = VersionHistory {
            session: &f.session,
            catalog: f.session.current_catalog(),
            bytes: Default::default(),
        };
        let revision = SequenceIdGenerator::new(910_000_000).generate();
        port.catalog
            .assets
            .get_mut(&f.model)
            .unwrap()
            .current_revision = Some(revision);
        port.insert(
            f.model,
            revision,
            AssetDocument::new(AssetData::Model(model)),
            payloads
                .iter()
                .map(|(role, bytes)| (role.as_str(), bytes.clone()))
                .collect(),
        );
        let mut small = describe_plan(&f, &port, OperationContext::default()).await;
        let step = small.step(&port, one_job(), None).await.unwrap();
        assert_eq!(step.processed_objects, 1);
        assert_eq!(
            step.payload_metadata_validations, 1,
            "do not eagerly validate both queued models"
        );
        assert!(!step.complete);
        let mut small_validations = step.payload_metadata_validations;
        while !small.is_complete() {
            small_validations += small
                .step(&port, one_job(), None)
                .await
                .unwrap()
                .payload_metadata_validations;
        }
        assert_eq!(
            small_validations, 2,
            "each immutable model owner is validated once across one-object batches"
        );
        assert_eq!(
            small.snapshot().ready_projection().draws.len(),
            original.projection.draws.len()
        );
        let mut full = describe_plan(&f, &port, OperationContext::default()).await;
        let step = full
            .step(
                &port,
                scene_editor::SceneLoadStepBudget {
                    max_objects: 128,
                    max_payload_bytes: 1024 * 1024,
                },
                None,
            )
            .await
            .unwrap();
        assert!(step.complete);
        assert_eq!(
            step.payload_metadata_validations, 2,
            "each of two model descriptors is built once, not once per blob"
        );
        assert!(
            full.snapshot().stats.payload_role_validations
                > step.payload_metadata_validations as u64,
            "every block keeps its typed role validation"
        );
        assert_eq!(
            full.snapshot().ready_projection().draws.len(),
            original.projection.draws.len()
        );
    });
}
