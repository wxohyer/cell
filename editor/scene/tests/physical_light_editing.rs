#![cfg(not(target_arch = "wasm32"))]

use std::{collections::BTreeMap, sync::Arc};

use cell_3d::{
    asset::AssetDocument,
    document::{
        PrefabDocument, SceneCamera, SceneComponentId, SceneComponentKind, SceneDocument,
        SceneEntityId, SceneTransform,
    },
    light::{AreaLight, PunctualLight},
};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{
    DesktopProjectSession, ProjectAccessMode, ProjectAuthorDocument, ProjectAuthorDocumentRequest,
    ProjectChange, ProjectCommand, ProjectCommandResult, ProjectCommandStatus,
    ProjectDomainAdapter, ProjectEntryRef, ProjectErrorCode, ProjectHistoryState,
    ProjectPreparedCommand, ProjectResourceBlobRequest, ProjectRevision, ProjectSessionAdapterPort,
    ProjectSessionCommandPort, ProjectSessionErrorCode as Code, ProjectSessionPortError,
    ProjectSessionQueryPort, ProjectWorkingCopy,
};
use cell_semantics::{
    SemanticActionRequest, SemanticChange, SemanticName, SemanticRef, SemanticValue,
};
use cell_storage::{DesktopFsStorage, OperationContext, StorageScheme};
use db::{
    AssetId, AssetKind, AssetPath, AssetRevisionId, ProjectManifest, ProjectWorkspace,
    ResourceCatalog, ResourceRepository,
};
use scene_editor::{
    ImportRecordAdapter, PrefabProjectAdapter, SceneEditRequest, SceneEditTarget,
    SceneProjectAdapter, ThreeDResourceAdapter, component_ref, created_scene_entity, entity_ref,
    import_self_contained_glb, prefab_entity_ref, prepare_scene_edit,
};
use serde_json::json;

struct Fixture {
    _temporary: tempfile::TempDir,
    session: DesktopProjectSession,
    scene: AssetId,
    prefab: AssetId,
    ids: SequenceIdGenerator,
}

#[derive(Debug, PartialEq)]
struct State {
    revision: ProjectRevision,
    history: ProjectHistoryState,
    catalog: ResourceCatalog,
    scene: Option<ProjectWorkingCopy>,
    prefab: Option<ProjectWorkingCopy>,
    head: Vec<u8>,
}

