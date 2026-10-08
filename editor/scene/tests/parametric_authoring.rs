#![cfg(not(target_arch = "wasm32"))]

#[path = "support/current_project.rs"]
mod current_project;

use std::sync::Arc;

use cell_3d::document::{SceneComponentKind, SceneDocument, SceneTransform};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{
    DesktopProjectSession, ProjectAccessMode, ProjectAuthorDocument, ProjectAuthorDocumentRequest,
    ProjectCommand, ProjectCommandResult, ProjectCommandStatus, ProjectEntryRef,
    ProjectPreparedCommand, ProjectSessionCommandPort, ProjectSessionErrorCode as Code,
    ProjectSessionPortError, ProjectSessionQueryPort,
};
use cell_semantics::SemanticValue;
use cell_storage::{DesktopFsStorage, OperationContext, StorageScheme};
use db::{AssetId, AssetKind, AssetPath, ProjectManifest, ProjectWorkspace, ResourceRepository};
use scene_editor::{
    PrefabProjectAdapter, SceneEditRequest, SceneEditTarget, SceneProjectAdapter,
    created_scene_entity, prepare_scene_edit,
};

use cell_3d::parametric::{
    BezierShape, CurvePreset, ParametricCurve, ParametricMesh, ParametricMeshKind,
};
struct Fixture {
    _temp: tempfile::TempDir,
    session: DesktopProjectSession,
    scene: AssetId,
    prefab: AssetId,
    ids: SequenceIdGenerator,
}

impl Fixture {
    async fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Editing.cell");
        let project = SequenceIdGenerator::default().generate();
        let workspace =
            ProjectWorkspace::create(&root, ProjectManifest::new(project, "Editing")).unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(
                StorageScheme::Project,
                workspace.layout().resource_storage_root(),
            )
            .build()
            .unwrap();
        let repository =
            ResourceRepository::create(storage, SequenceIdGenerator::default(), "Editing")
                .await
                .unwrap();
        assert_eq!(repository.catalog().project_id, project);
        let catalog = repository.catalog().clone();
        drop(repository);
        current_project::initialize_current(&root, catalog).await;
        let session = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        register_adapters(&session);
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
        Self {
            _temp: temp,
            scene: catalog
                .asset_by_path(&AssetPath::new("Main.scene").unwrap())
                .unwrap()
                .id,
            prefab: catalog
                .asset_by_path(&AssetPath::new("Unit.prefab").unwrap())
                .unwrap()
                .id,
            session,
            ids: SequenceIdGenerator::new(39_000_000),
        }
    }

    fn target(&self) -> SceneEditTarget {
        SceneEditTarget {
            project: self.session.manifest().project_id,
            scene: self.scene,
            expected_project_revision: self.session.revision(),
        }
    }

    async fn prepare_at(
        &mut self,
        target: SceneEditTarget,
        request: SceneEditRequest,
        context: OperationContext,
    ) -> Result<Option<ProjectPreparedCommand>, ProjectSessionPortError> {
        let before = (
            self.session.revision(),
            self.session.history_state(),
            self.session.current_catalog(),
            self.session.working_copy(self.scene),
        );
        let prepared = prepare_scene_edit(
            &self.session,
            target,
            request,
            "Scene editing regression",
            &mut self.ids,
            context,
        )
        .await;
        assert_eq!(
            (
                self.session.revision(),
                self.session.history_state(),
                self.session.current_catalog(),
                self.session.working_copy(self.scene),
            ),
            before,
            "preparation, including rejection and no-op, must not mutate the project"
        );
        prepared
    }

    async fn prepare(&mut self, request: SceneEditRequest) -> Option<ProjectPreparedCommand> {
        self.prepare_at(self.target(), request, OperationContext::default())
            .await
            .unwrap()
    }

    async fn apply(&mut self, request: SceneEditRequest) -> ProjectCommandResult {
        let prepared = self.prepare(request).await.expect("expected a mutation");
        let result = self.session.apply_prepared(prepared).await.unwrap();
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        result
    }

    async fn document(&self) -> SceneDocument {
        serde_json::from_slice(&author(&self.session, self.scene).await.document.bytes).unwrap()
    }
}

fn register_adapters(session: &DesktopProjectSession) {
    session
        .register_domain_adapter(Arc::new(SceneProjectAdapter::new()))
        .unwrap();
    session
        .register_domain_adapter(Arc::new(PrefabProjectAdapter::new()))
        .unwrap();
}

