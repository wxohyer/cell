#![cfg(not(target_arch = "wasm32"))]
#[path = "support/current_project.rs"]
mod current_project;
use cell_3d::{
    camera_controller::{CameraControllerConfig, CameraControllerKind},
    document::{PrefabDocument, SceneCamera, SceneDocument, SceneTransform},
};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{
    DesktopProjectSession, ProjectAccessMode, ProjectAuthorDocumentRequest, ProjectCommand,
    ProjectCommandResult, ProjectCommandStatus, ProjectEntryRef, ProjectSessionCommandPort,
    ProjectSessionQueryPort,
};
use cell_storage::{DesktopFsStorage, OperationContext, StorageScheme};
use db::{AssetId, AssetKind, AssetPath, ProjectManifest, ProjectWorkspace, ResourceRepository};
use scene_editor::{
    PrefabProjectAdapter, SceneEditRequest, SceneEditTarget, SceneProjectAdapter,
    created_scene_entity, prepare_scene_edit,
};
use std::sync::Arc;
struct Fixture {
    _temp: tempfile::TempDir,
    root: std::path::PathBuf,
    session: DesktopProjectSession,
    scene: AssetId,
    prefab: AssetId,
    ids: SequenceIdGenerator,
}
fn register(session: &DesktopProjectSession) {
    session
        .register_domain_adapter(Arc::new(SceneProjectAdapter::new()))
        .unwrap();
    session
        .register_domain_adapter(Arc::new(PrefabProjectAdapter::new()))
        .unwrap();
}
fn execute(session: &DesktopProjectSession, command: ProjectCommand) -> ProjectCommandResult {
    let r = session
        .execute_command(command, "Camera regression")
        .unwrap();
    assert_eq!(r.status, ProjectCommandStatus::Applied, "{r:?}");
    r
}
impl Fixture {
    async fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("ControlledCamera.cell");
        let project = SequenceIdGenerator::new(85_120_000).generate();
        let workspace =
            ProjectWorkspace::create(&root, ProjectManifest::new(project, "Camera")).unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(
                StorageScheme::Project,
                workspace.layout().resource_storage_root(),
            )
            .build()
            .unwrap();
        let repository =
            ResourceRepository::create(storage, SequenceIdGenerator::new(85_120_000), "Camera")
                .await
                .unwrap();
        let catalog = repository.catalog().clone();
        drop(repository);
        current_project::initialize_current(&root, catalog).await;
        let session = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        register(&session);
        for (name, kind) in [
            ("Camera.scene", AssetKind::Scene),
            ("Camera.prefab", AssetKind::Prefab),
        ] {
            execute(
                &session,
                ProjectCommand::CreateAsset {
                    parent: ProjectEntryRef::Project { id: project },
                    name: name.into(),
                    kind,
                },
            );
        }
        let catalog = session.current_catalog();
        Self {
            _temp: temp,
            root,
            scene: catalog
                .asset_by_path(&AssetPath::new("Camera.scene").unwrap())
                .unwrap()
                .id,
            prefab: catalog
                .asset_by_path(&AssetPath::new("Camera.prefab").unwrap())
                .unwrap()
                .id,
            session,
            ids: SequenceIdGenerator::new(85_140_000),
        }
    }
    fn target(&self, asset: AssetId) -> SceneEditTarget {
        SceneEditTarget {
            project: self.session.manifest().project_id,
            scene: asset,
            expected_project_revision: self.session.revision(),
        }
    }
    async fn body(&self, asset: AssetId) -> Vec<u8> {
        self.session
            .read_author_document(
                ProjectAuthorDocumentRequest {
                    project: self.session.manifest().project_id,
                    asset,
                    expected_project_revision: self.session.revision(),
                    max_bytes: 1024 * 1024,
                },
                OperationContext::default(),
            )
            .await
            .unwrap()
            .document
            .bytes
            .to_vec()
            .to_vec()
    }
    async fn document(&self, asset: AssetId) -> SceneDocument {
        let bytes = self.body(asset).await;
        if asset == self.prefab {
            serde_json::from_slice::<PrefabDocument>(&bytes)
                .unwrap()
                .scene
        } else {
            serde_json::from_slice(&bytes).unwrap()
        }
    }
    async fn apply(&mut self, asset: AssetId, request: SceneEditRequest) -> ProjectCommandResult {
        let before = (
            self.session.revision(),
            self.session.history_state(),
            self.body(asset).await,
        );
        let prepared = prepare_scene_edit(
            &self.session,
            self.target(asset),
            request,
            "Controlled camera",
            &mut self.ids,
            OperationContext::default(),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(
            (
                self.session.revision(),
                self.session.history_state(),
                self.body(asset).await
            ),
            before,
            "prepare must not change authority"
        );
        let r = self.session.apply_prepared(prepared).await.unwrap();
        assert_eq!(r.status, ProjectCommandStatus::Applied, "{r:?}");
        assert_eq!(self.session.revision().value(), before.0.value() + 1);
        assert_eq!(
            self.session.history_state().undo_len,
            before.1.undo_len + 1,
            "complete preset is one history step"
        );
        r
    }
}
#[test]
fn three_controlled_camera_presets_create_one_transaction_duplicate_undo_and_save_reopen() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        for asset in [f.scene, f.prefab] {
            for kind in CameraControllerKind::ALL {
                let before = f.document(asset).await;
                let config = kind.default_config();
                let camera = SceneCamera::perspective_default();
                let transform = SceneTransform {
                    translation: [2., 3., 5.],
                    ..Default::default()
                };
                let result = f
                    .apply(
                        asset,
                        SceneEditRequest::CreateControlledCamera {
                            parent: if asset == f.prefab {
                                before.roots.first().copied()
                            } else {
                                None
                            },
                            name: format!("{kind:?} Camera"),
                            camera: camera.clone(),
                            controller: config.clone(),
                            transform,
                        },
                    )
                    .await;
                let entity = created_scene_entity(&result, asset).unwrap();
                let scene = f.document(asset).await;
                let added: Vec<_> = result
                    .diff
                    .changes
                    .iter()
                    .filter_map(|change| match change {
                        cell_project::ProjectChange::Semantic {
                            asset: owner, diff, ..
                        } if *owner == asset => Some(&diff.changes),
                        _ => None,
                    })
                    .flatten()
                    .filter_map(|change| match change {
                        cell_semantics::SemanticChange::NodeAdded { node } => Some(&node.reference),
                        _ => None,
                    })
                    .collect();
                assert_eq!(
                    added.len(),
                    4,
                    "Diff includes the Entity and every authored component"
                );
                for id in &scene.entities[&entity].components {
                    let reference = if asset == f.prefab {
                        scene_editor::prefab_component_ref(asset, entity, *id)
                    } else {
                        scene_editor::component_ref(asset, entity, *id)
                    };
                    assert!(
                        added.contains(&&reference),
                        "complete component identity is in Diff"
                    );
                }
                assert_eq!(
                    f.session.current_catalog().assets.len(),
                    2,
                    "preset creation allocates no hidden resources"
                );
                assert!(
                    cell_project::ProjectDomainAdapter::referenced_assets(
                        &SceneProjectAdapter::new(),
                        &serde_json::to_vec(&scene).unwrap()
                    )
                    .unwrap()
                    .is_empty(),
                    "Camera controls carry no external asset dependencies"
                );
                assert_eq!(scene.entities.len(), before.entities.len() + 1);
                assert_eq!(scene.entities[&entity].components.len(), 3);
                assert_eq!(scene.transform(entity), Some(&transform));
                assert_eq!(scene.main_camera, before.main_camera);
                let controllers: Vec<_> = scene.entities[&entity]
                    .components
                    .iter()
                    .filter_map(|id| {
                        CameraControllerConfig::from_component(&scene.components[id].kind)
                            .map(|v| (*id, v))
                    })
                    .collect();
                assert_eq!(controllers.len(), 1);
                assert_eq!(controllers[0].1, config);
                assert_eq!(
                    scene.entities[&entity]
                        .components
                        .iter()
                        .filter(|id| SceneCamera::from_component(&scene.components[id].kind)
                            == Some(camera.clone()))
                        .count(),
                    1
                );
                execute(&f.session, ProjectCommand::Undo);
                assert_eq!(f.document(asset).await, before);
                execute(&f.session, ProjectCommand::Redo);
                assert_eq!(f.document(asset).await, scene);
                let duplicate = f
                    .apply(asset, SceneEditRequest::CloneEntity { entity })
                    .await;
                let copied = created_scene_entity(&duplicate, asset).unwrap();
                let cloned = f.document(asset).await;
                assert_eq!(cloned.transform(copied), Some(&transform));
                assert!(
                    cloned.entities[&copied]
                        .components
                        .iter()
                        .all(|id| !scene.components.contains_key(id))
                );
                let copied_controller = cloned.entities[&copied]
                    .components
                    .iter()
                    .find_map(|id| {
                        CameraControllerConfig::from_component(&cloned.components[id].kind)
                    })
                    .unwrap();
                assert_eq!(copied_controller, config);
                assert_eq!(cloned.main_camera, scene.main_camera);
            }
        }
        let expected_scene = f.document(f.scene).await;
        let expected_prefab = f.document(f.prefab).await;
        execute(&f.session, ProjectCommand::SaveAll);
        let root = f.root.clone();
        let scene = f.scene;
        let prefab = f.prefab;
        drop(f.session);
        let reopened = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        register(&reopened);
        for (asset, expected) in [(scene, expected_scene), (prefab, expected_prefab)] {
            let body = reopened
                .read_author_document(
                    ProjectAuthorDocumentRequest {
                        project: reopened.manifest().project_id,
                        asset,
                        expected_project_revision: reopened.revision(),
                        max_bytes: 1024 * 1024,
                    },
                    OperationContext::default(),
                )
                .await
                .unwrap()
                .document
                .bytes;
            let actual = if asset == prefab {
                serde_json::from_slice::<PrefabDocument>(&body)
                    .unwrap()
                    .scene
            } else {
                serde_json::from_slice(&body).unwrap()
            };
            assert_eq!(actual, expected);
        }
    });
}
#[test]
fn invalid_controller_or_stale_prepared_preset_never_partially_creates_author_objects() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let before = f.document(f.scene).await;
        let rev = f.session.revision();
        let history = f.session.history_state();
        let mut invalid = CameraControllerKind::Orbit.default_config();
        if let CameraControllerConfig::Orbit(v) = &mut invalid {
            v.focus_distance = -1.;
        }
        let request = SceneEditRequest::CreateControlledCamera {
            parent: None,
            name: "Invalid".into(),
            camera: SceneCamera::perspective_default(),
            controller: invalid,
            transform: SceneTransform::default(),
        };
        assert!(
            prepare_scene_edit(
                &f.session,
                f.target(f.scene),
                request,
                "invalid",
                &mut f.ids,
                OperationContext::default()
            )
            .await
            .is_err()
        );
        assert_eq!(f.document(f.scene).await, before);
        assert_eq!(f.session.revision(), rev);
        assert_eq!(f.session.history_state(), history);
        let request = SceneEditRequest::CreateControlledCamera {
            parent: None,
            name: "Deferred".into(),
            camera: SceneCamera::perspective_default(),
            controller: CameraControllerKind::Fly.default_config(),
            transform: SceneTransform::default(),
        };
        let prepared = prepare_scene_edit(
            &f.session,
            f.target(f.scene),
            request,
            "deferred",
            &mut f.ids,
            OperationContext::default(),
        )
        .await
        .unwrap()
        .unwrap();
        f.apply(
            f.scene,
            SceneEditRequest::CreateEntity {
                parent: None,
                name: "Other author".into(),
            },
        )
        .await;
        let stable = f.document(f.scene).await;
        let stable_history = f.session.history_state();
        assert_ne!(
            f.session.apply_prepared(prepared).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(f.document(f.scene).await, stable);
        assert_eq!(f.session.history_state(), stable_history);
    });
}