impl Fixture {
    async fn new() -> Self {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("PhysicalLights.cell");
        let project = SequenceIdGenerator::default().generate();
        let workspace =
            ProjectWorkspace::create(&root, ProjectManifest::new(project, "Physical lights"))
                .unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(
                StorageScheme::Project,
                workspace.layout().resource_storage_root(),
            )
            .build()
            .unwrap();
        let repository =
            ResourceRepository::create(storage, SequenceIdGenerator::default(), "Physical lights")
                .await
                .unwrap();
        assert_eq!(repository.catalog().project_id, project);
        drop(repository);
        let session = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        register(&session);
        for (name, kind) in [
            ("Main.scene", AssetKind::Scene),
            ("Unit.prefab", AssetKind::Prefab),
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
        let fixture = Self {
            _temporary: temporary,
            scene: catalog
                .asset_by_path(&AssetPath::new("Main.scene").unwrap())
                .unwrap()
                .id,
            prefab: catalog
                .asset_by_path(&AssetPath::new("Unit.prefab").unwrap())
                .unwrap()
                .id,
            session,
            ids: SequenceIdGenerator::new(78_000_000),
        };
        assert_eq!(
            fixture.document().await.schema_version,
            1,
            "runtime adapter registration is not implicit migration"
        );
        assert_eq!(fixture.prefab_document().await.schema_version, 1);
        fixture
    }

    fn state(&self) -> State {
        State {
            revision: self.session.revision(),
            history: self.session.history_state(),
            catalog: self.session.current_catalog(),
            scene: self.session.working_copy(self.scene),
            prefab: self.session.working_copy(self.prefab),
            head: std::fs::read(self.session.root().join(".cell/HEAD.json")).unwrap(),
        }
    }

    fn target(&self) -> SceneEditTarget {
        SceneEditTarget {
            project: self.session.manifest().project_id,
            scene: self.scene,
            expected_project_revision: self.session.revision(),
        }
    }

    async fn document(&self) -> SceneDocument {
        SceneProjectAdapter::new_runtime()
            .decode(&author(&self.session, self.scene).await.document.bytes)
            .unwrap()
    }

    async fn prefab_document(&self) -> PrefabDocument {
        PrefabProjectAdapter::new_runtime()
            .decode(&author(&self.session, self.prefab).await.document.bytes)
            .unwrap()
    }

    fn migrate(&self, extra: &[AssetId]) {
        let mut assets = vec![self.scene, self.prefab];
        assets.extend_from_slice(extra);
        execute(&self.session, ProjectCommand::MigrateDomains { assets });
        let head: serde_json::Value = serde_json::from_slice(&self.state().head).unwrap();
        assert_eq!(
            head["schema_version"], 6,
            "Scene runtime formats require the epoch-6 barrier"
        );
    }

    async fn prepare(
        &mut self,
        request: SceneEditRequest,
    ) -> Result<Option<ProjectPreparedCommand>, ProjectSessionPortError> {
        let before = self.state();
        let result = prepare_scene_edit(
            &self.session,
            self.target(),
            request,
            "Physical light editing",
            &mut self.ids,
            OperationContext::default(),
        )
        .await;
        assert_eq!(
            self.state(),
            before,
            "prepare, no-op, rejection and discarded plans do not change author state"
        );
        result
    }

    async fn apply(&mut self, request: SceneEditRequest) -> ProjectCommandResult {
        let prepared = self
            .prepare(request)
            .await
            .unwrap()
            .expect("expected a change");
        let result = self.session.apply_prepared(prepared).await.unwrap();
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        result
    }

    async fn create_light(&mut self, light: PunctualLight) -> (SceneEntityId, SceneComponentId) {
        let result = self
            .apply(SceneEditRequest::CreateLight {
                parent: None,
                name: "Key light".into(),
                light,
            })
            .await;
        let entity = created_scene_entity(&result, self.scene).unwrap();
        let document = self.document().await;
        let component = document
            .components
            .values()
            .find(|c| {
                c.entity == entity && matches!(c.kind, SceneComponentKind::PunctualLight { .. })
            })
            .unwrap()
            .id;
        (entity, component)
    }

    async fn raw_action(
        &mut self,
        target: SemanticRef,
        operation: &str,
        arguments: BTreeMap<SemanticName, SemanticValue>,
    ) -> ProjectCommandResult {
        let revision = author(&self.session, self.scene).await.document.revision;
        execute(
            &self.session,
            ProjectCommand::ApplySemanticAction {
                asset: self.scene,
                request: SemanticActionRequest {
                    request_id: self.ids.generate(),
                    target,
                    operation: operation.parse().unwrap(),
                    arguments,
                    expected_revision: Some(revision),
                    dry_run: false,
                },
            },
        )
    }

    async fn reopen(self, access: ProjectAccessMode) -> Self {
        let Self {
            _temporary,
            session,
            scene,
            prefab,
            ids,
        } = self;
        let root = session.root().to_owned();
        drop(session);
        let session = DesktopProjectSession::open(&root, access).await.unwrap();
        register(&session);
        Self {
            _temporary,
            session,
            scene,
            prefab,
            ids,
        }
    }
}

fn register(session: &DesktopProjectSession) {
    session
        .register_domain_adapter(Arc::new(SceneProjectAdapter::new_runtime()))
        .unwrap();
    session
        .register_domain_adapter(Arc::new(PrefabProjectAdapter::new_runtime()))
        .unwrap();
    session
        .register_domain_adapter(Arc::new(ThreeDResourceAdapter::new()))
        .unwrap();
    session
        .register_domain_adapter(Arc::new(ImportRecordAdapter::new()))
        .unwrap();
}

fn execute(session: &DesktopProjectSession, command: ProjectCommand) -> ProjectCommandResult {
    let result = session
        .execute_command(command, "Physical lights regression")
        .unwrap();
    assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
    result
}

async fn author(session: &DesktopProjectSession, asset: AssetId) -> ProjectAuthorDocument {
    session
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project: session.manifest().project_id,
                asset,
                expected_project_revision: session.revision(),
                max_bytes: 1024 * 1024,
            },
            OperationContext::default(),
        )
        .await
        .unwrap()
}

fn point() -> PunctualLight {
    PunctualLight::Point {
        color_linear: [0.125, 0.5, 1.0],
        intensity_candela: 80.0,
        range_meters: Some(12.0),
    }
}

