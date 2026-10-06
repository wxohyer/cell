#![cfg(target_arch = "wasm32")]
//! Browser persistence and author-edit acceptance. No application UI or GPU rendering is exercised.
//! Each test creates its own uniquely named project and only reopens that generated ProjectId.

use std::{rc::Rc, sync::Arc};

use cell_3d::document::SceneEntityId;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{
    ProjectAccessMode, ProjectAuthorDocument, ProjectAuthorDocumentRequest, ProjectCommand,
    ProjectCommandResult, ProjectCommandStatus, ProjectEntryRef, ProjectErrorCode,
    ProjectExplorerSnapshot, ProjectHistoryState, ProjectPreparedCommand, ProjectRevision,
    ProjectSessionErrorCode, ProjectSessionPort, WebProjectSession, WebProjectSessionRegistry,
};
use cell_storage::OperationContext;
use db::{AssetId, AssetKind, AssetPath, ProjectId, ResourceCatalog};
use scene_editor::{
    GltfImportError, ImportRecordAdapter, ImportedScenePrefab, PrefabProjectAdapter,
    SceneEditRequest, SceneEditTarget, SceneProjectAdapter, SceneResourceSnapshot,
    SceneSnapshotLimits, ThreeDResourceAdapter, created_scene_entity, import_self_contained_glb,
    prepare_scene_edit,
};
use wasm_bindgen_test::*;

wasm_bindgen_test_configure!(run_in_browser);

struct Fixture {
    registry: WebProjectSessionRegistry,
    session: Rc<WebProjectSession>,
    ids: SystemIdGenerator,
}

impl Fixture {
    async fn new(label: &str) -> Self {
        let mut ids = SystemIdGenerator;
        let nonce: ProjectId = ids.generate();
        let registry = WebProjectSessionRegistry::open().await.unwrap();
        let session = registry
            .create_project(&format!("Scene editing acceptance {label} {nonce}"))
            .await
            .unwrap();
        register_adapters(session.as_ref());
        Self {
            registry,
            session,
            ids,
        }
    }

    fn target(&self, scene: AssetId) -> SceneEditTarget {
        SceneEditTarget {
            project: self.session.manifest().project_id,
            scene,
            expected_project_revision: self.session.revision().unwrap(),
        }
    }

    async fn create_scene(&self, name: &str) -> AssetId {
        execute(
            self.session.as_ref(),
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project {
                    id: self.session.manifest().project_id,
                },
                name: name.into(),
                kind: AssetKind::Scene,
            },
        )
        .await;
        self.session
            .current_catalog()
            .unwrap()
            .asset_by_path(&AssetPath::new(name).unwrap())
            .unwrap()
            .id
    }

    async fn prepare(
        &mut self,
        scene: AssetId,
        request: SceneEditRequest,
    ) -> ProjectPreparedCommand {
        let target = self.target(scene);
        let before = published(self.session.as_ref());
        let plan = prepare_scene_edit(
            self.session.as_ref(),
            target,
            request,
            "Browser Scene acceptance",
            &mut self.ids,
            OperationContext::default(),
        )
        .await
        .unwrap()
        .expect("test request changes the Scene");
        assert_eq!(
            published(self.session.as_ref()),
            before,
            "preparing must not publish or add history"
        );
        plan
    }

    async fn apply(&mut self, scene: AssetId, request: SceneEditRequest) -> ProjectCommandResult {
        let plan = self.prepare(scene, request).await;
        // Use the same session's shared command port, not an alternate editor session.
        let result =
            cell_project::ProjectSessionCommandPort::apply_prepared(self.session.as_ref(), plan)
                .await
                .unwrap();
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        result
    }

    async fn instantiate(&mut self, scene: AssetId, prefab: AssetId, name: &str) -> SceneEntityId {
        let result = self
            .apply(
                scene,
                SceneEditRequest::InstantiatePrefab {
                    parent: None,
                    prefab,
                    name: name.into(),
                },
            )
            .await;
        created_scene_entity(&result, scene)
            .expect("one author instance is selected from its full Diff")
    }

    async fn import(
        &mut self,
        bytes: &[u8],
        context: OperationContext,
    ) -> Result<ImportedScenePrefab, GltfImportError> {
        let project = self.session.manifest().project_id;
        let revision = self.session.revision().unwrap();
        import_self_contained_glb(
            self.session.as_ref(),
            project,
            revision,
            bytes,
            "shared-triangle.glb",
            &mut self.ids,
            context,
        )
        .await
    }
}