fn execute(session: &DesktopProjectSession, command: ProjectCommand) -> ProjectCommandResult {
    let result = session
        .execute_command(command, "Scene editing fixture")
        .unwrap();
    assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
    result
}

async fn author(session: &DesktopProjectSession, scene: AssetId) -> ProjectAuthorDocument {
    session
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project: session.manifest().project_id,
                asset: scene,
                expected_project_revision: session.revision(),
                max_bytes: 1024 * 1024,
            },
            OperationContext::default(),
        )
        .await
        .unwrap()
}

#[test]
fn twelve_presets_command_history_copy_and_saved_reopen() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        assert_eq!(
            f.document().await.schema_version,
            cell_3d::document::SCENE_DOCUMENT_SCHEMA_VERSION
        );
        let mut entities = Vec::new();
        for kind in ParametricMeshKind::ALL {
            let result = f
                .apply(SceneEditRequest::CreateParametricMesh {
                    parent: None,
                    name: "Mesh".into(),
                    mesh: kind.default_mesh(),
                    transform: SceneTransform::default(),
                })
                .await;
            entities.push(created_scene_entity(&result, f.scene).unwrap());
        }
        for kind in CurvePreset::ALL {
            let curve = kind.default_curve(&mut f.ids);
            let result = f
                .apply(SceneEditRequest::CreateCurve {
                    parent: None,
                    name: "Curve".into(),
                    curve,
                    transform: SceneTransform::default(),
                })
                .await;
            entities.push(created_scene_entity(&result, f.scene).unwrap());
        }
        let all = f.document().await;
        assert_eq!(
            f.session.current_catalog().assets.len(),
            2,
            "generators must not create hidden Model assets"
        );
        assert_eq!(all.entities.len(), 12);
        assert_eq!(all.components.len(), 24);
        let names: std::collections::BTreeSet<_> =
            all.entities.values().map(|v| v.name.clone()).collect();
        assert_eq!(names.len(), 12);
        let bezier=all.components.values().find(|v|matches!(&v.kind,SceneComponentKind::BezierCurve(v) if matches!(v.shape,BezierShape::Circle{..}))).unwrap();
        let component = bezier.id;
        f.apply(SceneEditRequest::MakeCurveEditable { component })
            .await;
        let free = f.document().await;
        let curve =
            ParametricCurve::from_component(&free.component(component).unwrap().kind).unwrap();
        assert_eq!(curve.point_ids().len(), 4);
        let original_ids = curve.point_ids();
        let cloned = f
            .apply(SceneEditRequest::CloneEntity {
                entity: bezier.entity,
            })
            .await;
        let cloned_entity = created_scene_entity(&cloned, f.scene).unwrap();
        let copied = f.document().await;
        let other = copied
            .components
            .values()
            .filter(|v| v.entity == cloned_entity)
            .find_map(|v| ParametricCurve::from_component(&v.kind))
            .unwrap();
        assert!(
            other
                .point_ids()
                .iter()
                .all(|id| !original_ids.contains(id))
        );
        execute(&f.session, ProjectCommand::Undo);
        assert_eq!(f.document().await, free);
        execute(&f.session, ProjectCommand::Undo);
        assert_eq!(f.document().await, all);
        execute(&f.session, ProjectCommand::Redo);
        assert_eq!(f.document().await, free);
        f.apply(SceneEditRequest::Save {
            message: "parametric persistence".into(),
        })
        .await;
        let bytes = author(&f.session, f.scene).await.document.bytes;
        let root = f.session.root().to_owned();
        drop(f.session);
        let reopened = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        register_adapters(&reopened);
        assert_eq!(author(&reopened, f.scene).await.document.bytes, bytes);
        let head: serde_json::Value =
            serde_json::from_slice(&std::fs::read(root.join(".cell/HEAD.json")).unwrap()).unwrap();
        assert_eq!(head["schema_version"], 1);
    });
}
#[test]
fn illegal_type_identity_stale_and_noop_reject_without_transaction() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let result = f
            .apply(SceneEditRequest::CreateParametricMesh {
                parent: None,
                name: "Plane".into(),
                mesh: ParametricMeshKind::Plane.default_mesh(),
                transform: SceneTransform::default(),
            })
            .await;
        let entity = created_scene_entity(&result, f.scene).unwrap();
        let scene = f.document().await;
        let component = scene.entities[&entity]
            .components
            .iter()
            .copied()
            .find(|id| {
                ParametricMesh::from_component(&scene.component(*id).unwrap().kind).is_some()
            })
            .unwrap();
        let mesh =
            ParametricMesh::from_component(&scene.component(component).unwrap().kind).unwrap();
        assert!(
            f.prepare(SceneEditRequest::SetParametricMesh {
                component,
                mesh: mesh.clone()
            })
            .await
            .is_none()
        );
        assert!(
            f.prepare_at(
                f.target(),
                SceneEditRequest::SetParametricMesh {
                    component,
                    mesh: ParametricMeshKind::Cube.default_mesh()
                },
                OperationContext::default()
            )
            .await
            .is_err()
        );
        let mut invalid = mesh.clone();
        if let ParametricMesh::Plane(v) = &mut invalid {
            v.width = 0.;
        }
        assert!(
            f.prepare_at(
                f.target(),
                SceneEditRequest::SetParametricMesh {
                    component,
                    mesh: invalid
                },
                OperationContext::default()
            )
            .await
            .is_err()
        );
        let old = f.target();
        f.apply(SceneEditRequest::RenameEntity {
            entity,
            name: "Renamed".into(),
        })
        .await;
        assert!(
            f.prepare_at(
                old,
                SceneEditRequest::SetParametricMesh { component, mesh },
                OperationContext::default()
            )
            .await
            .is_err()
        );
        let curve = CurvePreset::NurbsCircle.default_curve(&mut f.ids);
        let result = f
            .apply(SceneEditRequest::CreateCurve {
                parent: None,
                name: "Nurbs".into(),
                curve,
                transform: SceneTransform::default(),
            })
            .await;
        let e = created_scene_entity(&result, f.scene).unwrap();
        let scene = f.document().await;
        let component = scene.entities[&e]
            .components
            .iter()
            .copied()
            .find(|id| {
                ParametricCurve::from_component(&scene.component(*id).unwrap().kind).is_some()
            })
            .unwrap();
        f.apply(SceneEditRequest::MakeCurveEditable { component })
            .await;
        let scene = f.document().await;
        let curve =
            ParametricCurve::from_component(&scene.component(component).unwrap().kind).unwrap();
        let original = curve.point_ids();
        assert_eq!(original.len(), 8);
        f.apply(SceneEditRequest::SetCurveClosed {
            component,
            closed: false,
        })
        .await;
        let scene = f.document().await;
        let unclosed =
            ParametricCurve::from_component(&scene.component(component).unwrap().kind).unwrap();
        assert_eq!(unclosed.point_ids().len(), 9);
        assert!(original.iter().all(|id| unclosed.point_ids().contains(id)));
        let mut foreign = unclosed;
        foreign.remap_point_ids(&mut f.ids);
        assert!(
            f.prepare_at(
                f.target(),
                SceneEditRequest::SetCurve {
                    component,
                    curve: foreign
                },
                OperationContext::default()
            )
            .await
            .is_err()
        );
    });
}
#[test]
fn readonly_parametric_command_does_not_allocate_author_state() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let root = f.session.root().to_owned();
        drop(f.session);
        let session = DesktopProjectSession::open(&root, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        register_adapters(&session);
        let before = (
            session.revision(),
            session.history_state(),
            session.current_catalog(),
            session.working_copy(f.scene),
        );
        let target = SceneEditTarget {
            project: session.manifest().project_id,
            scene: f.scene,
            expected_project_revision: session.revision(),
        };
        let mut ids = SequenceIdGenerator::new(7_880_000);
        let error = prepare_scene_edit(
            &session,
            target,
            SceneEditRequest::CreateParametricMesh {
                parent: None,
                name: "Cube".into(),
                mesh: ParametricMeshKind::Cube.default_mesh(),
                transform: SceneTransform::default(),
            },
            "readonly regression",
            &mut ids,
            OperationContext::default(),
        )
        .await
        .err()
        .expect("readonly preparation must reject");
        assert_eq!(error.code(), Code::ReadOnly);
        assert_eq!(
            (
                session.revision(),
                session.history_state(),
                session.current_catalog(),
                session.working_copy(f.scene)
            ),
            before
        );
    });
}
#[test]
fn prefab_presets_and_exact_component_owner_use_same_commands() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let prefab: cell_3d::document::PrefabDocument =
            serde_json::from_slice(&author(&f.session, f.prefab).await.document.bytes).unwrap();
        let root = prefab.root;
        for kind in ParametricMeshKind::ALL {
            let target = SceneEditTarget {
                project: f.session.manifest().project_id,
                scene: f.prefab,
                expected_project_revision: f.session.revision(),
            };
            let prepared = f
                .prepare_at(
                    target,
                    SceneEditRequest::CreateParametricMesh {
                        parent: Some(root),
                        name: "Mesh".into(),
                        mesh: kind.default_mesh(),
                        transform: SceneTransform::default(),
                    },
                    OperationContext::default(),
                )
                .await
                .unwrap()
                .unwrap();
            let result = f.session.apply_prepared(prepared).await.unwrap();
            assert_eq!(result.status, ProjectCommandStatus::Applied);
        }
        for preset in CurvePreset::ALL {
            let curve = preset.default_curve(&mut f.ids);
            let target = SceneEditTarget {
                project: f.session.manifest().project_id,
                scene: f.prefab,
                expected_project_revision: f.session.revision(),
            };
            let prepared = f
                .prepare_at(
                    target,
                    SceneEditRequest::CreateCurve {
                        parent: Some(root),
                        name: "Curve".into(),
                        curve,
                        transform: SceneTransform::default(),
                    },
                    OperationContext::default(),
                )
                .await
                .unwrap()
                .unwrap();
            let result = f.session.apply_prepared(prepared).await.unwrap();
            assert_eq!(result.status, ProjectCommandStatus::Applied);
        }
        let after: cell_3d::document::PrefabDocument =
            serde_json::from_slice(&author(&f.session, f.prefab).await.document.bytes).unwrap();
        assert_eq!(after.scene.roots, vec![root]);
        assert_eq!(after.scene.entities.len(), 13);
    });
}
#[test]
fn generated_surface_declares_material_pin_without_fake_model() {
    use cell_project::ProjectDomainAdapter;
    let mut ids = SequenceIdGenerator::new(8_790_000);
    let mut scene = SceneDocument::new("surface");
    scene.schema_version = cell_3d::document::SCENE_DOCUMENT_SCHEMA_VERSION;
    let entity = scene.create_entity(&mut ids, None, "Plane").unwrap();
    let material = ids.generate();
    let revision = ids.generate();
    let mut mesh = ParametricMeshKind::Plane.default_mesh();
    mesh.surface_mut().material = Some(cell_3d::asset::AssetRef {
        asset: material,
        revision: Some(revision),
    });
    let component = scene
        .add_component(&mut ids, entity, mesh.into_component())
        .unwrap();
    let adapter = SceneProjectAdapter::new();
    let bytes = adapter.encode(&scene).unwrap();
    let refs = adapter.referenced_assets(&bytes).unwrap();
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].asset, material);
    assert_eq!(refs[0].pinned_revision, Some(revision));
    assert_eq!(refs[0].expected_kind, Some(AssetKind::Material));
    let asset = ids.generate();
    let query = adapter
        .query_snapshot_with_project(
            db::ProjectManifest::new(
                cell_id::IdGeneratorExt::generate::<db::ProjectId>(&mut cell_id::SystemIdGenerator),
                "Current domain query",
            )
            .project_id,
            asset,
            &bytes,
            1,
        )
        .unwrap();
    let node = query
        .nodes
        .iter()
        .find(|n| n.reference == scene_editor::component_ref(asset, entity, component))
        .unwrap();
    let action = node
        .affordances
        .iter()
        .find(|v| v.operation.as_str() == "scene.asset_reference_set")
        .unwrap();
    let slot = action
        .parameters
        .iter()
        .find(|v| v.name.as_str() == "scene.asset_slot")
        .unwrap();
    assert_eq!(
        slot.schema.allowed,
        vec![SemanticValue::Text("material".into())]
    );
}
#[test]
fn current_discovery_and_complete_component_owner_are_enforced() {
    use cell_project::ProjectDomainAdapter;
    use cell_semantics::{SemanticActionRequest, SemanticValue};
    let mut ids = SequenceIdGenerator::new(17_001_000);
    let asset = ids.generate();
    let mut scene = SceneDocument::new("current");
    let entity = scene.create_entity(&mut ids, None, "entity").unwrap();
    let adapter = SceneProjectAdapter::new();
    let snapshot = adapter
        .query_snapshot_with_project(
            db::ProjectManifest::new(
                cell_id::IdGeneratorExt::generate::<db::ProjectId>(&mut cell_id::SystemIdGenerator),
                "Current domain query",
            )
            .project_id,
            asset,
            &adapter.encode(&scene).unwrap(),
            3,
        )
        .unwrap();
    assert!(snapshot.nodes.iter().any(|n| {
        n.affordances
            .iter()
            .any(|op| op.operation.as_str() == "scene.parametric_mesh_create")
    }));
    assert_eq!(
        scene.schema_version,
        cell_3d::document::SCENE_DOCUMENT_SCHEMA_VERSION
    );
    let component = scene
        .add_component(
            &mut ids,
            entity,
            ParametricMeshKind::Plane.default_mesh().into_component(),
        )
        .unwrap();
    let other = scene.create_entity(&mut ids, None, "other").unwrap();
    let bytes = adapter.encode(&scene).unwrap();
    let request = SemanticActionRequest {
        request_id: ids.generate(),
        target: scene_editor::component_ref(asset, other, component),
        operation: "scene.parametric_mesh_set".parse().unwrap(),
        arguments: std::collections::BTreeMap::from([(
            "scene.parametric_mesh".parse().unwrap(),
            SemanticValue::Text(
                serde_json::to_string(&ParametricMeshKind::Plane.default_mesh()).unwrap(),
            ),
        )]),
        expected_revision: Some(3),
        dry_run: false,
    };
    assert!(adapter.apply_action(asset, &bytes, 3, &request).is_err());
    assert_eq!(adapter.encode(&scene).unwrap(), bytes);
}
#[test]
fn resource_copy_remaps_closed_curve_alias_and_pinned_surface_in_one_identity_map() {
    use cell_project::{ProjectDocumentIdentityMap, ProjectDomainAdapter};
    let mut ids = SequenceIdGenerator::new(27_001_000);
    let source = ids.generate();
    let destination = ids.generate();
    let material = ids.generate();
    let revision = ids.generate();
    let new_material = ids.generate();
    let new_revision = ids.generate();
    let mut scene = SceneDocument::new("copy curve");
    let entity = scene.create_entity(&mut ids, None, "NURBS circle").unwrap();
    let mut curve = CurvePreset::NurbsCircle
        .default_curve(&mut ids)
        .make_editable(&mut ids)
        .unwrap();
    curve.surface_mut().material = Some(cell_3d::asset::AssetRef {
        asset: material,
        revision: Some(revision),
    });
    let original_ids = curve.point_ids();
    scene
        .add_component(&mut ids, entity, curve.into_component())
        .unwrap();
    let adapter = SceneProjectAdapter::new();
    let bytes = adapter.encode(&scene).unwrap();
    let assets =
        std::collections::BTreeMap::from([(source, destination), (material, new_material)]);
    assert!(
        adapter
            .duplicate_document_with_identities(
                source,
                destination,
                &bytes,
                &cell_project::ProjectDocumentIdentityMap {
                    assets: std::clone::Clone::clone(&assets),
                    ..Default::default()
                }
            )
            .is_err(),
        "pinned Material cannot be guessed from an asset-only map"
    );
    let identities = ProjectDocumentIdentityMap {
        assets,
        revisions: std::collections::BTreeMap::from([((material, revision), new_revision)]),
        ..Default::default()
    };
    let copied = adapter
        .duplicate_document_with_identities(source, destination, &bytes, &identities)
        .unwrap();
    let copied = adapter.decode(&copied).unwrap();
    let curve = copied
        .components
        .values()
        .find_map(|v| ParametricCurve::from_component(&v.kind))
        .unwrap();
    assert_eq!(
        curve.surface().material,
        Some(cell_3d::asset::AssetRef {
            asset: new_material,
            revision: Some(new_revision)
        })
    );
    assert!(
        curve
            .point_ids()
            .iter()
            .all(|id| !original_ids.contains(id))
    );
    assert_eq!(curve.point_ids().len(), 8);
    let ParametricCurve::Nurbs(curve) = curve else {
        panic!("family preserved")
    };
    let cell_3d::parametric::NurbsShape::Free {
        points,
        control_sequence,
        ..
    } = curve.shape
    else {
        panic!("mode preserved")
    };
    assert_eq!(points.len(), 8);
    assert_eq!(control_sequence.len(), 9);
    assert_eq!(control_sequence.first(), control_sequence.last());
    assert!(
        control_sequence
            .iter()
            .all(|id| points.iter().any(|p| p.id == *id))
    );
}