fn directional() -> PunctualLight {
    PunctualLight::Directional {
        color_linear: [1.0, 0.5, 0.125],
        illuminance_lux: 12_000.0,
    }
}

fn name(value: &str) -> SemanticName {
    SemanticName::new(value).unwrap()
}

fn semantic_changes(result: &ProjectCommandResult, scene: AssetId) -> Vec<SemanticChange> {
    result
        .diff
        .changes
        .iter()
        .filter_map(|change| match change {
            ProjectChange::Semantic { asset, diff, .. } if *asset == scene => {
                Some(diff.changes.clone())
            }
            _ => None,
        })
        .flatten()
        .collect()
}

#[test]
fn current_scene_lights_camera_and_main_identity_are_atomic_and_reopen() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.session
            .configure_domain_adapter(Arc::new(SceneProjectAdapter::light_camera_authoring()))
            .unwrap();
        f.session
            .configure_domain_adapter(Arc::new(PrefabProjectAdapter::light_camera_authoring()))
            .unwrap();
        execute(
            &f.session,
            ProjectCommand::MigrateDomains {
                assets: vec![f.scene, f.prefab],
            },
        );
        let head: serde_json::Value = serde_json::from_slice(&f.state().head).unwrap();
        assert_eq!(head["schema_version"], 15);
        let project = f.session.manifest().project_id;
        execute(
            &f.session,
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project { id: project },
                name: "Lighting.scene".into(),
                kind: AssetKind::Scene,
            },
        );
        f.scene = f
            .session
            .current_catalog()
            .asset_by_path(&AssetPath::new("Lighting.scene").unwrap())
            .unwrap()
            .id;
        assert_eq!(f.document().await.schema_version, 8);
        let before = f.state();

        let point_result = f
            .apply(SceneEditRequest::CreateLightAt {
                parent: None,
                name: "Point".into(),
                light: point(),
                transform: SceneTransform {
                    translation: [1.0, 2.0, 3.0],
                    ..SceneTransform::default()
                },
            })
            .await;
        let point_entity = created_scene_entity(&point_result, f.scene).unwrap();
        let document = f.document().await;
        assert_eq!(
            document.transform(point_entity).unwrap().translation,
            [1.0, 2.0, 3.0]
        );
        let point_id = document.entities[&point_entity].components[1];
        assert!(
            document.entities[&point_entity]
                .components
                .iter()
                .any(|id| matches!(
                    document.components[id].kind,
                    SceneComponentKind::PointLight(_)
                ))
        );
        assert!(
            f.prepare(SceneEditRequest::SetLight {
                component: point_id,
                light: point(),
            })
            .await
            .unwrap()
            .is_none(),
            "setting identical typed light parameters is a no-op"
        );
        assert!(
            f.prepare(SceneEditRequest::SetLight {
                component: point_id,
                light: directional(),
            })
            .await
            .is_err(),
            "a different light type cannot silently replace the component"
        );
        assert_eq!(
            f.session.history_state().undo_len,
            before.history.undo_len + 1
        );
        execute(&f.session, ProjectCommand::Undo);
        assert_eq!(f.document().await.entities.len(), 0);
        execute(&f.session, ProjectCommand::Redo);
        assert_eq!(f.document().await, document);

        for (label, light) in [
            ("Sun", directional()),
            (
                "Spot",
                PunctualLight::Spot {
                    color_linear: [1.0; 3],
                    intensity_candela: 1000.0,
                    range_meters: Some(20.0),
                    inner_cone_angle_rad: std::f64::consts::FRAC_PI_4 / 3.0,
                    outer_cone_angle_rad: std::f64::consts::FRAC_PI_2,
                },
            ),
        ] {
            let result = f
                .apply(SceneEditRequest::CreateLightAt {
                    parent: None,
                    name: label.into(),
                    light,
                    transform: SceneTransform::default(),
                })
                .await;
            let entity = created_scene_entity(&result, f.scene).unwrap();
            let document = f.document().await;
            let component = &document.components[&document.entities[&entity].components[1]].kind;
            assert!(matches!(
                (label, component),
                ("Sun", SceneComponentKind::DirectionalLight(_))
                    | ("Spot", SceneComponentKind::SpotLight(_))
            ));
        }

        let area_light = AreaLight {
            color_linear: [0.8, 0.9, 1.0],
            luminous_flux_lm: 500.0,
            width_meters: 2.0,
            height_meters: 1.0,
        };
        let area = f
            .apply(SceneEditRequest::CreateAreaLight {
                parent: None,
                name: "Area".into(),
                light: area_light.clone(),
                transform: SceneTransform::default(),
            })
            .await;
        let area_entity = created_scene_entity(&area, f.scene).unwrap();
        let area_id = f.document().await.entities[&area_entity].components[1];
        f.apply(SceneEditRequest::SetAreaLight {
            component: area_id,
            light: AreaLight {
                width_meters: 3.0,
                ..area_light
            },
        })
        .await;

        let camera = f
            .apply(SceneEditRequest::CreateCamera {
                parent: None,
                name: "Camera".into(),
                camera: SceneCamera::perspective_default(),
                transform: SceneTransform {
                    translation: [0.0, 2.0, 5.0],
                    ..SceneTransform::default()
                },
            })
            .await;
        let camera_entity = created_scene_entity(&camera, f.scene).unwrap();
        let camera_id = f.document().await.entities[&camera_entity].components[1];
        f.apply(SceneEditRequest::SetMainCamera {
            camera: Some(camera_id),
        })
        .await;
        f.apply(SceneEditRequest::SetCamera {
            component: camera_id,
            camera: SceneCamera {
                projection: cell_3d::document::CameraProjection::Orthographic,
                orthographic_height: 25.0,
                near: 0.2,
                far: 200.0,
                ..SceneCamera::perspective_default()
            },
        })
        .await;
        assert_eq!(f.document().await.main_camera, Some(camera_id));
        assert!(matches!(
            f.document().await.components[&camera_id].kind,
            SceneComponentKind::Camera {
                projection: cell_3d::document::CameraProjection::Orthographic,
                orthographic_height: 25.0,
                near: 0.2,
                far: 200.0,
                ..
            }
        ));
        let foreign_camera = f.ids.generate();
        assert!(
            f.prepare(SceneEditRequest::SetMainCamera {
                camera: Some(foreign_camera),
            })
            .await
            .is_err(),
            "a missing Camera component ID cannot become main"
        );
        assert!(
            f.prepare(SceneEditRequest::SetCamera {
                component: camera_id,
                camera: SceneCamera {
                    near: 10.0,
                    far: 1.0,
                    ..SceneCamera::perspective_default()
                },
            })
            .await
            .is_err()
        );
        assert_eq!(f.document().await.main_camera, Some(camera_id));

        let before_delete = f.document().await;
        let deletion = f
            .apply(SceneEditRequest::DeleteEntity {
                entity: camera_entity,
            })
            .await;
        assert_eq!(f.document().await.main_camera, None);
        assert!(
            semantic_changes(&deletion, f.scene)
                .iter()
                .any(|change| matches!(change,
                    SemanticChange::PropertyChanged { target, property, before, after }
                        if target.kind.as_str() == "scene.document"
                        && property.as_str() == "scene.main_camera"
                        && *before == Some(SemanticValue::Text(camera_id.to_string()))
                        && *after == Some(SemanticValue::Null)
                )),
            "delete must report the cleared main-camera reference"
        );
        execute(&f.session, ProjectCommand::Undo);
        assert_eq!(f.document().await, before_delete);
        execute(&f.session, ProjectCommand::Redo);
        assert_eq!(f.document().await.main_camera, None);
        execute(&f.session, ProjectCommand::Undo);
        assert_eq!(f.document().await, before_delete);

        f.apply(SceneEditRequest::Save {
            message: "Save lights and Camera".into(),
        })
        .await;
        let saved = author(&f.session, f.scene).await.document.bytes;
        f = f.reopen(ProjectAccessMode::ReadOnly).await;
        assert_eq!(author(&f.session, f.scene).await.document.bytes, saved);
        assert_eq!(f.document().await.main_camera, Some(camera_id));
        assert!(matches!(
            f.document().await.components[&area_id].kind,
            SceneComponentKind::AreaLight(_)
        ));
        assert!(
            f.prepare(SceneEditRequest::CreateCamera {
                parent: None,
                name: "Denied".into(),
                camera: SceneCamera::perspective_default(),
                transform: SceneTransform::default(),
            })
            .await
            .is_err(),
            "read-only session cannot create a Camera"
        );
    });
}