fn register_adapters(port: &dyn ProjectSessionPort) {
    for adapter in [
        Arc::new(SceneProjectAdapter::new()) as Arc<dyn cell_project::ProjectDomainAdapter>,
        Arc::new(PrefabProjectAdapter::new()),
        Arc::new(ThreeDResourceAdapter::new()),
        Arc::new(ImportRecordAdapter::new()),
    ] {
        port.register_domain_adapter(adapter).unwrap();
    }
}

async fn execute(port: &dyn ProjectSessionPort, command: ProjectCommand) -> ProjectCommandResult {
    let result = port
        .execute_command(command, "Browser Scene acceptance".into())
        .await
        .unwrap();
    assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
    result
}

type PublishedState = (
    ProjectRevision,
    ProjectHistoryState,
    ResourceCatalog,
    ProjectExplorerSnapshot,
);
fn published(port: &dyn ProjectSessionPort) -> PublishedState {
    let snapshot = port.current_explorer_snapshot().unwrap();
    (
        ProjectRevision::new(snapshot.generation),
        port.history_state().unwrap(),
        port.current_catalog().unwrap(),
        snapshot,
    )
}

async fn author(port: &dyn ProjectSessionPort, scene: AssetId) -> ProjectAuthorDocument {
    port.read_author_document(
        ProjectAuthorDocumentRequest {
            project: port.manifest().project_id,
            asset: scene,
            expected_project_revision: ProjectRevision::new(
                port.current_explorer_snapshot().unwrap().generation,
            ),
            max_bytes: 1024 * 1024,
        },
        OperationContext::default(),
    )
    .await
    .unwrap()
}

async fn snapshot(
    port: &dyn ProjectSessionPort,
    scene: AssetId,
    previous: Option<&SceneResourceSnapshot>,
) -> SceneResourceSnapshot {
    let before = published(port);
    let snapshot = SceneResourceSnapshot::load(
        port,
        scene,
        scene_editor::SceneSnapshotRequest {
            project: port.manifest().project_id,
            revision: before.0,
            limits: SceneSnapshotLimits::default(),
            context: OperationContext::default(),
        },
        previous,
    )
    .await
    .unwrap();
    assert_eq!(snapshot.project, port.manifest().project_id);
    assert_eq!(snapshot.scene_asset, scene);
    assert_eq!(snapshot.project_revision, before.0);
    assert_eq!(
        published(port),
        before,
        "reading a render snapshot must not alter project state"
    );
    snapshot
}

/// One fixed self-contained glTF 2.0 triangle, with one indexed primitive and a material.
fn triangle_glb() -> Vec<u8> {
    let mut bin: Vec<u8> = [0_f32, 0., 0., 1., 0., 0., 0., 1., 0.]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect();
    bin.extend([0_u16, 1, 2].into_iter().flat_map(u16::to_le_bytes));
    let mut json = serde_json::to_vec(&serde_json::json!({
        "asset":{"version":"2.0"}, "scene":0, "scenes":[{"nodes":[0]}],
        "nodes":[{"name":"Triangle","mesh":0}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0},"indices":1,"material":0}]}],
        "materials":[{"pbrMetallicRoughness":{"baseColorFactor":[0.8,0.4,0.2,1.0]}}],
        "buffers":[{"byteLength":bin.len()}],
        "bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":6}],
        "accessors":[
            {"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},
            {"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}
        ]
    })).unwrap();
    while json.len() % 4 != 0 {
        json.push(b' ');
    }
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let length = 12 + 8 + json.len() + 8 + bin.len();
    let mut bytes = Vec::with_capacity(length);
    bytes.extend(b"glTF");
    bytes.extend(2_u32.to_le_bytes());
    bytes.extend((length as u32).to_le_bytes());
    bytes.extend((json.len() as u32).to_le_bytes());
    bytes.extend(0x4e4f_534a_u32.to_le_bytes());
    bytes.extend(json);
    bytes.extend((bin.len() as u32).to_le_bytes());
    bytes.extend(0x004e_4942_u32.to_le_bytes());
    bytes.extend(bin);
    bytes
}