#[test]
fn camera_controller_commands_are_single_transactions_and_save_reopen_with_stable_ids() {
    use cell_3d::{
        camera_controller::{CameraControllerConfig, CameraControllerKind},
        document::SceneCamera,
    };
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let result = f
            .apply(SceneEditRequest::CreateCamera {
                parent: None,
                name: "Controlled camera".into(),
                camera: SceneCamera::perspective_default(),
                transform: SceneTransform::default(),
            })
            .await;
        let entity = created_scene_entity(&result, f.scene).unwrap();
        let camera = f.document().await.entities[&entity].components[1];
        let before = f.document().await;
        let revision = f.session.revision();
        let history = f.session.history_state().undo_len;
        f.apply(SceneEditRequest::AddCameraController {
            entity,
            config: CameraControllerKind::Orbit.default_config(),
        })
        .await;
        assert_eq!(f.session.revision(), revision.next().unwrap());
        assert_eq!(f.session.history_state().undo_len, history + 1);
        let added = f.document().await;
        let controller = added.entities[&entity].components[2];
        assert_eq!(added.components[&controller].entity, entity);
        assert_eq!(added.transform(entity), before.transform(entity));
        assert!(
            f.prepare_at(
                f.target(),
                SceneEditRequest::AddCameraController {
                    entity,
                    config: CameraControllerKind::Fly.default_config(),
                },
                OperationContext::default()
            )
            .await
            .is_err(),
            "duplicate controller cannot allocate another component"
        );
        execute(&f.session, ProjectCommand::Undo);
        assert_eq!(f.document().await, before);
        execute(&f.session, ProjectCommand::Redo);
        assert_eq!(f.document().await, added);
        let CameraControllerConfig::Orbit(mut config) =
            CameraControllerKind::Orbit.default_config()
        else {
            unreachable!()
        };
        config.focus_distance = 15.0;
        f.apply(SceneEditRequest::SetCameraController {
            component: controller,
            config: CameraControllerConfig::Orbit(config),
        })
        .await;
        assert_eq!(
            f.document().await.entities[&entity].components[2],
            controller
        );
        let mut retired = vec![controller];
        for kind in [CameraControllerKind::PlanarMove, CameraControllerKind::Fly] {
            let source = f.document().await;
            let source_id = source.entities[&entity].components[2];
            let revision = f.session.revision();
            let history = f.session.history_state().undo_len;
            f.apply(SceneEditRequest::ReplaceCameraController {
                component: source_id,
                config: kind.default_config(),
            })
            .await;
            let replaced = f.document().await;
            let replacement = replaced.entities[&entity].components[2];
            assert!(!retired.contains(&replacement));
            assert!(!replaced.components.contains_key(&source_id));
            assert_eq!(f.session.revision(), revision.next().unwrap());
            assert_eq!(f.session.history_state().undo_len, history + 1);
            assert_eq!(
                CameraControllerConfig::from_component(&replaced.components[&replacement].kind)
                    .unwrap()
                    .kind(),
                kind
            );
            execute(&f.session, ProjectCommand::Undo);
            assert_eq!(f.document().await, source);
            execute(&f.session, ProjectCommand::Redo);
            assert_eq!(f.document().await, replaced);
            retired.push(replacement);
        }
        f.apply(SceneEditRequest::SetMainCamera {
            camera: Some(camera),
        })
        .await;
        let saved = f.document().await;
        f.apply(SceneEditRequest::Save {
            message: "Camera controller persistence".into(),
        })
        .await;
        let root = f.session.root().to_owned();
        drop(f.session);
        f.session = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        register_adapters(&f.session);
        assert_eq!(f.document().await, saved);
        let final_controller = saved.entities[&entity].components[2];
        f.apply(SceneEditRequest::RemoveCameraController {
            component: final_controller,
        })
        .await;
        let removed = f.document().await;
        assert_eq!(removed.entities[&entity].components.len(), 2);
        assert_eq!(removed.main_camera, Some(camera));
        execute(&f.session, ProjectCommand::Undo);
        assert_eq!(f.document().await, saved);
        f.apply(SceneEditRequest::RemoveComponent { component: camera })
            .await;
        let removed = f.document().await;
        assert_eq!(removed.entities[&entity].components.len(), 1);
        assert_eq!(removed.main_camera, None);
        assert!(!removed.components.contains_key(&camera));
        assert!(!removed.components.contains_key(&final_controller));
        execute(&f.session, ProjectCommand::Undo);
        assert_eq!(f.document().await, saved);
    });
}