#[test]
fn current_prefab_camera_uses_one_child_creation_and_cannot_own_scene_main_camera() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.session
            .configure_domain_adapter(Arc::new(SceneProjectAdapter::light_camera_authoring()))
            .unwrap();
        f.session
            .configure_domain_adapter(Arc::new(PrefabProjectAdapter::light_camera_authoring()))
            .unwrap();
        execute(
            &f.session,
            ProjectCommand::MigrateDomains {
                assets: vec![f.scene, f.prefab],
            },
        );
        let project = f.session.manifest().project_id;
        execute(
            &f.session,
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project { id: project },
                name: "Rig.prefab".into(),
                kind: AssetKind::Prefab,
            },
        );
        f.prefab = f
            .session
            .current_catalog()
            .asset_by_path(&AssetPath::new("Rig.prefab").unwrap())
            .unwrap()
            .id;
        let definition = f.prefab_document().await;
        assert_eq!(definition.schema_version, 8);
        let before = f.state();
        let document = author(&f.session, f.prefab).await;
        let child_camera = SemanticActionRequest {
            request_id: f.ids.generate(),
            target: prefab_entity_ref(f.prefab, definition.root),
            operation: "prefab.camera_create".parse().unwrap(),
            arguments: BTreeMap::from([
                (name("prefab.name"), SemanticValue::Text("Lens".into())),
                (
                    name("prefab.camera"),
                    SemanticValue::Text(
                        serde_json::to_string(&SceneCamera::perspective_default()).unwrap(),
                    ),
                ),
                (
                    name("prefab.initial_transform"),
                    SemanticValue::Text(serde_json::to_string(&SceneTransform::default()).unwrap()),
                ),
            ]),
            expected_revision: Some(document.document.revision),
            dry_run: false,
        };
        let created = execute(
            &f.session,
            ProjectCommand::ApplySemanticAction {
                asset: f.prefab,
                request: child_camera,
            },
        );
        assert_eq!(f.session.revision(), before.revision.next().unwrap());
        let after = f.prefab_document().await;
        assert_eq!(after.scene.roots, vec![after.root]);
        assert_eq!(after.scene.entities[&after.root].children.len(), 1);
        assert_eq!(after.scene.main_camera, None);
        assert!(!semantic_changes(&created, f.prefab).is_empty());

        let snapshot = PrefabProjectAdapter::light_camera_authoring()
            .query_snapshot(
                f.prefab,
                &author(&f.session, f.prefab).await.document.bytes,
                author(&f.session, f.prefab).await.document.revision,
            )
            .unwrap();
        let root = snapshot
            .nodes
            .iter()
            .find(|node| node.reference.kind.as_str() == "prefab.document")
            .unwrap()
            .reference
            .clone();
        let main_camera = after.scene.entities[&after.root].children[0];
        let camera_component = after.scene.entities[&main_camera].components[1];
        let before_rejected = f.state();
        for (op, args) in [
            (
                "prefab.camera_main_set",
                BTreeMap::from([(
                    name("prefab.main_camera"),
                    SemanticValue::Text(camera_component.to_string()),
                )]),
            ),
            (
                "prefab.camera_create",
                BTreeMap::from([
                    (
                        name("prefab.name"),
                        SemanticValue::Text("Second root".into()),
                    ),
                    (
                        name("prefab.camera"),
                        SemanticValue::Text(
                            serde_json::to_string(&SceneCamera::perspective_default()).unwrap(),
                        ),
                    ),
                    (
                        name("prefab.initial_transform"),
                        SemanticValue::Text(
                            serde_json::to_string(&SceneTransform::default()).unwrap(),
                        ),
                    ),
                ]),
            ),
        ] {
            let request = SemanticActionRequest {
                request_id: f.ids.generate(),
                target: root.clone(),
                operation: op.parse().unwrap(),
                arguments: args,
                expected_revision: Some(author(&f.session, f.prefab).await.document.revision),
                dry_run: false,
            };
            let rejected = f.session.execute_command(
                ProjectCommand::ApplySemanticAction {
                    asset: f.prefab,
                    request,
                },
                "Prefab author boundary",
            );
            assert!(
                !matches!(rejected, Ok(result) if result.status == ProjectCommandStatus::Applied)
            );
            assert_eq!(
                f.state(),
                before_rejected,
                "invalid Prefab camera operation must not mutate history or Head"
            );
        }
    });
}