#[wasm_bindgen_test(async)]
async fn browser_import_instances_shared_model_history_and_readonly_reopen() {
    let mut f = Fixture::new("shared-model").await;
    let project = f.session.manifest().project_id;
    let bytes = triangle_glb();
    let first_import = f.import(&bytes, OperationContext::default()).await.unwrap();
    let after_first = f.session.current_catalog().unwrap();
    let second_import = f.import(&bytes, OperationContext::default()).await.unwrap();
    let catalog = f.session.current_catalog().unwrap();
    assert_ne!(first_import.prefab, second_import.prefab);
    assert_ne!(
        catalog.assets[&first_import.prefab].path,
        catalog.assets[&second_import.prefab].path
    );
    let first_models = after_first
        .assets
        .values()
        .filter(|asset| asset.kind == AssetKind::Model)
        .map(|asset| asset.id)
        .collect::<Vec<_>>();
    let second_models = catalog
        .assets
        .values()
        .filter(|asset| {
            asset.kind == AssetKind::Model && !after_first.assets.contains_key(&asset.id)
        })
        .map(|asset| asset.id)
        .collect::<Vec<_>>();
    assert_eq!(first_models.len(), 1);
    assert_eq!(second_models.len(), 1);
    assert_ne!(
        first_models[0], second_models[0],
        "same input name does not reuse imported asset identities"
    );

    let scene = f.create_scene("Acceptance.scene").await;
    let first = f.instantiate(scene, second_import.prefab, "Left").await;
    let second = f.instantiate(scene, second_import.prefab, "Right").await;
    assert_ne!(first, second);
    f.apply(
        scene,
        SceneEditRequest::SetTranslation {
            entity: first,
            translation: [-2., 1., 3.],
        },
    )
    .await;
    f.apply(
        scene,
        SceneEditRequest::SetTransform {
            entity: second,
            transform: cell_3d::document::SceneTransform {
                translation: [2., 4., 6.],
                rotation: [0., 0.6, 0., 0.8],
                scale: [-2., 3., 0.5],
            },
        },
    )
    .await;
    let edited = snapshot(f.session.as_ref(), scene, None).await;
    assert!(edited.author_dirty);
    assert_eq!(edited.scene.entities.len(), 2);
    assert_eq!(
        edited.scene.transform(first).unwrap().translation,
        [-2., 1., 3.]
    );
    assert_eq!(
        edited.scene.transform(second).unwrap().translation,
        [2., 4., 6.]
    );
    assert_eq!(
        edited.scene.transform(second).unwrap().rotation,
        [0., 0.6, 0., 0.8]
    );
    assert_eq!(
        edited.scene.transform(second).unwrap().scale,
        [-2., 3., 0.5]
    );
    assert_eq!(
        edited.scene.transform(first).unwrap().rotation,
        [0., 0., 0., 1.]
    );
    assert_eq!(edited.scene.transform(first).unwrap().scale, [1.; 3]);
    assert_eq!(edited.resources.models.len(), 1);
    assert_eq!(edited.resources.prefabs.len(), 1);
    assert_eq!(edited.projection.draws.len(), 2);
    assert_eq!(edited.projection.unique_primitives, 1);
    assert_eq!(
        edited.projection.draws[0].geometry,
        edited.projection.draws[1].geometry
    );
    assert_eq!(
        edited.projection.draws[0]
            .geometry
            .model()
            .expect("fixture uses an imported Model primitive")
            .model
            .asset,
        second_models[0]
    );
    let origins: Vec<_> = edited
        .projection
        .draws
        .iter()
        .map(|draw| draw.world.transform_point([0.; 3]))
        .collect();
    assert!(origins.contains(&[-2., 1., 3.]) && origins.contains(&[2., 4., 6.]));

    execute(f.session.as_ref(), ProjectCommand::Undo).await;
    let undone = snapshot(f.session.as_ref(), scene, Some(&edited)).await;
    assert_eq!(
        undone.scene.transform(first).unwrap().translation,
        [-2., 1., 3.]
    );
    assert_eq!(undone.scene.transform(second).unwrap().translation, [0.; 3]);
    execute(f.session.as_ref(), ProjectCommand::Redo).await;
    let redone = snapshot(f.session.as_ref(), scene, Some(&undone)).await;
    assert_eq!(redone.projection, edited.projection);
    assert_eq!(redone.stats.resource_bytes_read, 0);
    assert!(redone.stats.reused_resource_bytes > 0);
    f.apply(
        scene,
        SceneEditRequest::Save {
            message: "Browser Scene saved".into(),
        },
    )
    .await;
    let saved = snapshot(f.session.as_ref(), scene, Some(&redone)).await;
    let saved_author = author(f.session.as_ref(), scene).await;
    assert!(!saved.author_dirty);
    assert!(saved_author.saved_revision.is_some());
    drop(f.session);
    drop(f.registry);

    let registry = WebProjectSessionRegistry::open().await.unwrap();
    let reopened = registry
        .open_project(project, ProjectAccessMode::ReadOnly)
        .await
        .unwrap();
    register_adapters(reopened.as_ref());
    let before = published(reopened.as_ref());
    let loaded = snapshot(reopened.as_ref(), scene, None).await;
    assert!(!loaded.author_dirty);
    assert_eq!(loaded.scene, saved.scene);
    assert_eq!(loaded.projection, saved.projection);
    assert_eq!(loaded.resources.models.len(), 1);
    assert_eq!(loaded.projection.draws.len(), 2);
    let actual_author = author(reopened.as_ref(), scene).await;
    assert_eq!(actual_author.document.bytes, saved_author.document.bytes);
    assert_eq!(actual_author.saved_revision, saved_author.saved_revision);
    let readonly = prepare_scene_edit(
        reopened.as_ref(),
        SceneEditTarget {
            project,
            scene,
            expected_project_revision: reopened.revision().unwrap(),
        },
        SceneEditRequest::CreateEntity {
            parent: None,
            name: "Forbidden".into(),
        },
        "Readonly edit",
        &mut f.ids,
        OperationContext::default(),
    )
    .await
    .err()
    .expect("read-only preparation must reject author changes");
    assert_eq!(readonly.code(), ProjectSessionErrorCode::ReadOnly);
    assert_eq!(published(reopened.as_ref()), before);
    assert_eq!(author(reopened.as_ref(), scene).await, actual_author);
    let unchanged = snapshot(reopened.as_ref(), scene, Some(&loaded)).await;
    assert_eq!(unchanged.scene, loaded.scene);
    assert_eq!(unchanged.projection, loaded.projection);
}