#[test]
fn explicit_runtime_migration_then_light_edits_are_single_history_steps_and_reopen() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let old_scene = f.document().await;
        let old_prefab = f.prefab_document().await;
        assert!(
            f.prepare(SceneEditRequest::CreateLight {
                parent: None,
                name: "Requires migration".into(),
                light: point(),
            })
            .await
            .is_err()
        );
        f.migrate(&[]);
        let mut expected_scene = old_scene;
        expected_scene.schema_version = 3;
        let mut expected_prefab = old_prefab;
        expected_prefab.schema_version = 3;
        expected_prefab.scene.schema_version = 3;
        assert_eq!(f.document().await, expected_scene);
        assert_eq!(f.prefab_document().await, expected_prefab);

        let before = f.state();
        let (entity, component) = f.create_light(point()).await;
        assert_eq!(f.session.revision(), before.revision.next().unwrap());
        assert_eq!(
            f.session.history_state().undo_len,
            before.history.undo_len + 1
        );
        let created = f.document().await;
        assert_eq!(created.entities.len(), expected_scene.entities.len() + 1);
        assert_eq!(
            created.components.len(),
            expected_scene.components.len() + 2
        );
        assert_eq!(created.components[&component].entity, entity);
        assert_eq!(
            created.components[&component].kind,
            SceneComponentKind::PunctualLight { light: point() }
        );
        execute(&f.session, ProjectCommand::Undo);
        assert_eq!(f.document().await, expected_scene);
        execute(&f.session, ProjectCommand::Redo);
        assert_eq!(
            f.document().await,
            created,
            "redo must restore the same entity and component IDs"
        );

        let before = f.state();
        f.apply(SceneEditRequest::SetLight {
            component,
            light: directional(),
        })
        .await;
        assert_eq!(f.session.revision(), before.revision.next().unwrap());
        assert_eq!(
            f.session.history_state().undo_len,
            before.history.undo_len + 1
        );
        let edited = f.document().await;
        assert_eq!(
            edited.components[&component].kind,
            SceneComponentKind::PunctualLight {
                light: directional()
            }
        );
        assert_eq!(edited.transform(entity), created.transform(entity));
        assert!(
            f.prepare(SceneEditRequest::SetLight {
                component,
                light: directional()
            })
            .await
            .unwrap()
            .is_none()
        );
        execute(&f.session, ProjectCommand::Undo);
        assert_eq!(f.document().await, created);
        execute(&f.session, ProjectCommand::Redo);
        assert_eq!(f.document().await, edited);
        f.apply(SceneEditRequest::Save {
            message: "Save physical light".into(),
        })
        .await;
        let saved = author(&f.session, f.scene).await;
        assert!(!saved.document.dirty);
        let mut f = f.reopen(ProjectAccessMode::ReadOnly).await;
        assert_eq!(
            author(&f.session, f.scene).await.document.bytes,
            saved.document.bytes
        );
        assert_eq!(f.document().await, edited);
        let before = f.state();
        for request in [
            SceneEditRequest::CreateLight {
                parent: None,
                name: "Forbidden".into(),
                light: point(),
            },
            SceneEditRequest::SetLight {
                component,
                light: point(),
            },
            SceneEditRequest::SetLight {
                component,
                light: directional(),
            },
        ] {
            let error = f
                .prepare(request)
                .await
                .err()
                .expect("readonly editing must be rejected, including equal values");
            assert_eq!(error.code(), Code::ReadOnly);
        }
        assert_eq!(f.state(), before);
    });
}

#[test]
fn discarded_and_stale_light_plans_preserve_the_latest_author_state() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.migrate(&[]);
        let (_, component) = f.create_light(point()).await;
        let before = f.state();
        for illuminance in [1.0, 5.0, 20.0, 200.0] {
            let draft = f
                .prepare(SceneEditRequest::SetLight {
                    component,
                    light: PunctualLight::Directional {
                        color_linear: [1.0; 3],
                        illuminance_lux: illuminance,
                    },
                })
                .await
                .unwrap()
                .unwrap();
            drop(draft);
        }
        assert_eq!(
            f.state(),
            before,
            "discarding candidates must not require an undo transaction"
        );
        let stale = f
            .prepare(SceneEditRequest::SetLight {
                component,
                light: directional(),
            })
            .await
            .unwrap()
            .unwrap();
        let accepted = PunctualLight::Point {
            color_linear: [0.0, 1.0, 0.0],
            intensity_candela: 25.0,
            range_meters: None,
        };
        f.apply(SceneEditRequest::SetLight {
            component,
            light: accepted.clone(),
        })
        .await;
        let current = f.state();
        let result = f.session.apply_prepared(stale).await.unwrap();
        assert_eq!(result.status, ProjectCommandStatus::Conflict);
        assert!(
            result
                .diagnostics
                .iter()
                .any(|d| d.code == ProjectErrorCode::RevisionConflict)
        );
        assert_eq!(f.state(), current);
        assert_eq!(
            f.document().await.components[&component].kind,
            SceneComponentKind::PunctualLight { light: accepted }
        );
        for request in [
            SceneEditRequest::SetLight {
                component,
                light: PunctualLight::Point {
                    color_linear: [1.0; 3],
                    intensity_candela: 5.0,
                    range_meters: Some(0.0),
                },
            },
            SceneEditRequest::SetLight {
                component: f.ids.generate(),
                light: point(),
            },
        ] {
            assert!(f.prepare(request).await.is_err());
        }
        assert_eq!(f.state(), current);
    });
}