#[wasm_bindgen_test(async)]
async fn browser_prepared_save_and_translation_cannot_overwrite_a_later_scene_edit() {
    let mut f = Fixture::new("stale-plans").await;
    let scene = f.create_scene("Versioned.scene").await;
    let created = f
        .apply(
            scene,
            SceneEditRequest::CreateEntity {
                parent: None,
                name: "Entity".into(),
            },
        )
        .await;
    let entity = created_scene_entity(&created, scene).unwrap();
    f.apply(
        scene,
        SceneEditRequest::Save {
            message: "Saved baseline".into(),
        },
    )
    .await;
    let baseline_revision = author(f.session.as_ref(), scene).await.saved_revision;
    f.apply(
        scene,
        SceneEditRequest::SetTranslation {
            entity,
            translation: [1., 2., 3.],
        },
    )
    .await;
    let old_save = f
        .prepare(
            scene,
            SceneEditRequest::Save {
                message: "Reviewed earlier translation".into(),
            },
        )
        .await;
    let old_edit = f
        .prepare(
            scene,
            SceneEditRequest::SetTranslation {
                entity,
                translation: [99.; 3],
            },
        )
        .await;
    f.apply(
        scene,
        SceneEditRequest::SetTranslation {
            entity,
            translation: [4., 5., 6.],
        },
    )
    .await;
    let before = published(f.session.as_ref());
    let accepted_author = author(f.session.as_ref(), scene).await;
    for plan in [old_save, old_edit] {
        let result =
            cell_project::ProjectSessionCommandPort::apply_prepared(f.session.as_ref(), plan)
                .await
                .unwrap();
        assert_eq!(result.status, ProjectCommandStatus::Conflict);
        assert!(
            result
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == ProjectErrorCode::RevisionConflict)
        );
        assert_eq!(published(f.session.as_ref()), before);
        assert_eq!(author(f.session.as_ref(), scene).await, accepted_author);
    }
    assert!(accepted_author.document.dirty);
    assert_eq!(accepted_author.saved_revision, baseline_revision);
    let loaded = snapshot(f.session.as_ref(), scene, None).await;
    assert_eq!(
        loaded.scene.transform(entity).unwrap().translation,
        [4., 5., 6.]
    );
    f.apply(
        scene,
        SceneEditRequest::Save {
            message: "Reviewed current translation".into(),
        },
    )
    .await;
    let saved = author(f.session.as_ref(), scene).await;
    assert!(!saved.document.dirty);
    assert_ne!(saved.saved_revision, baseline_revision);
}