#[test]
fn typed_editor_requests_and_direct_project_actions_have_equal_semantic_results() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.migrate(&[]);
        let (entity, component) = f.create_light(point()).await;
        let baseline = f.document().await;
        let changed = PunctualLight::Point {
            color_linear: [0.2, 0.4, 0.6],
            intensity_candela: 0.0,
            range_meters: None,
        };
        let typed = f
            .apply(SceneEditRequest::SetLight {
                component,
                light: changed,
            })
            .await;
        let expected = f.document().await;
        let changes = semantic_changes(&typed, f.scene);
        assert!(
            !changes.is_empty(),
            "the persisted light change must be present in the semantic diff"
        );
        execute(&f.session, ProjectCommand::Undo);
        assert_eq!(f.document().await, baseline);
        // This is the same public Project command an Agent or CLI can express, without widgets.
        let direct = f
            .raw_action(
                component_ref(f.scene, entity, component),
                "scene.light_set",
                BTreeMap::from([
                    (
                        name("scene.light_type"),
                        SemanticValue::Text("point".into()),
                    ),
                    (name("scene.color_r"), SemanticValue::Number(0.2)),
                    (name("scene.color_g"), SemanticValue::Number(0.4)),
                    (name("scene.color_b"), SemanticValue::Number(0.6)),
                    (name("scene.intensity"), SemanticValue::Number(0.0)),
                ]),
            )
            .await;
        assert_eq!(f.document().await, expected);
        assert_eq!(semantic_changes(&direct, f.scene), changes);
        execute(&f.session, ProjectCommand::Undo);
        assert_eq!(f.document().await, baseline);
        execute(&f.session, ProjectCommand::Redo);
        assert_eq!(f.document().await, expected);
    });
}

#[test]
fn legacy_light_units_change_only_through_the_explicit_conversion_command() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let result = f
            .apply(SceneEditRequest::CreateEntity {
                parent: None,
                name: "Legacy lamp".into(),
            })
            .await;
        let entity = created_scene_entity(&result, f.scene).unwrap();
        f.raw_action(
            entity_ref(f.scene, entity),
            "scene.component_add",
            BTreeMap::from([(
                name("scene.component_kind"),
                SemanticValue::Text("light".into()),
            )]),
        )
        .await;
        let component = f
            .document()
            .await
            .components
            .values()
            .find(|c| c.entity == entity && matches!(c.kind, SceneComponentKind::Light { .. }))
            .unwrap()
            .id;
        f.raw_action(
            component_ref(f.scene, entity, component),
            "scene.component_property_set",
            BTreeMap::from([
                (
                    name("scene.property_name"),
                    SemanticValue::Text("intensity".into()),
                ),
                (name("scene.property_value"), SemanticValue::Number(7.25)),
            ]),
        )
        .await;
        let legacy = f.document().await;
        f.migrate(&[]);
        let migrated = f.document().await;
        assert_eq!(
            migrated.components[&component],
            legacy.components[&component]
        );
        assert_eq!(migrated.entities, legacy.entities);
        assert!(
            f.prepare(SceneEditRequest::SetLight {
                component,
                light: point()
            })
            .await
            .is_err()
        );
        let before = f.state();
        f.apply(SceneEditRequest::ConvertLegacyLight {
            component,
            light: point(),
        })
        .await;
        assert_eq!(
            f.session.history_state().undo_len,
            before.history.undo_len + 1
        );
        let converted = f.document().await;
        assert_eq!(converted.components[&component].entity, entity);
        assert_eq!(
            converted.components[&component].kind,
            SceneComponentKind::PunctualLight { light: point() }
        );
        assert_eq!(converted.entities, migrated.entities);
        assert!(
            f.prepare(SceneEditRequest::ConvertLegacyLight {
                component,
                light: point()
            })
            .await
            .is_err()
        );
        execute(&f.session, ProjectCommand::Undo);
        assert_eq!(f.document().await, migrated);
        execute(&f.session, ProjectCommand::Redo);
        assert_eq!(f.document().await, converted);
    });
}

fn static_triangle_glb() -> Vec<u8> {
    let bin: Vec<u8> = [0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect();
    let document = json!({
        "asset":{"version":"2.0"}, "scene":0, "scenes":[{"nodes":[0]}],
        "nodes":[{"name":"Legacy geometry","mesh":0}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],
        "buffers":[{"byteLength":36}], "bufferViews":[{"buffer":0,"byteLength":36}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}]
    });
    let mut json = serde_json::to_vec(&document).unwrap();
    while json.len() % 4 != 0 {
        json.push(b' ');
    }
    let mut glb = Vec::new();
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2_u32.to_le_bytes());
    glb.extend_from_slice(&((28 + json.len() + bin.len()) as u32).to_le_bytes());
    glb.extend_from_slice(&(json.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x4e4f_534a_u32.to_le_bytes());
    glb.extend_from_slice(&json);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x004e_4942_u32.to_le_bytes());
    glb.extend_from_slice(&bin);
    glb
}

async fn blob(
    session: &DesktopProjectSession,
    asset: AssetId,
    revision: AssetRevisionId,
    role: &str,
) -> Vec<u8> {
    session
        .read_resource_blob(
            ProjectResourceBlobRequest {
                project: session.manifest().project_id,
                asset,
                revision,
                role: role.into(),
                max_bytes: 4 * 1024 * 1024,
                expected_project_revision: Some(session.revision()),
            },
            OperationContext::default(),
        )
        .await
        .unwrap()
        .bytes
}

#[test]
fn migrating_scene_and_prefab_to_runtime_keeps_existing_static_model_blobs_and_revision() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let imported = import_self_contained_glb(
            &f.session,
            f.session.manifest().project_id,
            f.session.revision(),
            &static_triangle_glb(),
            "legacy.glb",
            &mut f.ids,
            OperationContext::default(),
        )
        .await
        .unwrap();
        let catalog = f.session.current_catalog();
        let model = catalog
            .assets
            .values()
            .find(|a| a.kind == AssetKind::Model)
            .unwrap();
        let model_id = model.id;
        let revision = model.current_revision.unwrap();
        let content = blob(&f.session, model_id, revision, "content").await;
        let document = AssetDocument::decode(&content).unwrap();
        assert_eq!(document.schema_version, 1);
        assert!(!document.blobs().is_empty());
        let mut blocks = Vec::new();
        for block in document.blobs() {
            let bytes = blob(&f.session, model_id, revision, &block.role).await;
            document.validate_blob(&block.role, &bytes).unwrap();
            blocks.push((block.role.clone(), bytes));
        }
        f.migrate(&[imported.prefab]);
        assert_eq!(f.document().await.schema_version, 3);
        assert_eq!(f.session.current_catalog().assets[&model_id], *model);
        assert_eq!(
            blob(&f.session, model_id, revision, "content").await,
            content
        );
        for (role, bytes) in &blocks {
            assert_eq!(&blob(&f.session, model_id, revision, role).await, bytes);
        }
        let f = f.reopen(ProjectAccessMode::ReadOnly).await;
        assert_eq!(
            f.session.current_catalog().assets[&model_id].current_revision,
            Some(revision)
        );
        assert_eq!(
            blob(&f.session, model_id, revision, "content").await,
            content
        );
        for (role, bytes) in blocks {
            assert_eq!(blob(&f.session, model_id, revision, &role).await, bytes);
        }
    });
}