#[wasm_bindgen_test(async)]
async fn browser_precancelled_glb_keeps_existing_assets_directories_and_history() {
    let mut f = Fixture::new("cancelled-import").await;
    let scene = f.create_scene("Existing.scene").await;
    f.apply(
        scene,
        SceneEditRequest::CreateEntity {
            parent: None,
            name: "Keep me".into(),
        },
    )
    .await;
    let before = published(f.session.as_ref());
    let original_author = author(f.session.as_ref(), scene).await;
    let context = OperationContext::default();
    context.cancellation.cancel();
    let error = f.import(&triangle_glb(), context).await.unwrap_err();
    assert!(
        matches!(error, GltfImportError::Session(error) if error.code() == ProjectSessionErrorCode::Cancelled)
    );
    assert_eq!(
        published(f.session.as_ref()),
        before,
        "cancellation must not publish assets or even an empty import folder"
    );
    assert_eq!(author(f.session.as_ref(), scene).await, original_author);
    let successful = f
        .import(&triangle_glb(), OperationContext::default())
        .await
        .unwrap();
    assert_eq!(successful.applied.status, ProjectCommandStatus::Applied);
    assert_eq!(
        author(f.session.as_ref(), scene).await.document.bytes,
        original_author.document.bytes
    );
    assert!(
        f.session
            .current_catalog()
            .unwrap()
            .assets
            .contains_key(&successful.prefab)
    );
}

async fn camera_edit_once(
    fixture: &mut Fixture,
    scene: AssetId,
    request: SceneEditRequest,
) -> ProjectCommandResult {
    let before = published(fixture.session.as_ref());
    let before_author = author(fixture.session.as_ref(), scene).await;
    let applied = fixture.apply(scene, request).await;
    let after = published(fixture.session.as_ref());
    assert_eq!(
        after.0,
        before.0.next().unwrap(),
        "one command advances exactly one project revision"
    );
    assert_eq!(
        after.1.undo_len,
        before.1.undo_len + 1,
        "one command creates exactly one history transaction"
    );
    assert_eq!(
        author(fixture.session.as_ref(), scene)
            .await
            .document
            .revision,
        before_author.document.revision + 1
    );
    assert!(applied.diff.changes.iter().any(|change|matches!(change,cell_project::ProjectChange::Semantic {asset,diff,..} if *asset==scene && !diff.changes.is_empty())),"the actual persisted component changes must be in the semantic Diff");
    applied
}
async fn camera_document(
    port: &dyn ProjectSessionPort,
    scene: AssetId,
) -> cell_3d::document::SceneDocument {
    let body = author(port, scene).await;
    let document = SceneProjectAdapter::new()
        .decode(&body.document.bytes)
        .unwrap();
    assert_eq!(document.format_generation, "cell-baseline-1");
    assert_eq!(document.schema_id, "cell.scene");
    assert_eq!(document.schema_version, 1);
    document
}

#[wasm_bindgen_test(async)]
async fn browser_current_controlled_cameras_use_one_transaction_and_keep_ids_through_undo_save_reconnect()
 {
    use cell_3d::{
        camera_controller::{CameraControllerConfig, CameraControllerKind},
        document::{SceneCamera, SceneComponentKind, SceneTransform},
    };
    use cell_storage::{AsyncStorage, WebHybridStorage, WebStorageTier};
    let mut f = Fixture::new("current-camera-controllers").await;
    assert_eq!(
        f.session.storage_tier().unwrap(),
        WebStorageTier::IndexedDbWithOpfsContent,
        "this acceptance uses actual IndexedDB metadata and OPFS content"
    );
    let project = f.session.manifest().project_id;
    assert_eq!(f.session.manifest().format_generation, "cell-baseline-1");
    assert_eq!(f.session.current_catalog().unwrap().schema_version, 1);
    let scene = f.create_scene("Cameras.scene").await;
    let mut entities = Vec::new();
    let mut cameras = Vec::new();
    let mut controllers = Vec::new();
    for (index, kind) in CameraControllerKind::ALL.into_iter().enumerate() {
        let transform = SceneTransform {
            translation: [index as f64 * 4., 2., 5.],
            ..Default::default()
        };
        let result = camera_edit_once(
            &mut f,
            scene,
            SceneEditRequest::CreateControlledCamera {
                parent: None,
                name: format!("Camera {kind:?}"),
                camera: SceneCamera::perspective_default(),
                controller: kind.default_config(),
                transform,
            },
        )
        .await;
        let entity = created_scene_entity(&result, scene).unwrap();
        let document = camera_document(f.session.as_ref(), scene).await;
        assert_eq!(
            document.entities[&entity].components.len(),
            3,
            "one Entity owns Transform + Camera + exactly one controller"
        );
        assert_eq!(*document.transform(entity).unwrap(), transform);
        let camera = document.entities[&entity]
            .components
            .iter()
            .copied()
            .find(|id| {
                matches!(
                    document.components[id].kind,
                    SceneComponentKind::Camera { .. }
                )
            })
            .unwrap();
        let controller = document.entities[&entity]
            .components
            .iter()
            .copied()
            .find(|id| {
                CameraControllerConfig::from_component(&document.components[id].kind).is_some()
            })
            .unwrap();
        assert_eq!(
            CameraControllerConfig::from_component(&document.components[&controller].kind).unwrap(),
            kind.default_config()
        );
        assert_eq!(
            document.main_camera, None,
            "presets never silently change the main reference"
        );
        entities.push(entity);
        cameras.push(camera);
        controllers.push(controller);
    }
    assert_eq!(
        f.session.current_catalog().unwrap().assets.len(),
        1,
        "controllers do not allocate hidden resources"
    );
    for (index, kind) in CameraControllerKind::ALL.into_iter().enumerate() {
        let mut config = kind.default_config();
        match &mut config {
            CameraControllerConfig::Orbit(v) => {
                v.focus_distance = 12.;
                v.enabled = false;
            }
            CameraControllerConfig::PlanarMove(v) => {
                v.movement_speed = 7.;
                v.enabled = false;
            }
            CameraControllerConfig::Fly(v) => {
                v.movement_speed = 9.;
                v.enabled = false;
            }
        }
        camera_edit_once(
            &mut f,
            scene,
            SceneEditRequest::SetCameraController {
                component: controllers[index],
                config: config.clone(),
            },
        )
        .await;
        let document = camera_document(f.session.as_ref(), scene).await;
        assert_eq!(
            CameraControllerConfig::from_component(&document.components[&controllers[index]].kind)
                .unwrap(),
            config
        );
        assert_eq!(
            document.components[&controllers[index]].entity, entities[index],
            "parameter edits preserve full ownership and identity"
        );
    }
    camera_edit_once(
        &mut f,
        scene,
        SceneEditRequest::SetMainCamera {
            camera: Some(cameras[0]),
        },
    )
    .await;
    let before_replace = camera_document(f.session.as_ref(), scene).await;
    let old_controller = controllers[0];
    let replacement = camera_edit_once(
        &mut f,
        scene,
        SceneEditRequest::ReplaceCameraController {
            component: old_controller,
            config: CameraControllerKind::PlanarMove.default_config(),
        },
    )
    .await;
    let replaced = camera_document(f.session.as_ref(), scene).await;
    let new_controller = replaced.entities[&entities[0]]
        .components
        .iter()
        .copied()
        .find(|id| CameraControllerConfig::from_component(&replaced.components[id].kind).is_some())
        .unwrap();
    assert_ne!(new_controller, old_controller);
    assert!(!replaced.components.contains_key(&old_controller));
    assert_eq!(replaced.main_camera, Some(cameras[0]));
    assert!(replacement.diff.changes.iter().any(|change|matches!(change,cell_project::ProjectChange::Semantic{diff,..} if diff.changes.iter().any(|change|matches!(change,cell_semantics::SemanticChange::NodeRemoved{target} if *target == scene_editor::component_ref(scene,entities[0],old_controller))))));
    execute(f.session.as_ref(), ProjectCommand::Undo).await;
    assert_eq!(
        camera_document(f.session.as_ref(), scene).await,
        before_replace
    );
    execute(f.session.as_ref(), ProjectCommand::Redo).await;
    assert_eq!(
        camera_document(f.session.as_ref(), scene).await,
        replaced,
        "redo restores the same replacement identity"
    );
    controllers[0] = new_controller;
    let before = published(f.session.as_ref());
    let accepted = author(f.session.as_ref(), scene).await;
    let retired = prepare_scene_edit(
        f.session.as_ref(),
        f.target(scene),
        SceneEditRequest::SetCameraController {
            component: old_controller,
            config: CameraControllerKind::Orbit.default_config(),
        },
        "Retired controller",
        &mut f.ids,
        OperationContext::default(),
    )
    .await;
    assert!(retired.is_err());
    assert_eq!(published(f.session.as_ref()), before);
    assert_eq!(author(f.session.as_ref(), scene).await, accepted);
    camera_edit_once(
        &mut f,
        scene,
        SceneEditRequest::RemoveCameraController {
            component: controllers[1],
        },
    )
    .await;
    let removed_controller = camera_document(f.session.as_ref(), scene).await;
    assert!(removed_controller.components.contains_key(&cameras[1]));
    assert!(!removed_controller.components.contains_key(&controllers[1]));
    assert_eq!(
        removed_controller.transform(entities[1]),
        replaced.transform(entities[1])
    );
    execute(f.session.as_ref(), ProjectCommand::Undo).await;
    assert_eq!(camera_document(f.session.as_ref(), scene).await, replaced);
    camera_edit_once(
        &mut f,
        scene,
        SceneEditRequest::RemoveComponent {
            component: cameras[0],
        },
    )
    .await;
    let cascade = camera_document(f.session.as_ref(), scene).await;
    assert_eq!(cascade.main_camera, None);
    assert!(!cascade.components.contains_key(&cameras[0]));
    assert!(!cascade.components.contains_key(&controllers[0]));
    assert_eq!(cascade.entities[&entities[0]].components.len(), 1);
    assert_eq!(
        cascade.transform(entities[0]),
        replaced.transform(entities[0])
    );
    assert_eq!(
        cascade.components[&controllers[2]], replaced.components[&controllers[2]],
        "another entity's controller is untouched"
    );
    execute(f.session.as_ref(), ProjectCommand::Undo).await;
    assert_eq!(camera_document(f.session.as_ref(), scene).await, replaced);
    execute(f.session.as_ref(), ProjectCommand::Redo).await;
    assert_eq!(camera_document(f.session.as_ref(), scene).await, cascade);
    execute(f.session.as_ref(), ProjectCommand::Undo).await;
    f.apply(
        scene,
        SceneEditRequest::Save {
            message: "Browser controlled cameras saved".into(),
        },
    )
    .await;
    let saved = author(f.session.as_ref(), scene).await;
    assert!(!saved.document.dirty);
    assert!(saved.saved_revision.is_some());
    let storage = WebHybridStorage::open(&format!("cell-baseline-1-project-{project}"))
        .await
        .unwrap();
    let head_bytes = storage
        .read_async(
            &"project://.cell/HEAD.json".parse().unwrap(),
            &OperationContext::default(),
        )
        .await
        .unwrap();
    let head: serde_json::Value = serde_json::from_slice(&head_bytes).unwrap();
    assert_eq!(head["format_generation"], "cell-baseline-1");
    assert_eq!(head["schema_version"], 1);
    assert_eq!(
        head["generation"].as_u64(),
        Some(f.session.revision().unwrap().value())
    );
    let opfs_saved = storage
        .read_async(
            &"project://Content/Cameras.scene".parse().unwrap(),
            &OperationContext::default(),
        )
        .await
        .unwrap();
    assert_eq!(
        opfs_saved.as_slice(),
        saved.document.bytes.as_ref().as_slice()
    );
    // Rejected file imports go through the formal command preparation boundary, not a decoder-only fixture.
    for old in [true, false] {
        let mut legacy: serde_json::Value = serde_json::from_slice(&saved.document.bytes).unwrap();
        if old {
            legacy.as_object_mut().unwrap().remove("format_generation");
        } else {
            legacy["schema_version"] = 99.into();
        }
        let before = published(f.session.as_ref());
        let rejected = cell_project::ProjectSessionCommandPort::prepare_command(
            f.session.as_ref(),
            ProjectCommand::ImportFiles {
                destination: ProjectEntryRef::Project { id: project },
                files: vec![cell_project::ProjectImportFile {
                    name: "Unsupported.scene".into(),
                    bytes: serde_json::to_vec(&legacy).unwrap(),
                }],
            },
            "Reject old Scene header".into(),
            f.session.revision().unwrap(),
        )
        .await;
        assert!(
            rejected.is_err(),
            "unknown or retired headers cannot be imported under current author identity"
        );
        assert_eq!(published(f.session.as_ref()), before);
        assert_eq!(author(f.session.as_ref(), scene).await, saved);
        assert_eq!(
            storage
                .read_async(
                    &"project://.cell/HEAD.json".parse().unwrap(),
                    &OperationContext::default()
                )
                .await
                .unwrap(),
            head_bytes
        );
    }
    drop(storage);
    drop(f.session);
    drop(f.registry);
    let registry = WebProjectSessionRegistry::open().await.unwrap();
    let reopened = registry
        .open_project(project, ProjectAccessMode::ReadOnly)
        .await
        .unwrap();
    register_adapters(reopened.as_ref());
    assert_eq!(
        reopened.storage_tier().unwrap(),
        WebStorageTier::IndexedDbWithOpfsContent
    );
    let before = published(reopened.as_ref());
    let reopened_author = author(reopened.as_ref(), scene).await;
    assert_eq!(reopened_author.document.bytes, saved.document.bytes);
    assert_eq!(reopened_author.saved_revision, saved.saved_revision);
    assert_eq!(camera_document(reopened.as_ref(), scene).await, replaced);
    let snapshot = snapshot(reopened.as_ref(), scene, None).await;
    assert_eq!(snapshot.projection.cameras.len(), 3);
    assert_eq!(snapshot.scene.main_camera, Some(cameras[0]));
    let denied = prepare_scene_edit(
        reopened.as_ref(),
        SceneEditTarget {
            project,
            scene,
            expected_project_revision: reopened.revision().unwrap(),
        },
        SceneEditRequest::RemoveComponent {
            component: cameras[0],
        },
        "Read-only cascade",
        &mut f.ids,
        OperationContext::default(),
    )
    .await
    .err()
    .unwrap();
    assert_eq!(denied.code(), ProjectSessionErrorCode::ReadOnly);
    assert_eq!(published(reopened.as_ref()), before);
    assert_eq!(author(reopened.as_ref(), scene).await, reopened_author);
}
